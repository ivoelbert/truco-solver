//! Checks on how much a perfect opponent gains when the rest of a hand is solved again on
//! the spot, as the advisor does.
use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::time::Instant;

/// Part of a hand to solve again: where the envido was settled, against whom to protect.
struct Job {
    node: u32,
    against: usize,
    public: Public,
    /// How often each hand gets there, `[player][class]`.
    weights: Arc<[Vec<f32>; 2]>,
    /// How often the other player lets it happen.
    chance: f32,
    /// What the opponent's hands were worth, by class.
    worth: Arc<Vec<f32>>,
}

/// What `Solver::whole_gap` finds, in match equity.
pub struct Whole {
    /// Gain of a perfect opponent against the solution as it is...
    pub before: f64,
    /// ...and with its later part solved on the spot.
    pub after: f64,
    /// How many situations were solved, out of how many.
    pub solved: usize,
    pub of: usize,
}

impl Solver<'_> {
    /// Solves every endgame on its own, exactly, for the ranges that the average
    /// strategy brings to it. This is what the app does for the one it is asked about.
    pub fn polish(&mut self, iterations: u32) {
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        std::mem::swap(&mut self.regret, &mut self.average);
        for l in &mut self.leaves {
            let sums = [0, 1].map(|p| l.reach[p].iter().sum::<f32>());
            let order = [l.leader, 1 - l.leader];
            // A trace of every hand, so that nothing is left undefined.
            let unit = order.map(|p| {
                let total = sums[p].max(1e-12);
                spread(&l.pairs[p], &l.reach[p]).map(|x| x / total + 1e-5).to_vec()
            });
            // Endgames that hardly ever happen need less care.
            let often = (sums[0] * sums[1]) as f64 > 1e-7;
            let mut e = endgame::Endgame::new(l.graph.clone(), l.pay, unit);
            e.run(if often { iterations } else { iterations / 5 });
            let v = e.pass(endgame::Mode::Average);
            for (i, p) in order.into_iter().enumerate() {
                l.value[p] = pick(&l.pairs[p], &v[i]);
            }
            l.average = e.average.into();
        }
    }

    /// The gap over the first trick, taking the values of polished endgames as they are:
    /// `(gain of a perfect opponent, mano's match equity, gain before the envido is settled)`.
    pub fn polished_gap(&mut self) -> (f64, f64, f64) {
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        self.leaves.iter_mut().for_each(|l| l.reach = Default::default());
        let own = self.up(Pass::Follow);
        let best = [0, 1].map(|p| self.up(Pass::Best(p))[p]);
        let early = [0, 1].map(|p| self.up(Pass::BestEarly(p))[p]);
        std::mem::swap(&mut self.regret, &mut self.average);
        let gain = (best[0] + best[1] - own[0] - own[1]) as f64 / 2.0;
        let early = (early[0] + early[1] - own[0] - own[1]) as f64 / 2.0;
        (gain, self.center as f64 + (own[0] - own[1]) as f64 / 2.0, early)
    }

    /// What the hands of a player get at the start against the average strategy, if they
    /// answer perfectly: `(value, chance to meet)` by hand.
    fn best_answer(&mut self, p: usize) -> Vec<(f32, f32)> {
        self.gap();
        std::mem::swap(&mut self.regret, &mut self.average);
        self.up(Pass::Best(p));
        std::mem::swap(&mut self.regret, &mut self.average);
        let n = self.nodes.last().unwrap();
        let mut met = vec![0.0; n.hands[p].len()];
        self.shared.mass(p, n.hands[p], n.hands[1 - p], n.rel, &self.prior[1 - p], &mut met);
        let center = self.center_for(p);
        let values = &self.value[n.reach[p]..];
        values.iter().zip(met).map(|(v, m)| (v + center * m, m)).collect()
    }

    /// Everything there is to solve on the spot, most frequent first.
    fn jobs(&self) -> Vec<Job> {
        let classes = self.shared.classes.len();
        let mut out = vec![];
        for (door, worth) in self.doors().iter().zip(&self.worth) {
            let &Next::Node(node) = door else { continue };
            let accepted = matches!(worth.public.envido, Envido::Accepted { .. });
            let kind = knob("KIND", 0.0);
            if kind == 1.0 && accepted || kind == 2.0 && !accepted { continue; }
            let n = &self.nodes[node as usize];
            let hands = [0, 1].map(|p| self.shared.slice(n.hands[p]).iter().map(|&(k, ..)| k as usize));
            let spread = |p: usize, values: &[f32]| {
                let mut by_class = vec![0.0; classes];
                hands[p].clone().zip(values).for_each(|(k, v)| by_class[k] = *v);
                by_class
            };
            let weights = Arc::new([0, 1].map(|p| spread(p, &self.reach[n.reach[p]..][..n.hands[p].len()])));
            for against in (0..2).filter(|&p| !worth.values[p].is_empty()) {
                let worth_by_class = Arc::new(spread(against, &worth.values[against]));
                for public in exact_scores(&worth.public) {
                    out.push(Job {
                        node,
                        against,
                        public,
                        weights: weights.clone(),
                        chance: worth.chance[against],
                        worth: worth_by_class.clone(),
                    });
                }
            }
        }
        out.sort_by(|a, b| b.chance.total_cmp(&a.chance));
        out
    }

    /// What a perfect opponent gains over the whole hand if the first trick is solved again
    /// once the envido is settled, for as many situations as `seconds` allow. The rest keep
    /// their stored solution.
    pub fn whole_gap(&mut self, iterations: u32, seconds: f64) -> Whole {
        self.gap();
        std::mem::swap(&mut self.regret, &mut self.average);
        let own: f32 = self.up(Pass::Follow).iter().sum();
        let jobs = self.jobs();
        let (start, next, found) = (Instant::now(), AtomicUsize::new(0), Mutex::new(vec![]));
        std::thread::scope(|s| {
            for _ in 0..self.settings.threads {
                let equity = self.equity.clone();
                let (jobs, next, found) = (&jobs, &next, &found);
                s.spawn(move || {
                    let shared = Shared::new();
                    while start.elapsed().as_secs_f64() < seconds {
                        let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                        if let Some(best) = job.solve(&shared, equity.clone(), iterations) {
                            found.lock().unwrap().push((job.node, job.against, best));
                        }
                    }
                });
            }
        });
        let found = found.into_inner().unwrap();
        let gain = |x: [f32; 2]| (x[0] + x[1] - own) as f64 / 2.0;
        let before = gain([0, 1].map(|p| self.up(Pass::Best(p))[p]));
        let after = gain([0, 1].map(|p| {
            self.up(Pass::Best(p));
            // By situation and class: value and how much of it has been worked out.
            let mut sums: HashMap<u32, HashMap<u16, (f32, f32)>> = HashMap::new();
            for (node, _, best) in found.iter().filter(|f| f.1 == p) {
                let to = sums.entry(*node).or_default();
                for &(k, v, m) in best {
                    let to = to.entry(k).or_default();
                    *to = (to.0 + v, to.1 + m);
                }
            }
            let center = self.center_for(p);
            for (node, by_class) in sums {
                let n = &self.nodes[node as usize];
                let theirs = &self.reach[n.reach[1 - p]..][..n.hands[1 - p].len()];
                let mut met = vec![0.0; n.hands[p].len()];
                self.shared.mass(p, n.hands[p], n.hands[1 - p], n.rel, theirs, &mut met);
                let values = &mut self.value[n.reach[p]..];
                for ((&(k, ..), met), value) in self.shared.slice(n.hands[p]).iter().zip(met).zip(values) {
                    let (v, m) = by_class.get(&k).copied().unwrap_or_default();
                    *value = v - center * m + *value * (1.0 - m / met.max(1e-20)).max(0.0);
                }
            }
            self.up(Pass::BestStored(p))[p]
        }));
        std::mem::swap(&mut self.regret, &mut self.average);
        Whole { before, after, solved: next.into_inner().min(jobs.len()), of: jobs.len() }
    }
}

impl Job {
    /// The best the opponent can do, `(class, value, chance to meet)`, or `None` if this
    /// never happens.
    fn solve(&self, shared: &Shared, equity: Arc<Equity>, iterations: u32) -> Option<Vec<(u16, f32, f32)>> {
        let (hands, _) = shared.hands_at(&self.public);
        let classes = [0, 1].map(|p| shared.slice(hands[p]).iter().map(|&(k, ..)| k));
        let sum = |p: usize| classes[p].clone().map(|k| self.weights[p][k as usize]).sum::<f32>();
        let total = sum(1 - self.against);
        if total < 1e-4 || classes[self.against].len() == 0 {
            return None;
        }
        let mut weights = (*self.weights).clone();
        if sum(self.against) <= 0.0 {
            // Hands that never get here still need an answer.
            weights[self.against].clone_from(&shared.classes.prob);
        }
        let mut s =
            Solver::from_middle(shared, equity, &self.public, [&weights[0], &weights[1]], Settings::live());
        s.protect(self.against, |k| self.worth[k as usize]);
        s.run(iterations);
        let best = s.best_answer(self.against);
        if knob("DIAG", 0.0) == 1.0 {
            let point = s.point();
            let mut rows: Vec<(f32, f32, f32, u16)> = classes[self.against].clone().zip(&best).map(|(k, &(v, m))| {
                (v / m.max(1e-20) - self.worth[k as usize], m, self.worth[k as usize], k)
            }).collect();
            let prob = |k: u16| shared.classes.prob[k as usize];
            let mean: f32 = rows.iter().map(|r| r.0.max(0.0) * r.1 * prob(r.3)).sum::<f32>() / point;
            let slack: f32 = rows.iter().map(|r| (-r.0).max(0.0) * r.1 * prob(r.3)).sum::<f32>() / point;
            let on: f32 = rows.iter().map(|r| r.0 * r.1 * self.weights[self.against][r.3 as usize]).sum::<f32>() / point / sum(self.against).max(1e-20);
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            let top: Vec<String> = rows.iter().filter(|r| r.1 > 1e-3).take(4).map(|r| format!("{:?}e{} +{:.3} (worth {:.3}, w {:.1e})", shared.classes.cards[r.3 as usize], shared.classes.envido[r.3 as usize], r.0 / point, r.2, self.weights[self.against][r.3 as usize])).collect();
            eprintln!("DIAG {:.4} total, chance {:.3} other {:.3} against {} mean excess {mean:.4} slack {slack:.4} on range {on:.4}; log {:o} env {:?} played {:?} raised {} stake {} | {}", mean * self.chance, self.chance, sum(self.against), self.against, self.public.log, self.public.envido, self.public.played[0], self.public.raised_by, self.public.stake, top.join("; "));
        }
        Some(classes[self.against].clone().zip(best).map(|(k, (v, m))| (k, v * total, m * total)).collect())
    }
}

/// Every pair of declared scores in the same groups.
fn exact_scores(p: &Public) -> Vec<Public> {
    let Envido::Accepted { .. } = p.envido else { return vec![*p] };
    let mut out = vec![];
    let scores = (0..=7).chain(20..=33);
    for m in scores.clone() {
        for s in scores.clone().filter(|&s| s > m).chain([NO_SCORE]) {
            let mut q = *p;
            if let Envido::Accepted { mano, pie, .. } = &mut q.envido {
                (*mano, *pie) = (m, s);
            }
            if canonical(&q) == *p {
                out.push(q);
            }
        }
    }
    out
}

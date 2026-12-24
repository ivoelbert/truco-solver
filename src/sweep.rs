//! Solves every match score that needs it, backwards from 29-29.
//!
//! A hand always moves the score forward, so each score only depends on later ones.
//! Close to the end every score is solved. Further out strategy changes slowly, so only
//! a grid is solved; the scores between get their match equity by simulating the
//! nearest solved strategy.
use crate::first_trick::{Memory, Outcomes, Settings, Shared, Solver};
use crate::public::{Envido, Equity, TARGET};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

/// Up to 20 points only these are solved, for either player.
const GRID: [u8; 8] = [0, 3, 6, 9, 12, 15, 18, 20];

pub fn is_solved(score: [u8; 2]) -> bool {
    nearest_solved(score) == score
}

/// The solved score that stands in for this one before the envido is settled.
pub fn nearest_solved(score: [u8; 2]) -> [u8; 2] {
    let near = |s: u8| *GRID.iter().min_by_key(|&&g| (g as i32 - s as i32).abs()).unwrap();
    score.map(|s| if s > 20 { s } else { near(s) })
}

/// Match equities, estimated if they have not been worked out yet.
pub fn load_equity(dir: &Path) -> Result<Equity, String> {
    let Ok(b) = std::fs::read(dir.join("equity.bin")) else { return Ok(estimate(dir)) };
    Ok(Equity(b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()))
}

/// Match equities from the outcomes at each solved score, starting from the end of the
/// match. The closest solved score stands in for a missing one.
fn estimate(dir: &Path) -> Equity {
    let mut out = Equity::default();
    let outcomes: HashMap<_, _> =
        backwards().flatten().filter_map(|s| Some((s, load(&file(dir, s))?))).collect();
    if !outcomes.is_empty() {
        for s in backwards().flatten() {
            let near = outcomes.get(&s).unwrap_or_else(|| nearest(&outcomes, s));
            out.0[s[0] as usize * 30 + s[1] as usize] = near.equity(s, &out);
        }
    }
    out
}

/// Writes the equities that follow from the scores solved so far.
pub fn update_equity(dir: &Path) -> Result<(), String> {
    save_equity(dir, &estimate(dir)).map_err(|e| e.to_string())
}

fn save_equity(dir: &Path, equity: &Equity) -> std::io::Result<()> {
    save(&dir.join("equity.bin"), &equity.0.iter().flat_map(|e| e.to_le_bytes()).collect::<Vec<u8>>())
}

/// All scores, last first, in groups that do not depend on each other.
fn backwards() -> impl Iterator<Item = Vec<[u8; 2]>> {
    let group = |sum| (0..TARGET).filter(|&m| sum >= m && sum - m < TARGET).map(|m| [m, sum - m]).collect();
    (0..=2 * (TARGET - 1)).rev().map(group)
}

pub struct Options {
    pub dir: PathBuf,
    /// Time per score, up to twice as much early in the match.
    pub seconds: f64,
    /// Start no new score after this long.
    pub limit: Duration,
    pub threads: usize,
}

struct Done {
    equity: Equity,
    outcomes: HashMap<[u8; 2], Outcomes>,
    queue: VecDeque<[u8; 2]>,
    stopped: bool,
}

pub fn file(dir: &Path, [m, p]: [u8; 2]) -> PathBuf {
    dir.join(format!("{m}-{p}.bin"))
}

/// Solves whatever is missing from the directory. Returns whether everything is done.
pub fn run(o: &Options) -> std::io::Result<bool> {
    std::fs::create_dir_all(&o.dir)?;
    let start = Instant::now();
    let done = Mutex::new(Done {
        equity: Equity(vec![f32::NAN; 900]),
        outcomes: HashMap::new(),
        queue: VecDeque::new(),
        stopped: false,
    });
    let barrier = Barrier::new(o.threads);
    std::thread::scope(|scope| {
        for id in 0..o.threads {
            let (done, barrier) = (&done, &barrier);
            scope.spawn(move || worker(o, id, start, done, barrier));
        }
    });
    let done = done.into_inner().unwrap();
    if !done.stopped {
        save_equity(&o.dir, &done.equity)?;
    }
    Ok(!done.stopped)
}

fn worker(o: &Options, id: usize, start: Instant, done: &Mutex<Done>, barrier: &Barrier) {
    let shared = Shared::new();
    let mut last: Option<Solver> = None;
    for scores in backwards() {
        let scores = || scores.iter().copied();
        if barrier.wait().is_leader() {
            let mut d = done.lock().unwrap();
            for s in scores().filter(|&s| is_solved(s)) {
                match load(&file(&o.dir, s)) {
                    Some(outcomes) => {
                        let value = outcomes.equity(s, &d.equity);
                        d.equity.0[s[0] as usize * 30 + s[1] as usize] = value;
                        d.outcomes.insert(s, outcomes);
                    }
                    None => d.queue.push_back(s),
                }
            }
        }
        barrier.wait();
        loop {
            let (score, equity) = {
                let mut d = done.lock().unwrap();
                if start.elapsed() > o.limit && !d.queue.is_empty() {
                    d.stopped = true;
                }
                if d.stopped {
                    break;
                }
                // Each thread stays on its side, so neighbours follow each other.
                let next = if id % 2 == 0 { d.queue.pop_front() } else { d.queue.pop_back() };
                let Some(score) = next else { break };
                (score, Arc::new(d.equity.clone()))
            };
            let (s, value, outcomes) = solve(o, &shared, last.take(), score, equity);
            let mut d = done.lock().unwrap();
            d.equity.0[score[0] as usize * 30 + score[1] as usize] = value;
            d.outcomes.insert(score, outcomes);
            last = Some(s);
        }
        if barrier.wait().is_leader() {
            let mut d = done.lock().unwrap();
            if !d.stopped {
                for s in scores().filter(|&s| !is_solved(s)) {
                    let value = nearest(&d.outcomes, s).equity(s, &d.equity);
                    d.equity.0[s[0] as usize * 30 + s[1] as usize] = value;
                }
            }
        }
        barrier.wait();
        if done.lock().unwrap().stopped {
            return;
        }
    }
}

/// Solves one score and saves it. Returns the mano's match equity and how hands end.
fn solve<'a>(
    o: &Options,
    shared: &'a Shared,
    last: Option<Solver<'a>>,
    score: [u8; 2],
    equity: Arc<Equity>,
) -> (Solver<'a>, f32, Outcomes) {
    let t = Instant::now();
    // Merging similar cards in the endgames saves half the time. It costs a little
    // accuracy when somebody needs one point, and there is no hurry there.
    let close = score.contains(&29);
    let settings = Settings { merge: !close, ..Settings::default() };
    let mut s = match last {
        Some(old) => Solver::after(old, equity.clone(), score, settings, 60, 0.5),
        None => Solver::new(shared, equity.clone(), score, settings, Memory::default()),
    };
    // Early in the match there are more ways to bet, so it takes longer.
    let early = score.iter().filter(|&&s| s <= 20).count();
    let budget = o.seconds * if close { 1.0 } else { [1.35, 1.35, 2.0][early] };
    while s.iterations < 400 && t.elapsed().as_secs_f64() < budget {
        s.run(10);
    }
    let (gap, solved, early) = s.gap();
    // Real deals, unlike the solver's own figure, which treats suits roughly.
    let outcomes = s.simulate(1_000_000, 1);
    let value = outcomes.equity(score, &equity);
    println!(
                "{:>2}-{:<2} equity {value:.4} (solver {solved:.4}) gap {gap:.5} early {early:.5} {} iterations {:.0?}",
                score[0],
                score[1],
                s.iterations,
                t.elapsed()
            );
    let bytes = encode(&mut s, value, early as f32, &outcomes);
    save(&file(&o.dir, score), &bytes).expect("save");
    (s, value, outcomes)
}

/// Solves only these scores, in any order, with match equities estimated from what is in
/// the directory. This lets several machines share the work, with [`update_equity`] once
/// everyone's results are together.
pub fn run_some(o: &Options, scores: &[[u8; 2]]) -> Result<bool, String> {
    std::fs::create_dir_all(&o.dir).map_err(|e| e.to_string())?;
    let equity = Arc::new(load_equity(&o.dir)?);
    let start = Instant::now();
    let part = scores.len().div_ceil(o.threads).max(1);
    let finished = std::thread::scope(|scope| {
        let work = scores.chunks(part).map(|scores| {
            let equity = equity.clone();
            scope.spawn(move || {
                let shared = Shared::new();
                let mut last = None;
                for &score in scores.iter().filter(|&&s| !file(&o.dir, s).exists()) {
                    if start.elapsed() > o.limit {
                        return false;
                    }
                    last = Some(solve(o, &shared, last.take(), score, equity.clone()).0);
                }
                true
            })
        });
        let work: Vec<_> = work.collect();
        work.into_iter().all(|w| w.join().unwrap())
    });
    Ok(finished)
}

/// Outcomes at the closest score solved so far, if possible with the same score for
/// anyone who is close to winning.
fn nearest(outcomes: &HashMap<[u8; 2], Outcomes>, s: [u8; 2]) -> &Outcomes {
    let near = |o: &[u8; 2]| (0..2).all(|i| if s[i] > 20 { o[i] == s[i] } else { o[i] <= 20 });
    let distance = |o: &[u8; 2]| {
        let [a, b] = [0, 1].map(|i| (o[i] as i32 - s[i] as i32).pow(2));
        // Break ties the same way every time.
        (!near(o), a + b, o[0])
    };
    outcomes.iter().min_by_key(|(o, _)| distance(o)).unwrap().1
}

const MAGIC: &[u8; 4] = b"TRU2";

/// The solution in the form `advisor::Book` reads. Little-endian: magic, equity, gap,
/// outcomes, then the stored decisions. Needs a call to `Solver::gap` first.
pub fn encode(s: &mut Solver, value: f32, early: f32, outcomes: &Outcomes) -> Vec<u8> {
    let mut out: Vec<u8> = MAGIC.to_vec();
    out.extend(value.to_le_bytes());
    out.extend(early.to_le_bytes());
    out.extend((outcomes.0.len() as u16).to_le_bytes());
    for (o, n) in &outcomes.0 {
        let (winner, stake) = o.hand.unwrap_or((2, 0));
        out.extend([o.envido.unwrap_or(2), o.pot, o.falta as u8, winner, stake]);
        out.extend(n.to_le_bytes());
    }
    let nodes = s.export(f32::INFINITY);
    out.extend((nodes.len() as u16).to_le_bytes());
    for (p, actions, [led, lo, hi], strategy) in nodes {
        debug_assert!(matches!(p.envido, Envido::Open | Envido::Pending(_)));
        out.extend(p.early_key().to_le_bytes());
        out.extend([actions, led as u8]);
        out.extend(lo.to_le_bytes());
        out.extend(hi.to_le_bytes());
        out.extend(strategy);
    }
    out
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::File::create(&part)?.write_all(bytes)?;
    std::fs::rename(part, path)
}

/// Outcomes from a saved score.
fn load(path: &Path) -> Option<Outcomes> {
    let b = std::fs::read(path).ok()?;
    if b.get(..4)? != MAGIC {
        return None;
    }
    let n = u16::from_le_bytes(b.get(12..14)?.try_into().ok()?) as usize;
    let outcomes = b.get(14..14 + 9 * n)?.chunks_exact(9).map(|c| {
        let o = crate::first_trick::Outcome {
            envido: (c[0] < 2).then_some(c[0]),
            pot: c[1],
            falta: c[2] == 1,
            hand: (c[3] < 2).then_some((c[3], c[4])),
        };
        (o, u32::from_le_bytes(c[5..9].try_into().unwrap()))
    });
    Some(Outcomes(outcomes.collect()))
}

//! The whole hand at one match score, over the full deck.
//!
//! Everything up to the end of the first trick is solved here for all 1,476 classes of
//! both players at once. What follows is an [`endgame`](crate::endgame) per public
//! history, refreshed as often as it matters. Nothing is sampled.
//!
//! Two approximations are made: envido scores that have been declared are remembered in
//! groups, and card removal after the first trick works on strengths, with suits
//! accounted for on average.
use crate::classes::{Classes, Holding, NONE, STRENGTHS};
use crate::endgame::{self, dot, left, Graph, Mode, Payoff, Shape, Spot, Work, F, L, PAIRS};
use crate::gate::Gate;
use crate::public::{Act, Acts, Envido, Equity, Public, NO_SCORE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// First score of each group of declared envido scores. Large pots are rare, so they
/// make do with fewer groups.
fn buckets(pot: u8) -> &'static [u8] {
    match pot {
        0..=3 => &[0, 20, 26, 29, 31, 33],
        4..=5 => &[0, 26, 30, 32],
        _ => &[0, 31, 33],
    }
}

fn floor(score: u8, pot: u8) -> u8 {
    let b = buckets(pot);
    b[b.partition_point(|&b| b <= score) - 1]
}

/// Which hands can face each other once envido scores are known.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Relation {
    Any,
    /// The mano won the envido.
    PieAtMost,
    PieAbove,
}

/// Some of a player's classes: a slice of all of them, or of those with one strength.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Hands {
    /// Strength already played, or `NONE`.
    led: u8,
    lo: u16,
    hi: u16,
}

impl Hands {
    fn len(&self) -> usize {
        (self.hi - self.lo) as usize
    }
}

/// A factor per class of each player, see [`Shared::adjustment`].
type Adjustment = Rc<[Vec<f32>; 2]>;

/// Tables that do not depend on the match score.
pub struct Shared {
    pub classes: Classes,
    /// `[strength or 14][class * list length + position]`: joint probability relative to
    /// independence, stored so that opponents of any list are contiguous.
    joint: Vec<Vec<f32>>,
    /// Classes of each list, as `(class, slot, pair)`.
    lists: Vec<Vec<(u16, u8, u8)>>,
    slot_ok: [Vec<bool>; 3],
    graphs: RefCell<HashMap<Shape, Arc<Graph>>>,
    adjust: RefCell<HashMap<(Hands, Hands, Relation), Adjustment>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

impl Shared {
    pub fn new() -> Self {
        let c = Classes::new();
        let n = c.len();
        let mut lists = c.with.clone();
        lists.push((0..n as u16).map(|k| (k, 0, 0)).collect());
        let joint = lists.iter().map(|l| {
            (0..n)
                .flat_map(|k| {
                    let row = &c.given[k * n..(k + 1) * n];
                    l.iter().map(|&(o, ..)| row[o as usize] / c.prob[o as usize]).collect::<Vec<_>>()
                })
                .collect()
        });
        let slot_ok = [0, 1, 2].map(|s| c.cards.iter().map(|h| s == 0 || h[s] != h[s - 1]).collect());
        Shared {
            joint: joint.collect(),
            lists,
            slot_ok,
            classes: c,
            graphs: RefCell::default(),
            adjust: RefCell::default(),
        }
    }

    fn list(&self, led: u8) -> &[(u16, u8, u8)] {
        &self.lists[(led as usize).min(STRENGTHS)]
    }

    fn slice(&self, h: Hands) -> &[(u16, u8, u8)] {
        &self.list(h.led)[h.lo as usize..h.hi as usize]
    }

    /// The part of `h` with envido scores in `from..to`.
    fn scored(&self, h: Hands, from: u8, to: u8) -> Hands {
        let l = self.slice(h);
        let at = |x: u8| h.lo + l.partition_point(|&(k, ..)| self.classes.envido[k as usize] < x) as u16;
        Hands { lo: at(from), hi: at(to), ..h }
    }

    /// The part of a whole-hand slice that holds strength `s`.
    fn holding(&self, h: Hands, s: u8) -> Hands {
        let l = self.list(s);
        let at = |x: u16| l.partition_point(|&(k, ..)| k < x) as u16;
        Hands { led: s, lo: at(h.lo), hi: at(h.hi) }
    }

    /// The hands that can be held at a point of the first trick.
    fn hands_at(&self, public: &Public) -> ([Hands; 2], Relation) {
        let mut hands = [Hands { led: NONE, lo: 0, hi: self.classes.len() as u16 }; 2];
        let lead = public.played[0][0];
        if lead != NONE {
            hands[0] = self.holding(hands[0], lead);
        }
        let mut relation = Relation::Any;
        if let Envido::Accepted { mano, pie, .. } = public.envido {
            hands[0] = self.scored(hands[0], mano, mano + 1);
            if pie == NO_SCORE {
                hands[1] = self.scored(hands[1], 0, mano + 1);
                relation = Relation::PieAtMost;
            } else {
                hands[1] = self.scored(hands[1], pie, pie + 1);
                relation = Relation::PieAbove;
            }
        }
        (hands, relation)
    }

    /// Which of `theirs` player `me` can meet when holding this envido score.
    fn met(&self, me: usize, score: u8, theirs: Hands, rel: Relation) -> Range<usize> {
        let part = match (rel, me) {
            (Relation::Any, _) => theirs,
            (Relation::PieAtMost, 0) => self.scored(theirs, 0, score + 1),
            (Relation::PieAbove, 0) => self.scored(theirs, score + 1, 99),
            (Relation::PieAtMost, _) => self.scored(theirs, score, 99),
            (Relation::PieAbove, _) => self.scored(theirs, 0, score),
        };
        (part.lo - theirs.lo) as usize..(part.hi - theirs.lo) as usize
    }

    /// Probability of meeting `other`'s reach, for each hand of player `me`.
    fn mass(&self, me: usize, mine: Hands, theirs: Hands, rel: Relation, other: &[f32], out: &mut [f32]) {
        let width = self.list(theirs.led).len();
        let joint = &self.joint[(theirs.led as usize).min(STRENGTHS)];
        let mut last = (255, 0..0);
        for (&(k, ..), o) in self.slice(mine).iter().zip(out) {
            let score = self.classes.envido[k as usize];
            if last.0 != score {
                last = (score, self.met(me, score, theirs, rel));
            }
            let r = last.1.clone();
            let row = &joint[k as usize * width + theirs.lo as usize..][r.clone()];
            *o = dot(row, &other[r]);
        }
    }

    /// The part of `other`'s reach that the envido allows, for each hand of player `me`.
    /// Leaves out the effect of cards on each other, so it is much faster than `mass`.
    fn share(&self, me: usize, mine: Hands, theirs: Hands, rel: Relation, other: &[f32], out: &mut Vec<f32>) {
        out.clear();
        if rel == Relation::Any {
            out.resize(mine.len(), 1.0);
            return;
        }
        let total: f32 = other.iter().sum();
        let mut last = (255, 0.0);
        out.extend(self.slice(mine).iter().map(|&(k, ..)| {
            let score = self.classes.envido[k as usize];
            if last.0 != score {
                let sum: f32 = other[self.met(me, score, theirs, rel)].iter().sum();
                last = (score, if total > 0.0 { sum / total } else { 0.0 });
            }
            last.1
        }));
    }

    pub fn graph(&self, shape: Shape) -> Arc<Graph> {
        if let Some(g) = self.graphs.borrow().get(&shape) {
            return g.clone();
        }
        let g = Arc::new(Graph::new(&self.classes, shape));
        self.graphs.borrow_mut().insert(shape, g.clone());
        g
    }

    /// Per class, exact chance of meeting these opponents over the estimate from strengths
    /// and envido scores that endgames use. Corrects for suits.
    fn adjustment(&self, hands: [Hands; 2], rel: Relation) -> Adjustment {
        let key = (hands[0], hands[1], rel);
        if let Some(a) = self.adjust.borrow().get(&key) {
            return a.clone();
        }
        let c = &self.classes;
        let out = [0, 1].map(|me| {
            let (mine, theirs) = (hands[me], hands[1 - me]);
            // Opponents by their three strengths.
            let mut by_cards: HashMap<[u8; 3], f32> = HashMap::new();
            let prior: Vec<f32> = self
                .slice(theirs)
                .iter()
                .map(|&(o, ..)| {
                    let p = c.prob[o as usize];
                    *by_cards.entry(c.cards[o as usize]).or_default() += p;
                    p
                })
                .collect();
            let mut exact = vec![0.0; mine.len()];
            self.mass(me, mine, theirs, rel, &prior, &mut exact);
            let mut estimates: HashMap<[u8; 3], f32> = HashMap::new();
            let mut share = vec![];
            self.share(me, mine, theirs, rel, &prior, &mut share);
            let pick = self.slice(mine).iter().zip(exact).zip(share).map(|((&(k, ..), e), share)| {
                let cards = c.cards[k as usize];
                let guess = *estimates.entry(cards).or_insert_with(|| {
                    by_cards
                        .iter()
                        .map(|(o, p)| {
                            let seen: f32 = cards.iter().flat_map(|&a| o.map(|b| left(a, b))).product();
                            p * seen
                        })
                        .sum()
                });
                if guess * share > 0.0 {
                    e / (guess * share)
                } else {
                    0.0
                }
            });
            pick.collect()
        });
        let out = Rc::new(out);
        self.adjust.borrow_mut().insert(key, out.clone());
        out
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

/// How much match equity a hand of one point moves.
fn swing(equity: &Equity, score: [u8; 2]) -> f32 {
    let p = Public::new(score);
    (p.payoff(equity, 0) - p.payoff(equity, 1)).max(1e-6)
}

/// Later iterations are closer to the solution, so they count for more.
fn average_weight(iteration: u32) -> f32 {
    (iteration as f32 / 100.0).powi(3)
}

fn add(out: &mut [f32], x: &[f32]) {
    out.iter_mut().zip(x).for_each(|(o, x)| *o += x);
}

#[derive(Clone, Copy, Debug)]
enum Next {
    Node(u32),
    Leaf(u32),
    /// The hand is over, worth this much to the mano.
    End(f32),
    Nothing,
}

enum Edge {
    Call(Next),
    /// Envido scores are compared: `(hands, relation, what follows)`.
    Show(Vec<([Hands; 2], Relation, Next)>),
    /// By strength.
    Cards([Next; STRENGTHS]),
}

struct Node {
    hands: [Hands; 2],
    rel: Relation,
    actor: u8,
    acts: Acts,
    /// Cards first, sharing one edge, then calls.
    edges: Vec<Edge>,
    cards: usize,
    offset: usize,
    reach: [usize; 2],
    /// Position in `Solver::gates`, if this node opens a branch that may be skipped.
    gate: Option<u32>,
    /// The envido is still open, so this decision is stored rather than solved live.
    early: bool,
}

/// A branch that is only revisited once enough play has gone through it. Until then its
/// last values stand, scaled by the opponent's current chance of getting there.
struct Branch {
    /// The branch's nodes are `first..=root`, and its leaves a range too.
    first: u32,
    root: u32,
    leaves: Range<usize>,
    pending: f32,
    open: bool,
    /// Reach since the last visit, and over how many iterations.
    since: [Vec<f32>; 2],
    count: u32,
    /// Total reach right now.
    now: [f32; 2],
    value: [Vec<f32>; 2],
}

/// The first trick is over; the rest is an endgame.
struct Leaf {
    public: Public,
    graph: Arc<Graph>,
    pay: Payoff,
    /// Which player is `L`.
    leader: usize,
    /// Chance of both first cards being available, relative to independence.
    seen: f32,
    /// Reach per pair since the last refresh, or empty if there was none.
    reach: [Vec<f32>; 2],
    /// Total reach right now.
    now: [f32; 2],
    /// Chance that two hands that get here do not contradict what the envido told.
    possible: f32,
    /// Value per pair, given that the opponent gets here. Empty until the first visit.
    value: [Vec<f32>; 2],
    /// The average of that so far, weighted like the average strategy, and its weight.
    mean: ([Vec<f32>; 2], f32),
    /// Similar endgames learn together, though each is valued on its own ranges.
    memory: u32,
    /// Endgames that matter most get a table of their own.
    own: Option<Table>,
    /// Recent probability of getting here.
    weight: f32,
    visits: u32,
    /// Reach that has gone through since the last refresh.
    pending: f32,
    /// This endgame's own average strategy, once polished.
    average: Vec<f32>,
}

impl Leaf {
    /// Learns a little more about an endgame and values it. Returns how many passes it took.
    /// With a `weight`, keeps an average of the values too.
    fn refresh(&mut self, shared: &mut Table, work: &mut Work, weight: f32) -> usize {
        let (regret, visits) = self.own.as_mut().unwrap_or(shared);
        // The first visits have nothing to build on, so give them a head start.
        let passes = if *visits == 0 { 10 } else { 1 };
        let order = [self.leader, 1 - self.leader];
        // Work with total reach 1 so regrets keep a steady scale.
        let unit = order.map(|p| {
            let total: f32 = self.reach[p].iter().sum();
            self.reach[p].iter().map(|x| x / total).collect::<Vec<_>>()
        });
        for _ in 0..passes {
            let mode = Mode::Predict { average: 0.0, slip: 0.0 };
            let v = endgame::step(&self.graph, &self.pay, [&unit[0], &unit[1]], regret, &mut [], mode, work);
            for (i, p) in order.into_iter().enumerate() {
                self.value[p] = v[i].to_vec();
            }
            *visits += 1;
            self.visits += 1;
        }
        if weight > 0.0 {
            self.mean.1 += weight;
            let by = weight / self.mean.1;
            for (mean, v) in self.mean.0.iter_mut().zip(&self.value) {
                mean.resize(PAIRS, 0.0);
                mean.iter_mut().zip(v).for_each(|(m, v)| *m += (v - *m) * by);
            }
        }
        passes
    }
}

/// Regrets of an endgame, and how often it has been visited.
type Table = (Vec<f32>, u32);

/// What endgames have learned, carried over from one match score to the next.
#[derive(Default)]
pub struct Memory {
    ids: HashMap<MemoryKey, u32>,
    tables: Vec<Table>,
}

/// Shape, groups of first cards, what the envido told, and how close the match is.
type MemoryKey = (Shape, [u8; 2], [u8; 3], [u8; 2]);

impl Memory {
    pub fn megabytes(&self) -> usize {
        (self.tables.iter().map(|t| t.0.len()).sum::<usize>() * 4) >> 20
    }

    fn id(&mut self, p: &Public, shape: Shape) -> u32 {
        let card = |s: u8| [0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 4, 4, 4, 4][s as usize];
        let score = |s: u8| if s == NO_SCORE { 3 } else { (s >= 26) as u8 + (s >= 31) as u8 };
        let envido = match p.envido {
            Envido::Refused { winner } => [1, winner, 0],
            Envido::Accepted { mano, pie, .. } => [2, score(mano), score(pie)],
            _ => [0; 3],
        };
        let near = [0, 1].map(|q| p.need(q).min(6));
        let next = self.tables.len() as u32;
        let id = *self.ids.entry((shape, p.played[0].map(card), envido, near)).or_insert(next);
        if id == next {
            self.tables.push((vec![], 0));
        }
        id
    }
}

pub struct Settings {
    /// Refresh an endgame when this much probability has gone through it.
    pub refresh: f32,
    /// Likewise for whole branches of the first trick.
    pub branch: f32,
    /// Effort for endgames that only one player would reach, relative to the rest.
    pub curiosity: f32,
    /// Endgames reached more often than this get their own memory...
    pub own_above: f32,
    /// ...while it fits in this many megabytes.
    pub own_megabytes: usize,
    /// Processor cores to use.
    pub threads: usize,
    /// How often players act at random while learning, so that both also learn to answer
    /// plays that a perfect player never makes.
    pub slip: f32,
    /// Tell apart every declared envido score. Only for solving one that is known.
    pub exact: bool,
    pub ceiling: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            refresh: 1e-4,
            branch: 3e-5,
            curiosity: 0.1,
            own_above: 1e-5,
            own_megabytes: 400,
            threads: 1,
            slip: 0.002,
            exact: false,
            ceiling: 0.5,
        }
    }
}

/// Where a solver begins.
struct Start {
    public: Public,
    hands: [Hands; 2],
    relation: Relation,
}

pub struct Solver<'a> {
    pub shared: &'a Shared,
    /// Weight of each hand at the start.
    prior: [Vec<f32>; 2],
    /// When solving safely: the player it protects against, how, and their real range.
    gate: Option<(usize, Gate, Vec<f32>)>,
    /// What hands are worth where the envido is settled, `[player][hand]`, once measured.
    worth: Vec<Worth>,
    pub score: [u8; 2],
    equity: Arc<Equity>,
    center: f32,
    settings: Settings,
    nodes: Vec<Node>,
    leaves: Vec<Leaf>,
    gates: Vec<Branch>,
    pub memory: Memory,
    node_ids: HashMap<Public, u32>,
    /// The reverse.
    publics: Vec<Public>,
    leaf_ids: HashMap<Public, u32>,
    /// What `total` is expected to become; decides the current strategy.
    regret: Vec<f32>,
    total: Vec<f32>,
    average: Vec<f32>,
    reach: Vec<f32>,
    value: Vec<f32>,
    pub iterations: u32,
    pub refreshes: usize,
    /// One for each thread.
    work: Vec<Work>,
    value_sum: [f64; 3],
    own_bytes: usize,
    average_total: f32,
    /// Values of every action, by node, noted during a pass when wanted.
    noted: Option<HashMap<u32, Vec<f32>>>,
    stored_only: bool,
}

/// Branches that see less play than this say nothing about what hands are worth.
const RARE: f32 = 1e-7;
/// Stands for the pairs of an endgame in `Worth::hands`.
pub const ENDGAME: u8 = 14;

fn chance(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Each player's chance to win the match with every hand, at one point in a hand.
pub struct Worth {
    pub public: Public,
    /// Which hands: a strength already led or `NONE`, and a range of those classes. Or
    /// `ENDGAME` for pairs of cards.
    pub hands: [(u8, u16, u16); 2],
    /// Empty if the opponent hardly ever gets there.
    pub values: [Vec<f32>; 2],
    /// How often the opponent's play allows getting there.
    pub chance: [f32; 2],
}

/// Ways to solve an endgame again in the middle of a hand.
#[derive(Clone, Copy, Debug)]
pub enum Resolve {
    Plain(f32),
    Safe,
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Learn {
        weight: f32,
    },
    /// Play the strategy in `regret` without changing it.
    Follow,
    /// The same, but this player responds perfectly.
    Best(usize),
    /// The same, but only until the envido is settled.
    BestEarly(usize),
}

impl<'a> Solver<'a> {
    /// Solves a whole hand.
    pub fn new(
        shared: &'a Shared,
        equity: Arc<Equity>,
        score: [u8; 2],
        settings: Settings,
        memory: Memory,
    ) -> Self {
        let all = Hands { led: NONE, lo: 0, hi: shared.classes.len() as u16 };
        let start = Start { public: Public::new(score), hands: [all, all], relation: Relation::Any };
        let prior = [shared.classes.prob.clone(), shared.classes.prob.clone()];
        Self::build_from(shared, equity, &start, prior, settings, memory)
    }

    /// Solves the rest of the first trick from the middle of a hand. `weights`
    /// says how likely each player is to hold each class of hand and have got here.
    pub fn from_middle(
        shared: &'a Shared,
        equity: Arc<Equity>,
        public: &Public,
        weights: [&[f32]; 2],
        settings: Settings,
    ) -> Self {
        let (hands, relation) = shared.hands_at(public);
        let prior = [0, 1].map(|p| {
            let list = shared.slice(hands[p]);
            let mut w: Vec<f32> = list.iter().map(|&(k, ..)| weights[p][k as usize]).collect();
            let total: f32 = w.iter().sum();
            w.iter_mut().for_each(|w| *w /= total);
            w
        });
        // Declared scores multiply the tree unless they are already known.
        let exact = !matches!(public.envido, Envido::Open | Envido::Pending(_));
        let settings = Settings { exact, ..settings };
        let start = Start { public: *public, hands, relation };
        Self::build_from(shared, equity, &start, prior, settings, Memory::default())
    }

    fn build_from(
        shared: &'a Shared,
        equity: Arc<Equity>,
        start: &Start,
        prior: [Vec<f32>; 2],
        settings: Settings,
        memory: Memory,
    ) -> Self {
        let p = start.public;
        let score = p.score;
        let center = (p.payoff(&equity, 0) + p.payoff(&equity, 1)) / 2.0;
        let mut s = Solver {
            shared,
            prior,
            gate: None,
            worth: vec![],
            score,
            equity,
            center,
            settings,
            nodes: vec![],
            leaves: vec![],
            gates: vec![],
            memory,
            node_ids: HashMap::new(),
            publics: vec![],
            leaf_ids: HashMap::new(),
            regret: vec![],
            total: vec![],
            average: vec![],
            reach: vec![],
            value: vec![],
            iterations: 0,
            refreshes: 0,
            work: vec![],
            value_sum: [0.0; 3],
            own_bytes: 0,
            average_total: 0.0,
            noted: None,
            stored_only: false,
        };
        s.build(&p, start.hands, start.relation);
        let (mut offset, mut at) = (0, 0);
        for n in &mut s.nodes {
            n.offset = offset;
            offset += n.acts.len() * n.hands[n.actor as usize].len();
            for p in 0..2 {
                n.reach[p] = at;
                at += n.hands[p].len();
            }
        }
        s.regret = vec![0.0; offset];
        s.total = vec![0.0; offset];
        s.average = vec![0.0; offset];
        s.reach = vec![0.0; at];
        s.value = vec![0.0; at];
        s
    }

    /// How concentrated play is: endgames covering each share of the total.
    pub fn concentration(&self) -> Vec<(f32, usize)> {
        let mut m: Vec<f32> = self.leaves.iter().map(|l| l.weight).collect();
        m.sort_by(|a, b| b.total_cmp(a));
        let total: f32 = m.iter().sum();
        [0.5, 0.8, 0.9, 0.95, 0.98, 0.99, 0.999]
            .map(|q| {
                let mut acc = 0.0;
                let n = m
                    .iter()
                    .take_while(|x| {
                        acc += **x;
                        acc < q * total
                    })
                    .count();
                (q, n)
            })
            .to_vec()
    }

    pub fn describe(&self) -> String {
        let live = self.leaves.iter().filter(|l| l.visits > 0).count();
        format!(
            "{} nodes, {} MB; {} endgames, {live} seen, sharing {} tables, {} MB, {} refreshes",
            self.nodes.len(),
            ((self.regret.len() + self.reach.len()) * 8) >> 20,
            self.leaves.len(),
            self.memory.tables.len(),
            self.memory.megabytes(),
            self.refreshes
        )
    }

    fn end(&self, mano_equity: f32) -> Next {
        Next::End(mano_equity - self.center)
    }

    fn build(&mut self, p: &Public, hands: [Hands; 2], rel: Relation) -> Next {
        if p.trick == 1 {
            return self.build_leaf(p);
        }
        let actor = p.to_act();
        let acts = p.actions();
        let first = (self.nodes.len(), self.leaves.len());
        let mut edges = vec![];
        let cards = acts.iter().filter(|a| matches!(a, Act::Card(_))).count();
        if cards > 0 {
            let mut next = [Next::Nothing; STRENGTHS];
            for s in 0..STRENGTHS as u8 {
                let mut q = *p;
                q.play(s);
                let mut h = hands;
                h[actor] = self.shared.holding(h[actor], s);
                if h[actor].len() > 0 {
                    next[s as usize] = self.build(&q, h, rel);
                }
            }
            edges.push(Edge::Cards(next));
        }
        for &a in &acts[cards..] {
            if let (Envido::Pending(_), Act::Yes) = (p.envido, a) {
                edges.push(self.build_show(p, hands));
                continue;
            }
            let mut q = *p;
            let next = match q.call(a) {
                Some(w) => self.end(q.payoff(&self.equity, w)),
                None if q.match_over() => self.end(q.payoff_match_over()),
                None => self.build(&q, hands, rel),
            };
            edges.push(Edge::Call(next));
        }
        // Branches start when the envido is settled and when the mano leads.
        let opens = p.envido_was_last || p.log % 8 == 4 && p.raised_by == NONE;
        let early = matches!(p.envido, Envido::Open | Envido::Pending(_));
        let gate = opens.then(|| {
            self.gates.push(Branch {
                first: first.0 as u32,
                root: self.nodes.len() as u32,
                leaves: first.1..self.leaves.len(),
                pending: f32::INFINITY,
                open: true,
                since: hands.map(|h| vec![0.0; h.len()]),
                count: 0,
                now: [0.0; 2],
                value: hands.map(|h| vec![0.0; h.len()]),
            });
            self.gates.len() as u32 - 1
        });
        self.nodes.push(Node {
            hands,
            rel,
            actor: actor as u8,
            acts,
            edges,
            cards,
            offset: 0,
            reach: [0; 2],
            gate,
            early,
        });
        let id = self.nodes.len() as u32 - 1;
        self.node_ids.insert(*p, id);
        self.publics.push(*p);
        Next::Node(id)
    }

    fn build_show(&mut self, p: &Public, hands: [Hands; 2]) -> Edge {
        let mut out = vec![];
        let end = |b: usize| buckets(p.bets.accepted_points(p.falta())).get(b + 1).copied().unwrap_or(99);
        // If a side's win ends the match there is nothing left to tell apart.
        let mut over = [false; 2];
        for (w, scores) in [(0, (0, 0)), (1, (0, 1))] {
            let mut q = *p;
            q.show(scores.0, scores.1);
            if q.match_over() {
                over[w] = true;
                let rel = if w == 0 { Relation::PieAtMost } else { Relation::PieAbove };
                out.push((hands, rel, self.end(q.payoff_match_over())));
            }
        }
        let groups = buckets(p.bets.accepted_points(p.falta()));
        for (m, &from) in groups.iter().enumerate() {
            let mano = self.shared.scored(hands[0], from, end(m));
            if mano.len() == 0 {
                continue;
            }
            if !over[0] {
                let mut q = *p;
                q.show(from, 0);
                let h = [mano, self.shared.scored(hands[1], 0, end(m))];
                out.push((h, Relation::PieAtMost, self.build(&q, h, Relation::PieAtMost)));
            }
            for (b, &above) in groups.iter().enumerate().skip(m) {
                let pie = self.shared.scored(hands[1], above, end(b));
                // Within one group the pie can only win if the group has two scores.
                if over[1] || pie.len() == 0 || (b == m && above == 33) {
                    continue;
                }
                let mut q = *p;
                q.show(from, above + (b == m) as u8);
                q = canonical(&q);
                let h = [mano, pie];
                out.push((h, Relation::PieAbove, self.build(&q, h, Relation::PieAbove)));
            }
        }
        Edge::Show(out)
    }

    fn build_leaf(&mut self, p: &Public) -> Next {
        let (shape, pay) = endgame_of(p, &self.equity, self.center);
        let leader = p.leader as usize;
        let [m, q] = p.played[0];
        self.leaves.push(Leaf {
            public: *p,
            graph: self.shared.graph(shape),
            pay,
            leader,
            seen: left(m, q),
            possible: 1.0,
            reach: Default::default(),
            now: [0.0; 2],
            value: Default::default(),
            mean: Default::default(),
            memory: self.memory.id(p, shape),
            own: None,
            weight: 0.0,
            visits: 0,
            pending: f32::INFINITY,
            average: vec![],
        });
        let id = self.leaves.len() as u32 - 1;
        self.leaf_ids.insert(*p, id);
        Next::Leaf(id)
    }

    pub fn run(&mut self, iterations: u32) {
        self.noted = None;
        for _ in 0..iterations {
            let average = average_weight(self.iterations);
            self.average_total += average;
            if let Some((you, gate, _)) = &self.gate {
                self.prior[*you].iter_mut().zip(gate.reach()).for_each(|(to, r)| *to = r);
            }
            self.down(false);
            self.refresh_leaves(true);
            let value = self.up(Pass::Learn { weight: average });
            if let Some((you, gate, _)) = &mut self.gate {
                gate.learn(self.value[self.nodes.last().unwrap().reach[*you]..].iter().copied());
            }
            for (s, v) in self.value_sum.iter_mut().zip([value[0], value[1], 1.0]) {
                *s += v as f64 * average as f64;
            }
            self.iterations += 1;
        }
    }

    /// Estimated match equity of the mano, from each player's side.
    pub fn value(&self) -> [f64; 2] {
        let [m, p, w] = self.value_sum;
        [self.center as f64 + m / w, self.center as f64 - p / w]
    }

    /// The strategy while learning: `sigma` with occasional slips.
    fn shaky(&self, n: &Node, out: &mut Vec<f32>) {
        self.sigma(n, &self.regret, out);
        let len = n.hands[n.actor as usize].len();
        let k = n.acts.len();
        let slip = self.settings.slip;
        if n.cards < 2 {
            out.iter_mut().for_each(|s| *s = *s * (1.0 - slip) + slip / k as f32);
            return;
        }
        for (i, &(class, ..)) in self.shared.slice(n.hands[n.actor as usize]).iter().enumerate() {
            let ok = |a: usize| a >= n.cards || self.shared.slot_ok[a][class as usize];
            let even = slip / (0..k).filter(|&a| ok(a)).count() as f32;
            for a in (0..k).filter(|&a| ok(a)) {
                out[a * len + i] = out[a * len + i] * (1.0 - slip) + even;
            }
        }
    }

    /// Removes slips from an average strategy and scales it to sum to 1.
    fn steady(&self, s: &mut [f32]) {
        let k = s.len() as f32;
        s.iter_mut().for_each(|x| *x = (*x - 1.5 * self.settings.slip / k).max(0.0));
        let total: f32 = s.iter().sum();
        s.iter_mut().for_each(|x| *x /= total);
    }

    fn sigma(&self, n: &Node, source: &[f32], out: &mut Vec<f32>) {
        let len = n.hands[n.actor as usize].len();
        let k = n.acts.len();
        out.clear();
        out.resize(k * len, 0.0);
        let mut total = vec![0.0f32; len];
        let source = &source[n.offset..n.offset + k * len];
        for (s, r) in out.chunks_exact_mut(len).zip(source.chunks_exact(len)) {
            for i in 0..len {
                s[i] = r[i].max(0.0);
                total[i] += s[i];
            }
        }
        for s in out.chunks_exact_mut(len) {
            for i in 0..len {
                s[i] = if total[i] > 1e-20 { s[i] / total[i] } else { -1.0 };
            }
        }
        // Hands that have not learned anything play evenly over distinct actions.
        for (i, &(class, ..)) in self.shared.slice(n.hands[n.actor as usize]).iter().enumerate() {
            if out[i] < 0.0 {
                let ok = |a: usize| a >= n.cards || self.shared.slot_ok[a][class as usize];
                let count = (0..k).filter(|&a| ok(a)).count() as f32;
                (0..k).for_each(|a| out[a * len + i] = if ok(a) { 1.0 / count } else { 0.0 });
            }
        }
    }

    /// Spreads both players' reach. Skips branches that can wait, unless `all`.
    fn down(&mut self, all: bool) {
        let root = self.nodes.last().unwrap();
        for p in 0..2 {
            self.reach[root.reach[p]..][..self.prior[p].len()].copy_from_slice(&self.prior[p]);
        }
        if all {
            for l in &mut self.leaves {
                l.reach = Default::default();
            }
        }
        let mut sigma = vec![];
        let mut share = vec![];
        let mut sent = vec![];
        let curiosity = self.settings.curiosity * 0.5 / self.gates.len() as f32;
        let mut above = self.nodes.len();
        while above > 0 {
            let id = above - 1;
            let n = &self.nodes[id];
            if let Some(g) = n.gate {
                let g = &mut self.gates[g as usize];
                let [a, b] = [0, 1].map(|p| self.reach[n.reach[p]..][..n.hands[p].len()].iter().sum::<f32>());
                g.pending += a * b + curiosity * (a + b);
                g.open = all || g.pending >= self.settings.branch;
                g.now = [a, b];
                if !all {
                    g.count += 1;
                    for p in 0..2 {
                        add(&mut g.since[p], &self.reach[n.reach[p]..][..n.hands[p].len()]);
                    }
                }
                if !g.open {
                    above = g.first as usize;
                    continue;
                }
                if !all {
                    // Learn from everything that happened since the last visit.
                    let share = 1.0 / g.count as f32;
                    for p in 0..2 {
                        let to = &mut self.reach[n.reach[p]..][..n.hands[p].len()];
                        to.iter_mut().zip(&g.since[p]).for_each(|(t, s)| *t = s * share);
                        g.since[p].fill(0.0);
                    }
                    g.count = 0;
                }
                g.pending = 0.0;
            }
            above -= 1;
            let me = n.actor as usize;
            let len = n.hands[me].len();
            if all {
                self.sigma(n, &self.regret, &mut sigma)
            } else {
                self.shaky(n, &mut sigma)
            }
            let (below, here) = self.reach.split_at_mut(n.reach[0]);
            let own = [&here[..n.hands[0].len()], &here[n.hands[0].len()..][..n.hands[1].len()]];
            for (e, edge) in n.edges.iter().enumerate() {
                let a = if n.cards > 0 && e > 0 { n.cards + e - 1 } else { e };
                match edge {
                    Edge::Cards(next) => {
                        for (s, next) in next.iter().enumerate() {
                            let part = match next {
                                Next::Nothing | Next::End(_) => continue,
                                _ => self.shared.holding(n.hands[me], s as u8),
                            };
                            sent.clear();
                            sent.extend(self.shared.slice(part).iter().map(|&(k, slot, _)| {
                                let i = (k - n.hands[me].lo) as usize;
                                own[me][i] * sigma[slot as usize * len + i]
                            }));
                            match *next {
                                Next::Node(c) => {
                                    let c = &self.nodes[c as usize];
                                    below[c.reach[me]..][..sent.len()].copy_from_slice(&sent);
                                    below[c.reach[1 - me]..][..own[1 - me].len()]
                                        .copy_from_slice(own[1 - me]);
                                }
                                Next::Leaf(l) => {
                                    // The pie has just answered the mano's card.
                                    let l = &mut self.leaves[l as usize];
                                    let hands = [n.hands[0], part];
                                    for (p, reach, other) in [(0, own[0], &sent[..]), (1, &sent[..], own[0])]
                                    {
                                        let seen = l.public.played[0][1 - p];
                                        let free = |c: [u8; 2]| left(seen, c[0]) * left(seen, c[1]);
                                        let pairs = &self.shared.classes.pairs;
                                        let list = self.shared.slice(hands[p]);
                                        self.shared.share(
                                            p,
                                            hands[p],
                                            hands[1 - p],
                                            n.rel,
                                            other,
                                            &mut share,
                                        );
                                        let mut now = [0.0; PAIRS];
                                        let mut all = 0.0;
                                        for ((&(_, _, pair), r), s) in list.iter().zip(reach).zip(&share) {
                                            now[pair as usize] += r * s;
                                            all += r * free(pairs[pair as usize]);
                                        }
                                        for (x, c) in now.iter_mut().zip(pairs) {
                                            *x *= free(*c);
                                        }
                                        let sum: f32 = now.iter().sum();
                                        l.now[p] = all;
                                        l.possible = if all > 0.0 { sum / all } else { 0.0 };
                                        if sum > 0.0 {
                                            l.reach[p].resize(PAIRS, 0.0);
                                            add(&mut l.reach[p], &now);
                                        }
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                    Edge::Call(Next::Node(c)) => {
                        let c = &self.nodes[*c as usize];
                        let mine = &mut below[c.reach[me]..][..len];
                        for i in 0..len {
                            mine[i] = own[me][i] * sigma[a * len + i];
                        }
                        below[c.reach[1 - me]..][..own[1 - me].len()].copy_from_slice(own[1 - me]);
                    }
                    Edge::Call(_) => {}
                    Edge::Show(parts) => {
                        for (hands, _, next) in parts {
                            let Next::Node(c) = next else { continue };
                            let c = &self.nodes[*c as usize];
                            for p in 0..2 {
                                let from = (hands[p].lo - n.hands[p].lo) as usize;
                                let to = &mut below[c.reach[p]..][..hands[p].len()];
                                to.copy_from_slice(&own[p][from..][..to.len()]);
                                if p == me {
                                    to.iter_mut().zip(&sigma[a * len + from..]).for_each(|(x, s)| *x *= s);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Leaves outside closed branches.
    fn open_leaves(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut above = self.nodes.len();
        let mut leaf = self.leaves.len();
        while above > 0 {
            let n = &self.nodes[above - 1];
            above -= 1;
            if let Some(g) = n.gate {
                let g = &self.gates[g as usize];
                if !g.open {
                    // Leaves are numbered in the same order as nodes.
                    out.extend((g.leaves.end..leaf).map(|l| l as u32));
                    leaf = g.leaves.start;
                    above = g.first as usize;
                }
            }
        }
        out.extend((0..leaf).map(|l| l as u32));
        out
    }

    fn refresh_leaves(&mut self, clear: bool) {
        let Settings { refresh, curiosity, own_above, own_megabytes, threads, .. } = self.settings;
        // Every line of play spreads the two reaches over 14 cards each.
        let curiosity = curiosity * 7.0 / self.leaves.len() as f32;
        let mut due = vec![false; self.leaves.len()];
        // How much work each shared table has waiting.
        let mut load = vec![0u32; self.memory.tables.len()];
        for id in self.open_leaves() {
            let l = &mut self.leaves[id as usize];
            let [a, b] = [l.now[0] * l.possible, l.now[1]];
            l.weight += (a * b - l.weight) * (1.0 / (self.iterations as f32 + 1.0)).max(0.1);
            l.pending += a * b + curiosity * (a + b);
            let possible = l.reach.iter().all(|r| r.iter().sum::<f32>() > 0.0);
            if l.pending < refresh || !possible {
                continue;
            }
            l.pending = 0.0;
            due[id as usize] = true;
            load[l.memory as usize] += 1;
            let shared = &mut self.memory.tables[l.memory as usize];
            if shared.0.is_empty() {
                shared.0.resize(2 * l.graph.floats, 0.0);
            }
            if l.own.is_none() && self.iterations >= 5 && l.weight > own_above {
                let bytes = l.graph.floats * 8;
                if self.own_bytes + bytes <= own_megabytes << 20 {
                    self.own_bytes += bytes;
                    l.own = Some(shared.clone());
                }
            }
        }
        // Questions are answered from these averages. Solving in advance has no use for them.
        let weight = if clear && self.settings.exact { average_weight(self.iterations) } else { 0.0 };
        // Endgames that share a table stay on one thread, in order, so that results do not
        // depend on timing.
        let mut order: Vec<usize> = (0..load.len()).filter(|&t| load[t] > 0).collect();
        order.sort_by_key(|&t| (std::cmp::Reverse(load[t]), t));
        let mut total = vec![0; threads];
        let mut thread_of = vec![0; load.len()];
        for t in order {
            let least = (0..threads).min_by_key(|&i| total[i]).unwrap();
            total[least] += load[t];
            thread_of[t] = least;
        }
        let mut parts: Vec<Vec<&mut Leaf>> = (0..threads).map(|_| vec![]).collect();
        for (l, _) in self.leaves.iter_mut().zip(due).filter(|(_, due)| *due) {
            parts[thread_of[l.memory as usize]].push(l);
        }
        let mut tables: Vec<Vec<Option<&mut Table>>> = (0..threads).map(|_| vec![]).collect();
        for (t, &thread) in self.memory.tables.iter_mut().zip(&thread_of) {
            tables.iter_mut().for_each(|x| x.push(None));
            *tables[thread].last_mut().unwrap() = Some(t);
        }
        self.work.resize_with(threads, Work::default);
        let mut jobs = parts.into_iter().zip(tables).zip(&mut self.work);
        let run = |((leaves, mut tables), work): ((Vec<&mut Leaf>, Vec<Option<&mut Table>>), &mut Work)| {
            let refresh = |l: &mut Leaf| {
                let done = l.refresh(tables[l.memory as usize].as_mut().unwrap(), work, weight);
                if clear {
                    l.reach = Default::default();
                }
                done
            };
            leaves.into_iter().map(refresh).sum::<usize>()
        };
        let first = jobs.next().unwrap();
        self.refreshes += if threads == 1 {
            run(first)
        } else {
            std::thread::scope(|s| {
                let others: Vec<_> = jobs.map(|job| s.spawn(move || run(job))).collect();
                run(first) + others.into_iter().map(|t| t.join().unwrap()).sum::<usize>()
            })
        };
    }

    /// A solver for a nearby score, starting from what `old` has learned.
    /// The old average strategy counts as much as `trust` times the next `planned`
    /// iterations.
    pub fn after(
        mut old: Self,
        equity: Arc<Equity>,
        score: [u8; 2],
        settings: Settings,
        planned: u32,
        trust: f32,
    ) -> Self {
        // Both solvers are in memory for a moment, so free whatever is not carried over.
        old.leaves.iter_mut().for_each(|l| l.reach = Default::default());
        // Regrets are in match equity. A point can be worth many times less at the new
        // score, and unscaled regrets would then take forever to overcome.
        // Shrinking them further lets what is learned here take over sooner.
        let shrink = 0.3 * swing(&equity, score) / swing(&old.equity, old.score);
        old.scale_regrets(shrink);
        (old.reach, old.value, old.noted) = (vec![], vec![], None);
        let learned = Spill::new([
            std::mem::take(&mut old.regret),
            std::mem::take(&mut old.total),
            std::mem::take(&mut old.average),
        ]);
        let memory = std::mem::take(&mut old.memory);
        let mut s = Solver::new(old.shared, equity, score, settings, memory);
        s.forget_unused();
        let weight = (0..planned).map(average_weight).sum::<f32>() * trust;
        s.adopt(old, learned.expect("room for a temporary file"), weight);
        s
    }

    fn scale_regrets(&mut self, by: f32) {
        let own = self.leaves.iter_mut().filter_map(|l| l.own.as_mut());
        let tables = own.chain(&mut self.memory.tables).map(|t| &mut t.0);
        for x in tables.chain([&mut self.regret, &mut self.total]).flatten() {
            *x *= by;
        }
    }

    /// Empties shared tables that no endgame of this score uses.
    fn forget_unused(&mut self) {
        let mut used = vec![false; self.memory.tables.len()];
        self.leaves.iter().for_each(|l| used[l.memory as usize] = true);
        for (t, _) in self.memory.tables.iter_mut().zip(used).filter(|(_, used)| !used) {
            *t = (vec![], 0);
        }
    }

    fn adopt(&mut self, mut old: Solver, mut learned: Spill, weight: f32) {
        let scale = weight / old.average_total;
        self.average_total = weight;
        let key = |p: &Public| Public { score: [0; 2], pot: 0, ..*p };
        let before: HashMap<Public, u32> = old.node_ids.iter().map(|(p, &id)| (key(p), id)).collect();
        for (p, &id) in &self.node_ids {
            let Some(&o) = before.get(&key(p)) else { continue };
            let (n, o) = (&self.nodes[id as usize], &old.nodes[o as usize]);
            if n.acts[..] == o.acts[..] && n.hands == o.hands {
                let size = n.acts.len() * n.hands[n.actor as usize].len();
                for (i, to) in [&mut self.regret, &mut self.total, &mut self.average].into_iter().enumerate()
                {
                    learned.read(i, o.offset, &mut to[n.offset..][..size]);
                }
                self.average[n.offset..][..size].iter_mut().for_each(|a| *a *= scale);
            }
        }
        let before: HashMap<Public, u32> = old.leaf_ids.iter().map(|(p, &id)| (key(p), id)).collect();
        for (p, &id) in &self.leaf_ids {
            let Some(&o) = before.get(&key(p)) else { continue };
            let (n, o) = (&mut self.leaves[id as usize], &mut old.leaves[o as usize]);
            if n.graph.shape == o.graph.shape {
                if let Some(own) = o.own.take().filter(|_| o.weight > self.settings.own_above / 3.0) {
                    self.own_bytes += own.0.len() * 4;
                    n.own = Some(own);
                }
                // Values stay behind: they belong to the old score, and branches that are
                // rarely visited would go on using them for a long time.
                n.weight = o.weight;
            }
        }
    }

    /// Match equity of each action for the player to act, if both follow the average
    /// strategy.
    pub fn action_values(&mut self, p: &Public, h: &Holding) -> Option<Vec<f32>> {
        if self.noted.is_none() {
            self.measure(if self.settings.exact { 0 } else { 30 });
        }
        let &id = self.node_ids.get(p)?;
        let n = &self.nodes[id as usize];
        let me = p.to_act();
        let hands = n.hands[me];
        let i = self.shared.slice(hands).partition_point(|&(k, ..)| k < h.class);
        let center = if me == 0 { self.center } else { 1.0 - self.center };
        let values = &self.noted.as_ref()?[&id];
        (i < hands.len()).then(|| (0..n.acts.len()).map(|a| center + values[a * hands.len() + i]).collect())
    }

    pub fn knows(&self, p: &Public) -> bool {
        let p = if self.settings.exact { *p } else { canonical(p) };
        self.node_ids.contains_key(&p)
    }

    pub fn into_memory(self) -> Memory {
        self.memory
    }

    /// Plays random hands with the average strategy and counts how they end.
    pub fn simulate(&self, hands: usize, seed: u64) -> Outcomes {
        let c = &self.shared.classes;
        let mut rng = seed;
        // SplitMix64.
        let mut random = move || {
            rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = rng;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut out = Outcomes::default();
        for _ in 0..hands {
            let deal = loop {
                let [a, b] = [0; 2].map(|_: i32| &c.hands[(random() % c.hands.len() as u64) as usize]);
                if crate::cards::disjoint(&a.0, &b.0) {
                    break [a.1, b.1];
                }
            };
            let mut held = deal.map(|k| Holding::new(c, k as usize));
            let mut p = Public::new(self.score);
            let mut end = Outcome::default();
            loop {
                let me = p.to_act();
                let mut s = [0.0; 8];
                self.strategy(&p, &held[me], &mut s);
                let acts = p.actions();
                let mut x = (random() >> 40) as f32 / (1u64 << 24) as f32;
                let mut pick = 0;
                for (a, &s) in s[..acts.len()].iter().enumerate().filter(|(_, &s)| s > 0.0) {
                    pick = a;
                    x -= s;
                    if x < 0.0 {
                        break;
                    }
                }
                let before = p.score;
                let won = match acts[pick] {
                    Act::Card(slot) => {
                        let strength = held[me].cards[slot as usize];
                        held[me] = held[me].without(slot as usize);
                        p.play(strength)
                    }
                    Act::Yes if matches!(p.envido, Envido::Pending(_)) => {
                        let [m, q] = deal.map(|k| c.envido[k as usize]);
                        end.falta = !p.bets.can(crate::envido::Call::Falta);
                        p.show(m, q);
                        None
                    }
                    a => p.call(a),
                };
                if p.score != before {
                    end.envido = Some((p.score[1] > before[1]) as u8);
                    end.pot = p.pot;
                }
                if won.is_some() || p.match_over() {
                    end.hand = won.map(|w| (w as u8, p.stake));
                    break;
                }
            }
            *out.0.entry(end).or_default() += 1;
        }
        out
    }

    /// First-trick strategies worth keeping: `(situation, actions, hands, strategy)`,
    /// strategies being `[action][hand]` without the last action, in 63rds, followed by
    /// what each action costs against the best one, see [`cost_byte`]. Needs a call to
    /// [`gap`](Self::gap) first.
    ///
    /// Bets before the envido is settled are always kept; later spots only if they come
    /// up at least `rare` of the time.
    pub fn export(&mut self, rare: f32) -> Vec<(Public, u8, [u16; 3], Vec<u8>)> {
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        let mut out = vec![];
        let mut sigma = vec![];
        let mut ids: Vec<_> = self.node_ids.iter().collect();
        ids.sort_by_key(|x| x.1);
        for (p, &id) in ids {
            let n = &self.nodes[id as usize];
            let [a, b] = [0, 1].map(|p| self.reach[n.reach[p]..][..n.hands[p].len()].iter().sum::<f32>());
            let early = matches!(p.envido, Envido::Open | Envido::Pending(_));
            if !early && a * b < rare {
                continue;
            }
            self.sigma(n, &self.regret, &mut sigma);
            let me = n.actor as usize;
            let hands = n.hands[me];
            let keep = (n.acts.len() - 1) * hands.len();
            let len = hands.len();
            let mut one = vec![0.0; n.acts.len()];
            for i in 0..len {
                (0..one.len()).for_each(|a| one[a] = sigma[a * len + i]);
                self.steady(&mut one);
                (0..one.len()).for_each(|a| sigma[a * len + i] = one[a]);
            }
            let mut bytes: Vec<u8> = sigma[..keep].iter().map(|s| (s * 63.0).round() as u8).collect();
            let values = &self.noted.as_ref().expect("measure the gap first")[&id];
            let list = self.shared.slice(hands);
            let ok =
                |a: usize, i: usize| a == 0 || a >= n.cards || self.shared.slot_ok[a][list[i].0 as usize];
            let best: Vec<f32> = (0..len)
                .map(|i| {
                    let all = (0..n.acts.len()).filter(|&a| ok(a, i)).map(|a| values[a * len + i]);
                    all.fold(f32::NEG_INFINITY, f32::max)
                })
                .collect();
            for a in 0..n.acts.len() {
                bytes.extend((0..len).map(|i| {
                    if ok(a, i) {
                        cost_byte(best[i] - values[a * len + i])
                    } else {
                        255
                    }
                }));
            }
            let led = hands.led as u16;
            out.push((*p, n.acts.len() as u8, [led, hands.lo, hands.hi], bytes));
        }
        std::mem::swap(&mut self.regret, &mut self.average);
        out
    }

    /// How much each player could still gain in the first trick, taking endgame values
    /// as given: `(average gain, value, gain if only deviating before the envido is
    /// settled)`.
    pub fn gap(&mut self) -> (f64, f64, f64) {
        self.measure(3)
    }

    /// Like `gap`, with endgame values averaged over this many iterations, or with 0 over
    /// all of the solving so far.
    fn measure(&mut self, rounds: u32) -> (f64, f64, f64) {
        if let Some((you, _, range)) = &self.gate {
            self.prior[*you].copy_from_slice(range);
        }
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        let refresh = std::mem::replace(&mut self.settings.refresh, 1e-6);
        let mut sums: Vec<[f32; 2 * PAIRS]> = vec![[0.0; 2 * PAIRS]; self.leaves.len()];
        for _ in 0..rounds {
            self.leaves.iter_mut().for_each(|l| l.pending = 0.0);
            self.refresh_leaves(false);
            for (sum, l) in sums.iter_mut().zip(&self.leaves) {
                sum.iter_mut().zip(l.value.iter().flatten()).for_each(|(s, v)| *s += v / rounds as f32);
            }
        }
        for (sum, l) in sums.iter().zip(&mut self.leaves) {
            if rounds == 0 && l.mean.1 > 0.0 {
                l.value.clone_from(&l.mean.0);
            } else if rounds > 0 {
                for (v, s) in l.value.iter_mut().zip(sum.chunks(PAIRS)) {
                    v.iter_mut().zip(s).for_each(|(v, s)| *v = *s);
                }
            }
        }
        drop(sums);
        self.settings.refresh = refresh;
        let doors = self.doors();
        let mut worth: Vec<Worth> = doors.iter().map(|&d| self.leaf_worth_of(d)).collect();
        self.leaves.iter_mut().for_each(|l| l.reach = Default::default());
        self.noted = Some(HashMap::new());
        let own = self.up(Pass::Follow);
        let noted = self.noted.take();
        let played: Vec<[Vec<f32>; 2]> = doors
            .iter()
            .map(|door| if let Next::Node(id) = door { [0, 1].map(|p| self.node_worth(*id, p)) } else { Default::default() })
            .collect();
        let best = [0, 1].map(|p| {
            let gain = self.up(Pass::Best(p))[p];
            let ceiling = self.settings.ceiling;
            for ((door, to), played) in doors.iter().zip(&mut worth).zip(&played) {
                if let Next::Node(id) = door {
                    to.values[p] = self.node_worth(*id, p);
                    to.values[p].iter_mut().zip(&played[p]).for_each(|(b, own)| *b = own + ceiling * (*b - own));
                    let n = &self.nodes[*id as usize];
                    to.chance[p] = self.reach[n.reach[1 - p]..][..n.hands[1 - p].len()].iter().sum();
                }
            }
            gain
        });
        self.worth = worth;
        let early = [0, 1].map(|p| self.up(Pass::BestEarly(p))[p]);
        self.noted = noted;
        std::mem::swap(&mut self.regret, &mut self.average);
        let gain = (best[0] + best[1] - own[0] - own[1]) as f64 / 2.0;
        let early = (early[0] + early[1] - own[0] - own[1]) as f64 / 2.0;
        (gain, self.center as f64 + (own[0] - own[1]) as f64 / 2.0, early)
    }

    /// Where play leaves the part of the hand that is stored: the envido has just been
    /// settled, or the first trick has ended without one.
    fn doors(&self) -> Vec<Next> {
        if self.settings.exact {
            // Everything after a first trick that was solved on the spot.
            return (0..self.leaves.len() as u32).map(Next::Leaf).collect();
        }
        let mut out = vec![];
        for n in self.nodes.iter().filter(|n| n.early) {
            for edge in &n.edges {
                let next: Vec<Next> = match edge {
                    Edge::Call(next) => vec![*next],
                    Edge::Show(parts) => parts.iter().map(|p| p.2).collect(),
                    Edge::Cards(next) => next.to_vec(),
                };
                out.extend(next.into_iter().filter(|next| match next {
                    Next::Node(c) => !self.nodes[*c as usize].early,
                    Next::Leaf(_) => true,
                    _ => false,
                }));
            }
        }
        out
    }

    fn center_for(&self, player: usize) -> f32 {
        if player == 0 {
            self.center
        } else {
            1.0 - self.center
        }
    }

    /// What each pair of cards is worth in an endgame, if its reach is still there.
    fn leaf_worth_of(&self, door: Next) -> Worth {
        let id = match door {
            Next::Leaf(l) => l as usize,
            Next::Node(id) => {
                let n = &self.nodes[id as usize];
                let public = self.publics[id as usize];
                return Worth { public, hands: n.hands.map(|h| (h.led, h.lo, h.hi)), values: Default::default(), chance: [0.0; 2] };
            }
            _ => unreachable!(),
        };
        let l = &self.leaves[id];
        let values = [0, 1].map(|p| {
            let total: f32 = l.reach[1 - p].iter().sum();
            if total < RARE || l.value[p].is_empty() {
                return vec![];
            }
            let met = l.graph.mass(&l.reach[1 - p]);
            let center = self.center_for(p);
            met.iter().zip(&l.value[p]).map(|(m, v)| center + v * total / m.max(1e-20)).map(chance).collect()
        });
        let chance = [0, 1].map(|p| l.reach[1 - p].iter().sum());
        Worth { public: l.public, hands: [(ENDGAME, 0, PAIRS as u16); 2], values, chance }
    }

    fn node_worth(&self, id: u32, p: usize) -> Vec<f32> {
        let n = &self.nodes[id as usize];
        let theirs = &self.reach[n.reach[1 - p]..][..n.hands[1 - p].len()];
        if theirs.iter().sum::<f32>() < RARE {
            return vec![];
        }
        let mut met = vec![0.0; n.hands[p].len()];
        self.shared.mass(p, n.hands[p], n.hands[1 - p], n.rel, theirs, &mut met);
        let center = self.center_for(p);
        let values = &self.value[n.reach[p]..];
        met.iter().zip(values).map(|(m, v)| center + v / m.max(1e-20)).map(chance).collect()
    }

    /// The match equity of one point.
    pub fn point(&self) -> f32 {
        swing(&self.equity, self.score) / 2.0
    }

    /// What hands are worth at each door, as `gap` found them last.
    pub fn worths(&self) -> &[Worth] {
        &self.worth
    }

    /// What each pair of cards is worth to a player in the endgame that starts here.
    pub fn endgame_worth(&mut self, p: &Public, player: usize) -> Option<Vec<f32>> {
        if self.noted.is_none() {
            self.measure(if self.settings.exact { 0 } else { 30 });
        }
        let id = *self.leaf_ids.get(&if self.settings.exact { *p } else { canonical(p) })?;
        let door = self.worth.iter().find(|w| w.public == self.leaves[id as usize].public)?;
        Some(door.values[player].clone()).filter(|v| !v.is_empty())
    }

    /// Solves for a strategy against which no hand of this player does better than it did
    /// before: `worth` by class of hand, as a chance to win the match.
    pub fn protect(&mut self, against: usize, worth: impl Fn(u16) -> f32) {
        let (n, me) = (self.nodes.last().unwrap(), 1 - against);
        let mut met = vec![0.0; n.hands[against].len()];
        self.shared.mass(against, n.hands[against], n.hands[me], n.rel, &self.prior[me], &mut met);
        let center = self.center_for(against);
        let hands = self.shared.slice(n.hands[against]).iter().zip(met);
        let old = hands.map(|(&(k, ..), met)| (worth(k) - center) * met).collect();
        let range = self.prior[against].clone();
        self.gate = Some((against, Gate::new(&range, old), range));
    }

    /// Solves every endgame on its own, exactly, for the ranges that the average
    /// strategy brings to it. This is what the app does for the one it is asked about.
    pub fn polish(&mut self, iterations: u32) {
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        std::mem::swap(&mut self.regret, &mut self.average);
        for l in &mut self.leaves {
            l.reach.iter_mut().for_each(|r| r.resize(PAIRS, 0.0));
            let sums = [0, 1].map(|p| l.reach[p].iter().sum::<f32>());
            let order = [l.leader, 1 - l.leader];
            // A trace of every hand, so that nothing is left undefined.
            let unit = order.map(|p| {
                let total = sums[p].max(1e-12);
                l.reach[p].iter().map(|x| x / total + 1e-5).collect::<Vec<_>>()
            });
            // Endgames that hardly ever happen need less care.
            let often = (sums[0] * sums[1]) as f64 > 1e-7;
            let mut e = endgame::Endgame::new(l.graph.clone(), l.pay, unit);
            e.run(if often { iterations } else { iterations / 5 });
            let v = e.pass(endgame::Mode::Average);
            for (i, p) in order.into_iter().enumerate() {
                l.value[p] = v[i].to_vec();
            }
            l.average = e.average;
        }
    }

    /// What a perfect opponent gains over the whole hand if every endgame is solved again
    /// on its own, as the app does.
    pub fn resolved_gap(&mut self, how: Resolve, iterations: u32) -> f64 {
        self.measure(if self.settings.exact { 0 } else { 20 });
        std::mem::swap(&mut self.regret, &mut self.average);
        self.down(true);
        let part = self.leaves.len().div_ceil(self.settings.threads);
        std::thread::scope(|s| {
            for leaves in self.leaves.chunks_mut(part) {
                s.spawn(move || {
                    for l in leaves {
                        l.reach.iter_mut().for_each(|r| r.resize(PAIRS, 0.0));
                        let sums = [0, 1].map(|p| l.reach[p].iter().sum::<f32>());
                        let order = [l.leader, 1 - l.leader];
                        let unit = order.map(|p| {
                            let r = l.reach[p].iter();
                            let bit = if sums[p] > 0.0 { 1e-6 } else { 1.0 };
                            r.map(|x| x / sums[p].max(1e-20) + bit).collect::<Vec<_>>()
                        });
                        let old = order.map(|p| if l.value[p].is_empty() { vec![0.0; PAIRS] } else { l.value[p].clone() });
                        for (side, p) in order.into_iter().enumerate() {
                            // Best responses need nothing but the other one's strategy.
                            let mut reach = unit.clone();
                            let mean = 1.0 / PAIRS as f32;
                            let mut e = match how {
                                Resolve::Plain(doubt) => {
                                    reach[side].iter_mut().for_each(|r| *r += doubt * mean);
                                    endgame::Endgame::new(l.graph.clone(), l.pay, reach)
                                }
                                Resolve::Safe => {
                                    let mut e = endgame::Endgame::new(l.graph.clone(), l.pay, reach);
                                    e.protect(side, old[side].clone());
                                    e
                                }
                            };
                            e.run(iterations);
                            l.value[p] = e.pass(Mode::Best(side))[side].to_vec();
                        }
                    }
                });
            }
        });
        self.leaves.iter_mut().for_each(|l| l.reach = Default::default());
        let best = [0, 1].map(|p| self.up(Pass::Best(p))[p]);
        std::mem::swap(&mut self.regret, &mut self.average);
        (best[0] + best[1]) as f64 / 2.0
    }

    /// What the hands of a player get at the start against the average strategy, if they
    /// answer perfectly: `(value, chance to meet)` by hand.
    pub fn best_answer(&mut self, p: usize, late: Option<Resolve>) -> Vec<(f32, f32)> {
        if let Some(how) = late {
            self.resolved_gap(how, 150);
        } else {
            self.measure(0);
        }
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

    /// What a perfect opponent gains over the whole hand if the first trick is solved again
    /// once the envido is settled, as the app does: `(before, after, doors solved)`.
    /// Doors that see less than `rare` of the play keep their stored values.
    pub fn door_gap(&mut self, iterations: u32, safe: bool, late: Option<Resolve>, rare: f32, limit: f64, ceiling: f32) -> (f64, f64, usize) {
        self.settings.ceiling = ceiling;
        self.measure(20);
        std::mem::swap(&mut self.regret, &mut self.average);
        let own: f32 = self.up(Pass::Follow).iter().sum();
        let classes = self.shared.classes.len();
        let mut jobs = vec![];
        for (door, worth) in self.doors().iter().zip(&self.worth) {
            let &Next::Node(id) = door else { continue };
            let n = &self.nodes[id as usize];
            let mut weights = Arc::new([vec![0.0f32; classes], vec![0.0f32; classes]]);
            let mut sums = [0.0; 2];
            for p in 0..2 {
                let reach = &self.reach[n.reach[p]..][..n.hands[p].len()];
                for (&(k, ..), r) in self.shared.slice(n.hands[p]).iter().zip(reach) {
                    Arc::get_mut(&mut weights).unwrap()[p][k as usize] = *r;
                    sums[p] += r;
                }
            }
            for p in 0..2 {
                if worth.values[p].is_empty() || sums[1 - p] < rare {
                    continue;
                }
                let mut by_class = vec![0.0; classes];
                for (&(k, ..), v) in self.shared.slice(n.hands[p]).iter().zip(&worth.values[p]) {
                    by_class[k as usize] = *v;
                }
                let by_class = Arc::new(by_class);
                for public in exact_scores(&worth.public) {
                    jobs.push((id, p, public, weights.clone(), sums[1 - p], by_class.clone()));
                }
            }
        }
        jobs.sort_by(|a, b| b.4.total_cmp(&a.4));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let found = std::sync::Mutex::new(vec![]);
        let clock = std::time::Instant::now();
        let equity = self.equity.clone();
        std::thread::scope(|s| {
            for _ in 0..self.settings.threads {
                s.spawn(|| {
                    let shared = Shared::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((id, p, public, weights, _, worth)) = jobs.get(i) else { break };
                        if clock.elapsed().as_secs_f64() > limit {
                            break;
                        }
                        let set = Settings { own_above: 1e-4, own_megabytes: 250, ..Settings::default() };
                        let (hands, _) = shared.hands_at(public);
                        if hands.iter().any(|h| h.len() == 0) {
                            continue;
                        }
                        let total: f32 = shared.slice(hands[1 - p]).iter().map(|&(k, ..)| weights[1 - p][k as usize]).sum();
                        if total < rare / 10.0 {
                            // Too rare to matter: count it as play goes on.
                            continue;
                        }
                        // Hands that never get here still need an answer.
                        let mut some = [weights[0].clone(), weights[1].clone()];
                        let theirs: f32 = shared.slice(hands[*p]).iter().map(|&(k, ..)| weights[*p][k as usize]).sum();
                        if theirs <= 0.0 {
                            some[*p] = shared.classes.prob.clone();
                        }
                        let mut m = Solver::from_middle(&shared, equity.clone(), public, [&some[0], &some[1]], set);
                        if safe {
                            m.protect(*p, |k| worth[k as usize]);
                        }
                        m.run(iterations);
                        let best = m.best_answer(*p, late);
                        let list = shared.slice(hands[*p]).iter().map(|&(k, ..)| k);
                        let best: Vec<_> = list.zip(best).map(|(k, (v, m))| (k, v * total, m * total)).collect();
                        found.lock().unwrap().push((*id, *p, best));
                    }
                });
            }
        });
        let before = [0, 1].map(|p| {
            self.up(Pass::Best(p));
            self.up_from(Pass::BestEarly(p), &HashMap::new())[p]
        });
        let mut after = [[0.0; 2]; 3];
        for (which, after) in after.iter_mut().enumerate() {
        *after = [0, 1].map(|p| {
            self.up(Pass::Best(p));
            let center = self.center_for(p);
            let mut sums: HashMap<u32, HashMap<u16, (f32, f32)>> = HashMap::new();
            for (id, _, best) in found.lock().unwrap().iter().filter(|f| f.1 == p) {
                let accepted = matches!(self.publics[*id as usize].envido, Envido::Accepted { .. });
                if which == 1 && accepted || which == 2 && !accepted {
                    continue;
                }
                let to = sums.entry(*id).or_default();
                for &(k, v, m) in best {
                    let to = to.entry(k).or_default();
                    to.0 += v;
                    to.1 += m;
                }
            }
            let mut fixed = HashMap::new();
            for (id, by_class) in sums {
                let n = &self.nodes[id as usize];
                let theirs = &self.reach[n.reach[1 - p]..][..n.hands[1 - p].len()];
                let mut met = vec![0.0; n.hands[p].len()];
                self.shared.mass(p, n.hands[p], n.hands[1 - p], n.rel, theirs, &mut met);
                let old = &self.value[n.reach[p]..];
                let hands = self.shared.slice(n.hands[p]).iter().zip(met).zip(old);
                // Rare scores that were skipped are worth what the hand is on average.
                let new = hands.map(|((&(k, ..), met), old)| {
                    let (v, m) = by_class.get(&k).copied().unwrap_or_default();
                    v - center * m + old * (1.0 - m / met.max(1e-20)).max(0.0)
                });
                fixed.insert(id, new.collect::<Vec<f32>>());
            }
            for (id, v) in &fixed {
                let at = self.nodes[*id as usize].reach[p];
                self.value[at..][..v.len()].copy_from_slice(v);
            }
            self.up_from(Pass::BestEarly(p), &fixed)[p]
        });
        }
        std::mem::swap(&mut self.regret, &mut self.average);
        let gain = |x: [f32; 2]| (x[0] + x[1] - own) as f64 / 2.0;
        let done = next.into_inner().min(jobs.len());
        println!("  {done} of {} situations solved; the next is reached {:?}", jobs.len(), jobs.get(done).map(|j| j.4));
        let point = self.point() as f64;
        println!("  refused only {:.4}, accepted only {:.4}", gain(after[1]) / point, gain(after[2]) / point);
        (gain(before), gain(after[0]), done)
    }

    /// Like `up` over the stored part only, leaving the values of all other nodes alone.
    fn up_from(&mut self, pass: Pass, _fixed: &HashMap<u32, Vec<f32>>) -> [f32; 2] {
        self.stored_only = true;
        let out = self.up(pass);
        self.stored_only = false;
        out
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

    fn up(&mut self, pass: Pass) -> [f32; 2] {
        let sh = self.shared;
        let mut sigma = vec![];
        let mut mine: Vec<f32> = vec![];
        let mut theirs: Vec<f32> = vec![];
        let mut sent: Vec<f32> = vec![];
        let mut buf: Vec<f32> = vec![];
        // Closed branches by their first node, outermost first.
        let mut closed: HashMap<u32, u32> = HashMap::new();
        for (i, g) in self.gates.iter().enumerate().filter(|(_, g)| !g.open) {
            let outer = closed.entry(g.first).or_insert(i as u32);
            if self.gates[*outer as usize].root < g.root {
                *outer = i as u32;
            }
        }
        let mut next_id = 0;
        while next_id < self.nodes.len() {
            let mut id = next_id;
            if let Some(&g) = closed.get(&(id as u32)) {
                let g = &self.gates[g as usize];
                id = g.root as usize;
                let n = &self.nodes[id];
                for p in 0..2 {
                    let scale = g.now[1 - p];
                    let to = &mut self.value[n.reach[p]..][..n.hands[p].len()];
                    to.iter_mut().zip(&g.value[p]).for_each(|(t, v)| *t = v * scale);
                }
                next_id = id + 1;
                continue;
            }
            next_id += 1;
            let n = &self.nodes[id];
            if self.stored_only && !n.early {
                continue;
            }
            let me = n.actor as usize;
            let you = 1 - me;
            let len = n.hands[me].len();
            let k = n.acts.len();
            if let Pass::Learn { .. } = pass {
                self.shaky(n, &mut sigma)
            } else {
                self.sigma(n, &self.regret, &mut sigma)
            }
            let r = [0, 1].map(|p| &self.reach[n.reach[p]..][..n.hands[p].len()]);
            let sign = if me == 0 { 1.0 } else { -1.0 };
            mine.clear();
            mine.resize(k * len, 0.0);
            theirs.clear();
            theirs.resize(n.hands[you].len(), 0.0);
            for (e, edge) in n.edges.iter().enumerate() {
                let a = if n.cards > 0 && e > 0 { n.cards + e - 1 } else { e };
                let mut end = |hands: [Hands; 2],
                               rel: Relation,
                               u: f32,
                               mine: &mut [f32],
                               theirs: &mut [f32]| {
                    let u = u * sign;
                    let at = [0, 1].map(|p| (hands[p].lo - n.hands[p].lo) as usize);
                    buf.clear();
                    buf.resize(hands[me].len(), 0.0);
                    sh.mass(me, hands[me], hands[you], rel, &r[you][at[you]..][..hands[you].len()], &mut buf);
                    for (m, b) in mine[a * len + at[me]..].iter_mut().zip(&buf) {
                        *m += u * b;
                    }
                    sent.clear();
                    sent.extend(
                        r[me][at[me]..][..hands[me].len()]
                            .iter()
                            .zip(&sigma[a * len + at[me]..])
                            .map(|(r, s)| r * s),
                    );
                    buf.clear();
                    buf.resize(hands[you].len(), 0.0);
                    sh.mass(you, hands[you], hands[me], rel, &sent, &mut buf);
                    for (t, b) in theirs[at[you]..].iter_mut().zip(&buf) {
                        *t -= u * b;
                    }
                };
                match edge {
                    Edge::Call(Next::End(u)) => end(n.hands, n.rel, *u, &mut mine, &mut theirs),
                    Edge::Call(Next::Node(c)) => {
                        let c = &self.nodes[*c as usize];
                        mine[a * len..][..len].copy_from_slice(&self.value[c.reach[me]..][..len]);
                        let v = &self.value[c.reach[you]..][..theirs.len()];
                        theirs.iter_mut().zip(v).for_each(|(t, v)| *t += v);
                    }
                    Edge::Call(_) => unreachable!(),
                    Edge::Show(parts) => {
                        for (hands, rel, next) in parts {
                            match next {
                                Next::End(u) => end(*hands, *rel, *u, &mut mine, &mut theirs),
                                Next::Node(c) => {
                                    let c = &self.nodes[*c as usize];
                                    let at = [0, 1].map(|p| (hands[p].lo - n.hands[p].lo) as usize);
                                    let v = &self.value[c.reach[me]..][..hands[me].len()];
                                    mine[a * len + at[me]..].iter_mut().zip(v).for_each(|(m, v)| *m += v);
                                    let v = &self.value[c.reach[you]..][..hands[you].len()];
                                    theirs[at[you]..].iter_mut().zip(v).for_each(|(t, v)| *t += v);
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                    Edge::Cards(next) => {
                        let fix = (me == 1).then(|| sh.adjustment(n.hands, n.rel));
                        let mut shares = [vec![], vec![]];
                        if me == 1 {
                            sh.share(1, n.hands[1], n.hands[0], n.rel, r[0], &mut shares[1]);
                        }
                        for (s, next) in next.iter().enumerate() {
                            let part = sh.holding(n.hands[me], s as u8);
                            let list = sh.slice(part);
                            match next {
                                Next::Nothing => {}
                                Next::Node(c) => {
                                    let c = &self.nodes[*c as usize];
                                    let v = &self.value[c.reach[me]..];
                                    for (&(class, slot, _), v) in list.iter().zip(v) {
                                        mine[slot as usize * len + (class - n.hands[me].lo) as usize] = *v;
                                    }
                                    let v = &self.value[c.reach[you]..][..theirs.len()];
                                    theirs.iter_mut().zip(v).for_each(|(t, v)| *t += v);
                                }
                                Next::Leaf(l) => {
                                    let l = &self.leaves[*l as usize];
                                    let fix = fix.as_ref().unwrap();
                                    let v = |p: usize| {
                                        let seen = l.public.played[0][1 - p];
                                        let scale = l.seen * l.now[1 - p];
                                        let mut out = [0.0f32; PAIRS];
                                        if l.value[p].is_empty() {
                                            return out;
                                        }
                                        for (i, c) in sh.classes.pairs.iter().enumerate() {
                                            out[i] =
                                                scale * l.value[p][i] * left(seen, c[0]) * left(seen, c[1]);
                                        }
                                        out
                                    };
                                    let vm = v(1);
                                    for &(class, slot, pair) in list {
                                        let i = (class - n.hands[1].lo) as usize;
                                        mine[slot as usize * len + i] =
                                            vm[pair as usize] * fix[1][i] * shares[1][i];
                                    }
                                    let vt = v(0);
                                    sent.clear();
                                    sent.extend(list.iter().map(|&(class, slot, _)| {
                                        let i = (class - n.hands[1].lo) as usize;
                                        r[1][i] * sigma[slot as usize * len + i]
                                    }));
                                    sh.share(0, n.hands[0], part, n.rel, &sent, &mut shares[0]);
                                    let mano = sh.slice(n.hands[0]).iter().zip(&fix[0]).zip(&shares[0]);
                                    for (t, ((&(_, _, pair), f), s)) in theirs.iter_mut().zip(mano) {
                                        *t += vt[pair as usize] * f * s;
                                    }
                                }
                                Next::End(_) => unreachable!(),
                            }
                        }
                    }
                }
            }
            if let Some(noted) = &mut self.noted {
                if n.early || self.settings.exact {
                    buf.clear();
                    buf.resize(len, 0.0);
                    sh.mass(me, n.hands[me], n.hands[you], n.rel, r[you], &mut buf);
                    let per_hand = mine.iter().enumerate().map(|(i, v)| v / buf[i % len].max(1e-20));
                    noted.insert(id as u32, per_hand.collect());
                }
            }
            let value = &mut self.value[n.reach[me]..][..len];
            let list = sh.slice(n.hands[me]);
            let ok = |a: usize, i: usize| a == 0 || a >= n.cards || sh.slot_ok[a][list[i].0 as usize];
            if pass == Pass::Best(me) || n.early && pass == Pass::BestEarly(me) {
                value.fill(f32::NEG_INFINITY);
                for a in 0..k {
                    for i in (0..len).filter(|&i| ok(a, i)) {
                        value[i] = value[i].max(mine[a * len + i]);
                    }
                }
            } else {
                value.fill(0.0);
                for a in 0..k {
                    for i in 0..len {
                        value[i] += sigma[a * len + i] * mine[a * len + i];
                    }
                }
            }
            if let Pass::Learn { weight } = pass {
                for a in 0..k {
                    let reg = &mut self.regret[n.offset + a * len..][..len];
                    let total = &mut self.total[n.offset + a * len..][..len];
                    let avg = &mut self.average[n.offset + a * len..][..len];
                    for i in (0..len).filter(|&i| ok(a, i)) {
                        let gain = mine[a * len + i] - value[i];
                        total[i] = (total[i] + gain).max(0.0);
                        reg[i] = (total[i] + gain).max(0.0);
                        avg[i] += weight * r[me][i] * sigma[a * len + i];
                    }
                }
            }
            self.value[n.reach[you]..][..theirs.len()].copy_from_slice(&theirs);
            if let (Some(g), Pass::Learn { .. }) = (n.gate, pass) {
                let g = &mut self.gates[g as usize];
                for p in 0..2 {
                    let scale: f32 = self.reach[n.reach[1 - p]..][..n.hands[1 - p].len()].iter().sum();
                    if scale > 0.0 {
                        let from = &self.value[n.reach[p]..][..n.hands[p].len()];
                        g.value[p].iter_mut().zip(from).for_each(|(t, v)| *t = v / scale);
                    }
                    let to = &mut self.value[n.reach[p]..][..n.hands[p].len()];
                    to.iter_mut().zip(&g.value[p]).for_each(|(t, v)| *t = v * g.now[1 - p]);
                }
            }
        }
        let root = self.nodes.last().unwrap();
        [0, 1].map(|p| dot(&self.value[root.reach[p]..][..self.prior[p].len()], &self.prior[p]))
    }

    /// Average strategy of a hand, over `p.actions()`.
    pub fn strategy(&self, p: &Public, h: &Holding, out: &mut [f32; 8]) {
        let p = &if self.settings.exact { *p } else { canonical(p) };
        out.fill(0.0);
        let me = p.to_act();
        if p.trick == 0 {
            let Some(&id) = self.node_ids.get(p) else { return even(p, h, out) };
            let n = &self.nodes[id as usize];
            let hands = n.hands[me];
            let list = self.shared.slice(hands);
            let i = list.partition_point(|&(k, ..)| k < h.class);
            let len = hands.len();
            if i >= len {
                return even(p, h, out);
            }
            for a in 0..n.acts.len() {
                out[a] = self.average[n.offset + a * len + i];
            }
            let total: f32 = out.iter().sum();
            if total <= 1e-20 {
                return even(p, h, out);
            }
            out.iter_mut().for_each(|o| *o /= total);
            self.steady(&mut out[..n.acts.len()]);
            return;
        }
        let start = first_trick_end(p);
        match self.leaf_ids.get(&start).map(|&l| &self.leaves[l as usize]) {
            Some(l) => {
                let learned = l.own.as_ref().unwrap_or(&self.memory.tables[l.memory as usize]);
                let from = if l.average.is_empty() { &learned.0 } else { &l.average };
                if from.is_empty() {
                    return even(p, h, out);
                }
                l.graph.strategy(from, &spot(p), index(&self.shared.classes, p, h), out);
            }
            _ => even(p, h, out),
        }
    }
}

/// Large arrays set aside on disk while two solvers would otherwise share memory.
struct Spill {
    file: std::fs::File,
    starts: [u64; 3],
    buffer: Vec<u8>,
}

impl Spill {
    fn new(arrays: [Vec<f32>; 3]) -> std::io::Result<Spill> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("truco-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path)?;
        // Gone as soon as it is closed.
        std::fs::remove_file(path)?;
        let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
        let (mut starts, mut at) = ([0; 3], 0);
        for (start, a) in starts.iter_mut().zip(arrays) {
            *start = at;
            at += 4 * a.len() as u64;
            for x in a {
                out.write_all(&x.to_le_bytes())?;
            }
        }
        Ok(Spill { file: out.into_inner()?, starts, buffer: vec![] })
    }

    fn read(&mut self, array: usize, offset: usize, to: &mut [f32]) {
        self.buffer.resize(4 * to.len(), 0);
        let at = self.starts[array] + 4 * offset as u64;
        self.file.seek(SeekFrom::Start(at)).and_then(|_| self.file.read_exact(&mut self.buffer)).unwrap();
        for (x, b) in to.iter_mut().zip(self.buffer.chunks_exact(4)) {
            *x = f32::from_le_bytes(b.try_into().unwrap());
        }
    }
}

/// Match equity lost, squeezed into a byte that is finest near zero.
fn cost_byte(cost: f32) -> u8 {
    (cost.clamp(0.0, 1.0).sqrt() * 100.0).round() as u8
}

pub fn cost_from_byte(b: u8) -> f32 {
    (b as f32 / 100.0).powi(2)
}

/// The endgame that follows a finished first trick, with payoffs relative to `center`.
pub fn endgame_of(p: &Public, equity: &Equity, center: f32) -> (Shape, Payoff) {
    let leader = p.leader as usize;
    let map = |x: u8| {
        if x == NONE {
            NONE
        } else if x as usize == leader {
            L as u8
        } else {
            F as u8
        }
    };
    let max = [leader, 1 - leader].map(|q| (p.need(q) - 1).min(3));
    let shape = Shape {
        parda: p.trick_winner(0).is_none(),
        stake: p.stake,
        right: if p.stake == 4 { NONE } else { map(p.right) },
        max_raise: max.map(|m| if m < p.stake { 0 } else { m }),
    };
    let mut pay = [[0.0; 5]; 2];
    for (w, row) in pay.iter_mut().enumerate() {
        for stake in p.stake..=4 {
            let q = Public { stake, ..*p };
            let e = q.payoff(equity, if w == L { leader } else { 1 - leader }) - center;
            row[stake as usize] = if leader == 0 { e } else { -e };
        }
    }
    (shape, pay)
}

/// How a hand ended, in terms that carry over to other match scores.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Debug)]
pub struct Outcome {
    pub envido: Option<u8>,
    pub pot: u8,
    /// The pot was a falta envido, so it depends on the score.
    pub falta: bool,
    /// Winner and stake, unless the envido ended the match.
    pub hand: Option<(u8, u8)>,
}

#[derive(Clone, Default, Debug)]
pub struct Outcomes(pub std::collections::BTreeMap<Outcome, u32>);

impl Outcomes {
    /// Match equity of the mano at another score, if hands go the same way there.
    pub fn equity(&self, score: [u8; 2], equity: &Equity) -> f32 {
        let (mut sum, mut total) = (0.0, 0.0);
        for (o, &n) in &self.0 {
            let mut p = Public::new(score);
            if let Some(w) = o.envido {
                let pot = if o.falta { p.falta() } else { o.pot };
                let s = &mut p.score[w as usize];
                *s = (*s + pot).min(crate::public::TARGET);
            }
            let value = match o.hand {
                _ if p.match_over() => p.payoff_match_over(),
                Some((w, stake)) => {
                    p.stake = stake;
                    p.payoff(equity, w as usize)
                }
                None => (p.payoff(equity, 0) + p.payoff(equity, 1)) / 2.0,
            };
            sum += value as f64 * n as f64;
            total += n as f64;
        }
        (sum / total) as f32
    }
}

/// The situation as it was right after the first trick.
fn first_trick_end(p: &Public) -> Public {
    // Bets since then only change these fields, and the first trick's log is kept.
    let leader = p.trick_winner(0).unwrap_or(0) as u8;
    let mut q = Public { trick: 1, leader, late: 1, raised_by: NONE, ..*p };
    q.played[1] = [NONE; 2];
    q.played[2] = [NONE; 2];
    (q.stake, q.right) = p.first_bets;
    q
}

/// Position in the endgame's betting tree.
pub fn spot(p: &Public) -> Spot {
    let leader = p.trick_winner(0).unwrap_or(0);
    let led = p.played[p.trick as usize][p.leader as usize] != NONE;
    Spot {
        stage: (p.trick - 1) * 2 + led as u8,
        second: [p.played[1][leader], p.played[1][1 - leader]],
        history: p.late,
    }
}

/// Position of the acting player's hand in an endgame node.
pub fn index(c: &Classes, p: &Public, h: &Holding) -> usize {
    match p.cards_played(p.to_act()) {
        1 => c.pair(h.cards[0], h.cards[1]).unwrap(),
        2 => {
            let lead = p.played[2][p.leader as usize];
            if p.trick == 2 && lead != NONE {
                // Following in the last trick: only whether `L` wins matters.
                let l = p.trick_winner(0).unwrap_or(0);
                let l_wins = if p.leader as usize == l { lead >= h.cards[0] } else { h.cards[0] >= lead };
                lead as usize * 2 + l_wins as usize
            } else {
                h.cards[0] as usize
            }
        }
        // My last card is on the table and I am answering a raise.
        _ => p.played[2][p.to_act()] as usize,
    }
}

/// Replaces declared envido scores by the ones that stand for their bucket.
pub fn canonical(p: &Public) -> Public {
    let mut q = *p;
    if let Envido::Accepted { winner, mano, pie } = p.envido {
        let group = |x: u8| if x == NO_SCORE { x } else { floor(x, p.pot) };
        q.envido = Envido::Accepted { winner, mano: group(mano), pie: group(pie) };
    }
    q
}

fn even(p: &Public, h: &Holding, out: &mut [f32; 8]) {
    let acts = p.actions();
    let ok = |a: &Act| !matches!(a, Act::Card(s) if !h.distinct(*s as usize));
    let count = acts.iter().filter(|a| ok(a)).count() as f32;
    for (o, a) in out.iter_mut().zip(acts.iter()) {
        *o = if ok(a) { 1.0 / count } else { 0.0 };
    }
}

impl crate::response::Strategy for Solver<'_> {
    fn strategy(&self, p: &Public, h: &Holding, out: &mut [f32; 8]) {
        Solver::strategy(self, p, h, out)
    }
}

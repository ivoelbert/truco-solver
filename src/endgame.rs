//! Tricks two and three, solved for every pair of remaining cards at once.
//!
//! `L` leads the second trick: whoever won the first, or the mano after a parda. In
//! every case that reaches the third trick, `L` wins it with a card at least as good.
//!
//! The betting tree is the same whatever cards are played, so each of its nodes holds
//! all of them side by side: every lead in trick two, every lead and reply in trick
//! three. Nothing is sampled, so repeated [`step`]s converge smoothly.
use crate::classes::{Classes, NONE, STRENGTHS};
use std::collections::HashMap;
use std::rc::Rc;

pub mod real;

pub const L: usize = 0;
pub const F: usize = 1;
pub const PAIRS: usize = 101;
const S: usize = STRENGTHS;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Shape {
    /// First trick was a parda, rather than won by `L`.
    pub parda: bool,
    pub stake: u8,
    /// Who may raise: `L`, `F` or `NONE` for either.
    pub right: u8,
    /// Highest stake at which each player still gains from raising.
    pub max_raise: [u8; 2],
    /// Save time in trick three by grouping similar cards from trick two. Values are then
    /// slightly off and no longer cancel out between the players.
    pub merge: bool,
}

#[derive(Clone, Copy, Debug)]
enum Edge {
    /// Play a card, moving on to this node of the next stage.
    Cards(u32),
    /// Turn over the last card.
    Show,
    Call(u32),
    Fold,
    None,
}

/// Stages: 0 `L` leads trick two, 1 `F` follows, 2 trick three is led, 3 it is followed.
struct Node {
    stage: u8,
    actor: u8,
    /// Whether this is a turn to play, rather than an answer to a raise.
    turn: bool,
    stake: u8,
    actions: u8,
    offset: u32,
    reach: [u32; 2],
    /// Cards or show first, then calls.
    edges: [Edge; 3],
}

/// Public betting state, for finding a node again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Spot {
    pub stage: u8,
    /// Second trick: the lead, then the reply.
    pub second: [u8; 2],
    /// Every call and card so far, two bits each.
    pub history: u32,
}

/// Card removal is approximated per pair of cards: seeing one of `n` equal strengths
/// leaves `(n - 1) / n` of the chance of another. Unique cards are exact.
pub fn left(a: u8, b: u8) -> f32 {
    if a == b {
        1.0 - taken(a)
    } else {
        1.0
    }
}

fn taken(a: u8) -> f32 {
    match a {
        10..=13 => 1.0,
        3 | 7 => 0.5,
        _ => 0.25,
    }
}

fn bucket(s: u8) -> u8 {
    [0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 4, 4, 4, 4][s as usize]
}

/// Marks a position that does not exist, one past the end of the values it indexes.
const PAD: usize = 2 * PAIRS;

struct Tables {
    /// Chance of both pairs being dealt, `pair * pair`.
    both: Vec<f32>,
    /// Chance of each pair having seen each strength, `strength * pair`.
    seen: Vec<f32>,
    /// `[strength * S + other]` to `slot * PAIRS + pair`, or `PAD`.
    play: Vec<u16>,
    /// The reverse, `S * S` where the slot repeats the other card.
    unplay: Vec<u16>,
    /// For the two cards of each pair: strength, and chance lost when it is held.
    cards: [[u8; PAIRS]; 2],
    lost: [[f32; PAIRS]; 2],
    /// 1 where a pair's second slot is a different card.
    distinct: [f32; PAIRS],
}

pub struct Graph {
    pub shape: Shape,
    nodes: Vec<Node>,
    spots: HashMap<(u8, u32), u32>,
    pub floats: usize,
    reach_len: usize,
    t: Tables,
    /// Card combinations that reach trick three: `(lead, reply, group)`.
    combos: Vec<(u8, u8, u16)>,
    groups: usize,
    /// Winner of the hand when trick two ends it, `[lead][reply]`, 255 if it goes on.
    ends: [[u8; S]; S],
}

struct Builder {
    shape: Shape,
    nodes: Vec<Node>,
    spots: HashMap<(u8, u32), u32>,
}

impl Builder {
    fn may_raise(&self, p: u8, stake: u8) -> bool {
        stake < 4 && stake <= self.shape.max_raise[p as usize]
    }

    fn build(&mut self, stage: u8, stake: u8, raised_by: u8, right: u8, history: u32) -> u32 {
        let next = |act: u32| history * 4 + act;
        let (actor, edges, cards);
        if raised_by != NONE {
            actor = 1 - raised_by;
            cards = 0;
            let accept = Edge::Call(self.build(stage, stake + 1, NONE, actor, next(1)));
            let raise = if stake < 3 && self.may_raise(actor, stake + 1) {
                Edge::Call(self.build(stage, stake + 1, actor, right, next(2)))
            } else {
                Edge::None
            };
            edges = [accept, Edge::Fold, raise];
        } else {
            actor = match (stage, self.shape.parda) {
                (0, _) | (2, true) | (3, false) => L as u8,
                _ => F as u8,
            };
            cards = [2, 2, 1, 1][stage as usize];
            let play = if stage < 3 {
                Edge::Cards(self.build(stage + 1, stake, NONE, right, next(3)))
            } else {
                Edge::Show
            };
            let raise = if right != 1 - actor && self.may_raise(actor, stake) {
                Edge::Call(self.build(stage, stake, actor, right, next(2)))
            } else {
                Edge::None
            };
            edges = [play, raise, Edge::None];
        }
        let count = edges.iter().filter(|e| !matches!(e, Edge::None)).count() as u8;
        let actions = if cards > 0 { cards + count - 1 } else { count };
        self.nodes.push(Node {
            stage,
            actor,
            turn: cards > 0,
            stake,
            actions,
            offset: 0,
            reach: [0; 2],
            edges,
        });
        let id = self.nodes.len() as u32 - 1;
        self.spots.insert((stage, history), id);
        id
    }
}

impl Graph {
    pub fn new(classes: &Classes, shape: Shape) -> Self {
        let mut b = Builder { shape, nodes: vec![], spots: HashMap::new() };
        b.build(0, shape.stake, NONE, shape.right, 1);

        let mut ends = [[255; S]; S];
        let mut combos = vec![];
        let mut ids = HashMap::new();
        for c in 0..S as u8 {
            for f in 0..S as u8 {
                ends[c as usize][f as usize] = match (shape.parda, c.cmp(&f)) {
                    (_, std::cmp::Ordering::Greater) | (false, std::cmp::Ordering::Equal) => L as u8,
                    (true, std::cmp::Ordering::Less) => F as u8,
                    _ => {
                        let key = if shape.merge { (bucket(c), bucket(f)) } else { (c, f) };
                        let next = ids.len() as u16;
                        combos.push((c, f, *ids.entry(key).or_insert(next)));
                        255
                    }
                };
            }
        }
        let mut g = Graph {
            shape,
            nodes: b.nodes,
            spots: b.spots,
            floats: 0,
            reach_len: 0,
            t: Tables::new(classes),
            combos,
            groups: ids.len(),
            ends,
        };
        for i in 0..g.nodes.len() {
            let size = g.sizes(g.nodes[i].stage);
            let n = &mut g.nodes[i];
            n.offset = g.floats as u32;
            g.floats += n.actions as usize * size[n.actor as usize];
            for (at, len) in n.reach.iter_mut().zip(size) {
                *at = g.reach_len as u32;
                g.reach_len += len;
            }
        }
        g
    }

    /// Values each player has at a stage, over all cards on the table.
    fn sizes(&self, stage: u8) -> [usize; 2] {
        match stage {
            0 => [PAIRS, PAIRS],
            1 => [S * S, S * PAIRS],
            2 => [self.groups * S; 2],
            _ if self.shape.parda => [self.groups * S, self.groups * 2 * S],
            _ => [self.groups * 2 * S, self.groups * S],
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Chance that the opponent's reach is compatible with each of my pairs.
    pub fn mass(&self, other: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; PAIRS];
        times(&self.t.both, other, &mut out);
        out
    }

    /// How many card combinations are laid side by side at a stage.
    fn batches(&self, stage: u8) -> usize {
        [1, S, self.groups, self.groups][stage as usize]
    }

    /// Which of them a spot belongs to.
    fn batch(&self, stage: u8, spot: &Spot) -> usize {
        match stage {
            0 => 0,
            1 => spot.second[0] as usize,
            _ => {
                let combo = self.combos.iter().find(|c| [c.0, c.1] == spot.second);
                combo.expect("trick two did not end the hand").2 as usize
            }
        }
    }

    /// Strategy for one hand at a spot, over cards by slot and then calls.
    pub fn strategy(&self, sums: &[f32], spot: &Spot, index: usize, out: &mut [f32; 8]) -> usize {
        let n = &self.nodes[self.spots[&(spot.stage, spot.history)] as usize];
        let size = self.sizes(n.stage)[n.actor as usize];
        let batch = self.batch(n.stage, spot);
        let width = size / self.batches(n.stage);
        let k = n.actions as usize;
        let mut total = 0.0;
        for (a, o) in out[..k].iter_mut().enumerate() {
            *o = sums[n.offset as usize + a * size + batch * width + index].max(0.0);
            total += *o;
        }
        let repeated = n.turn && n.stage < 2 && self.t.distinct[index] == 0.0;
        for (a, o) in out[..k].iter_mut().enumerate() {
            let even = if repeated && a == 1 { 0.0 } else { 1.0 / (k as f32 - repeated as u8 as f32) };
            *o = if total > 1e-20 { *o / total } else { even };
        }
        k
    }
}

impl Tables {
    fn new(classes: &Classes) -> Self {
        let pairs = &classes.pairs;
        assert_eq!(pairs.len(), PAIRS);
        let one = |a: u8, p: &[u8; 2]| left(a, p[0]) * left(a, p[1]);
        let mut play = vec![PAD as u16; S * S];
        let mut unplay = vec![(S * S) as u16; 2 * PAIRS];
        for s in 0..S {
            for x in 0..S {
                if let Some(p) = classes.pair(s as u8, x as u8) {
                    let at = (s > x) as usize * PAIRS + p;
                    play[s * S + x] = at as u16;
                    unplay[at] = (s * S + x) as u16;
                }
            }
        }
        let each = |f: &dyn Fn(&[u8; 2]) -> f32| std::array::from_fn(|i| f(&pairs[i]));
        Tables {
            both: pairs.iter().flat_map(|a| pairs.iter().map(move |b| one(a[0], b) * one(a[1], b))).collect(),
            seen: (0..S as u8).flat_map(|a| pairs.iter().map(move |b| one(a, b))).collect(),
            play,
            unplay,
            cards: [0, 1].map(|s| std::array::from_fn(|i| pairs[i][s])),
            // Two equal cards count once, with both of them gone.
            lost: [
                each(&|p| 1.0 - one(p[0], p)),
                each(&|p| if p[0] == p[1] { 0.0 } else { 1.0 - one(p[1], p) }),
            ],
            distinct: each(&|p| (p[0] != p[1]) as u8 as f32),
        }
    }
}

/// `out = matrix * v`, with one row per output.
fn times(matrix: &[f32], v: &[f32], out: &mut [f32]) {
    for (row, o) in matrix.chunks_exact(v.len()).zip(out) {
        *o = dot(row, v);
    }
}

pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 16];
    let (x, y) = (a.chunks_exact(16), b.chunks_exact(16));
    let rest: f32 = x.remainder().iter().zip(y.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in x.zip(y) {
        for i in 0..16 {
            lanes[i] += x[i] * y[i];
        }
    }
    rest + lanes.iter().sum::<f32>()
}

/// `L`'s payoff by `[winner][stake]`; `F` gets the opposite.
pub type Payoff = [[f32; 5]; 2];

/// How a pass uses and updates the strategy.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Play the regret-matched strategy and update both players.
    /// Old positive and negative regrets are scaled by these factors first.
    Learn { positive: f32, negative: f32, average: f32 },
    /// Predictive CFR+: `regret` is followed by as many floats again, holding the
    /// totals, while its first half is what they are expected to become.
    /// Players act at random a small part of the time, `slip`, so that both also learn
    /// to answer plays that a perfect player never makes.
    Predict { average: f32, slip: f32 },
    /// Play the average strategy.
    Average,
    /// One player responds perfectly to the other's average strategy.
    Best(usize),
}

/// Scratch space, reusable between graphs.
#[derive(Default)]
pub struct Work {
    reach: Vec<f32>,
    value: Vec<f32>,
    sigma: Vec<f32>,
    /// Reach times strategy, `[action][hand]`.
    sent: Vec<f32>,
    mine: Vec<f32>,
    mass: Vec<f32>,
    back: Vec<f32>,
    /// Note the values of this node: `[action][hand]`, then the opponent's reach.
    note: Option<usize>,
    noted: Vec<f32>,
}

fn add(out: &mut [f32], x: &[f32]) {
    out.iter_mut().zip(x).for_each(|(o, x)| *o += x);
}

fn add_scaled(out: &mut [f32], x: &[f32], k: f32) {
    out.iter_mut().zip(x).for_each(|(o, x)| *o += x * k);
}

fn add_product(out: &mut [f32], x: &[f32], y: &[f32]) {
    out.iter_mut().zip(x.iter().zip(y)).for_each(|(o, (x, y))| *o += x * y);
}

fn ratio(part: f32, total: f32) -> f32 {
    if total > 0.0 {
        part / total
    } else {
        0.0
    }
}

impl Graph {
    /// Total reach of the opponent compatible with each hand of `me`.
    fn opponent_mass(&self, stage: u8, me: usize, other: &[f32], out: &mut [f32]) {
        let t = &self.t;
        match stage {
            0 => times(&t.both, other, out),
            1 if me == F => {
                for (r, out) in other.chunks_exact(S).zip(out.chunks_exact_mut(PAIRS)) {
                    let total: f32 = r.iter().sum();
                    for j in 0..PAIRS {
                        let (a, b) = (r[t.cards[0][j] as usize], r[t.cards[1][j] as usize]);
                        out[j] = total - a * t.lost[0][j] - b * t.lost[1][j];
                    }
                }
            }
            1 => {
                for (r, out) in other.chunks_exact(PAIRS).zip(out.chunks_exact_mut(S)) {
                    out.fill(r.iter().sum());
                    for j in 0..PAIRS {
                        out[t.cards[0][j] as usize] -= r[j] * t.lost[0][j];
                        out[t.cards[1][j] as usize] -= r[j] * t.lost[1][j];
                    }
                }
            }
            2 => {
                for (r, out) in other.chunks_exact(S).zip(out.chunks_exact_mut(S)) {
                    let total: f32 = r.iter().sum();
                    for x in 0..S {
                        out[x] = total - r[x] * taken(x as u8);
                    }
                }
            }
            _ if out.len() < other.len() => {
                out.iter_mut().zip(other.chunks_exact(2)).for_each(|(o, r)| *o = r[0] + r[1]);
            }
            _ => out.chunks_exact_mut(2).zip(other).for_each(|(o, r)| o.fill(*r)),
        }
    }

    fn add_slips(&self, n: &Node, len: usize, slip: f32, sigma: &mut [f32]) {
        let k = n.actions as f32;
        for (a, s) in sigma.chunks_exact_mut(len).enumerate() {
            if n.turn && n.stage < 2 {
                for (i, s) in s.iter_mut().enumerate() {
                    let d = self.t.distinct[i % PAIRS];
                    let even = if a == 1 { d } else { 1.0 } / (k - 1.0 + d);
                    *s = *s * (1.0 - slip) + slip * even;
                }
            } else {
                s.iter_mut().for_each(|s| *s = *s * (1.0 - slip) + slip / k);
            }
        }
    }

    fn match_regrets(&self, n: &Node, source: &[f32], len: usize, sigma: &mut [f32], total: &mut Vec<f32>) {
        let k = n.actions as usize;
        total.clear();
        total.resize(len, 0.0);
        for a in 0..k {
            let (s, r) = (&mut sigma[a * len..][..len], &source[a * len..][..len]);
            for i in 0..len {
                s[i] = r[i].max(0.0);
                total[i] += s[i];
            }
        }
        total.iter_mut().for_each(|t| *t = if *t > 1e-20 { 1.0 / *t } else { 0.0 });
        let cards = n.turn && n.stage < 2;
        for a in 0..k {
            let s = &mut sigma[a * len..][..len];
            if cards {
                // Two equal cards are one choice.
                for (s, total) in s.chunks_exact_mut(PAIRS).zip(total.chunks_exact(PAIRS)) {
                    for i in 0..PAIRS {
                        let d = self.t.distinct[i];
                        let even = if a == 1 { d } else { 1.0 } / (k as f32 - 1.0 + d);
                        s[i] = if total[i] > 0.0 { s[i] * total[i] } else { even };
                    }
                }
            } else {
                let even = 1.0 / k as f32;
                for i in 0..len {
                    s[i] = if total[i] > 0.0 { s[i] * total[i] } else { even };
                }
            }
        }
    }
}

/// One full pass. `reach` holds both players' weights over pairs; `regret` and
/// `average` have `graph.floats` entries (`average` may be empty while learning).
/// Returns each player's value per pair, weighted by the opponent's reach.
pub fn step(
    g: &Graph,
    pay: &Payoff,
    reach: [&[f32]; 2],
    regret: &mut [f32],
    average: &mut [f32],
    mode: Mode,
    w: &mut Work,
) -> [[f32; PAIRS]; 2] {
    let t = &g.t;
    let leader3 = if g.shape.parda { L } else { F };
    w.reach.clear();
    w.reach.resize(g.reach_len, 0.0);
    w.value.resize(g.reach_len.max(w.value.len()), 0.0);
    w.sigma.resize(g.floats.max(w.sigma.len()), 0.0);
    let root = g.nodes.len() - 1;
    for p in [L, F] {
        w.reach[g.nodes[root].reach[p] as usize..][..PAIRS].copy_from_slice(reach[p]);
    }

    // Down: parents come after their children.
    for n in g.nodes.iter().rev() {
        let size = g.sizes(n.stage);
        let me = n.actor as usize;
        let len = size[me];
        let k = n.actions as usize;
        let at = n.offset as usize;
        let source = if let Mode::Learn { .. } | Mode::Predict { .. } = mode { &*regret } else { &*average };
        g.match_regrets(n, &source[at..at + k * len], len, &mut w.sigma[at..at + k * len], &mut w.mass);
        if let Mode::Predict { slip, .. } = mode {
            if slip > 0.0 {
                g.add_slips(n, len, slip, &mut w.sigma[at..at + k * len]);
            }
        }
        let sigma = &w.sigma[at..at + k * len];
        let (below, here) = w.reach.split_at_mut(n.reach[0] as usize);
        let own = [&here[..size[0]], &here[size[0]..size[0] + size[1]]];
        let calls = k - n.edges.iter().filter(|e| matches!(e, Edge::Call(_) | Edge::Fold)).count();
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::Call(c) => {
                    let child = &g.nodes[c as usize];
                    add_product(
                        &mut below[child.reach[me] as usize..][..len],
                        own[me],
                        &sigma[a * len..][..len],
                    );
                    add(&mut below[child.reach[1 - me] as usize..], own[1 - me]);
                    a += 1;
                }
                Edge::Fold => a += 1,
                Edge::Show => a = calls,
                Edge::None => {}
                Edge::Cards(c) => {
                    a = calls;
                    let child = &g.nodes[c as usize];
                    let (mine, theirs) = (child.reach[me] as usize, child.reach[1 - me] as usize);
                    match n.stage {
                        0 => {
                            let mut sent = [0.0; PAD + 1];
                            for s in 0..2 {
                                add_product(
                                    &mut sent[s * PAIRS..][..PAIRS],
                                    own[L],
                                    &sigma[s * PAIRS..][..PAIRS],
                                );
                            }
                            let to = &mut below[mine..][..S * S];
                            to.iter_mut().zip(&t.play).for_each(|(o, &i)| *o += sent[i as usize]);
                            for c in 0..S {
                                let to = &mut below[theirs + c * PAIRS..][..PAIRS];
                                add_product(to, own[F], &t.seen[c * PAIRS..][..PAIRS]);
                            }
                        }
                        1 => {
                            for &(c, f, group) in &g.combos {
                                let (c, f, group) = (c as usize, f as usize, group as usize);
                                let r = &own[F][c * PAIRS..][..PAIRS];
                                let to = &mut below[mine + group * S..][..S];
                                for y in 0..S {
                                    let i = t.play[f * S + y] as usize;
                                    if i != PAD {
                                        let (slot, p) = (i / PAIRS, i % PAIRS);
                                        to[y] += r[p] * sigma[slot * len + c * PAIRS + p];
                                    }
                                }
                                let r = &own[L][c * S..][..S];
                                let to = &mut below[theirs + group * S..][..S];
                                add(to, r);
                                to[f] -= r[f] * taken(f as u8);
                            }
                        }
                        _ => {
                            add_product(&mut below[mine..][..len], own[me], &sigma[..len]);
                            let to = below[theirs..].chunks_exact_mut(2 * S);
                            for (r, to) in own[1 - me].chunks_exact(S).zip(to) {
                                // Replies below, equal to and above the card led.
                                let mut lower = 0.0;
                                let total: f32 = r.iter().sum();
                                for d in 0..S {
                                    let equal = r[d] * (1.0 - taken(d as u8));
                                    let higher = total - lower - r[d];
                                    let (l, f) = if me == L {
                                        (lower + equal, higher)
                                    } else {
                                        (higher + equal, lower)
                                    };
                                    to[2 * d + 1] += l;
                                    to[2 * d] += f;
                                    lower += r[d];
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Up.
    for (id, n) in g.nodes.iter().enumerate() {
        let size = g.sizes(n.stage);
        let me = n.actor as usize;
        let you = 1 - me;
        let len = size[me];
        let k = n.actions as usize;
        let at = n.offset as usize;
        let r = [L, F].map(|p| &w.reach[n.reach[p] as usize..][..size[p]]);
        let sigma = &w.sigma[at..at + k * len];
        let (below, here) = w.value.split_at_mut(n.reach[0] as usize);
        let (first, second) = here[..size[0] + size[1]].split_at_mut(size[0]);
        let (value, theirs) = if me == L { (first, second) } else { (second, first) };
        theirs.fill(0.0);
        let sign = if me == L { 1.0 } else { -1.0 };
        let win = |winner: usize| sign * pay[winner][n.stake as usize];
        w.mine.resize((k * len).max(w.mine.len()), 0.0);
        w.mass.resize(len.max(size[you]).max(w.mass.len()), 0.0);
        w.back.resize(size[you].max(w.back.len()), 0.0);
        w.sent.resize(len.max(w.sent.len()), 0.0);
        let calls = k - n.edges.iter().filter(|e| matches!(e, Edge::Call(_) | Edge::Fold)).count();
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::None => {}
                Edge::Call(c) => {
                    let child = &g.nodes[c as usize];
                    w.mine[a * len..][..len].copy_from_slice(&below[child.reach[me] as usize..][..len]);
                    add(theirs, &below[child.reach[you] as usize..]);
                    a += 1;
                }
                Edge::Fold => {
                    // The one who raised takes the stake.
                    let u = win(you);
                    let mine = &mut w.mine[a * len..][..len];
                    g.opponent_mass(n.stage, me, r[you], mine);
                    mine.iter_mut().for_each(|m| *m *= u);
                    let sent = &mut w.sent[..len];
                    sent.fill(0.0);
                    add_product(sent, r[me], &sigma[a * len..][..len]);
                    let back = &mut w.back[..size[you]];
                    g.opponent_mass(n.stage, you, sent, back);
                    add_scaled(theirs, back, -u);
                    a += 1;
                }
                Edge::Show => {
                    a = calls;
                    let u = [win(F), win(L)];
                    let mine = &mut w.mine[..len];
                    g.opponent_mass(3, me, r[you], mine);
                    for i in 0..len {
                        let u = u[i % 2];
                        mine[i] *= u;
                        theirs[i / 2] -= u * r[me][i] * sigma[i];
                    }
                }
                Edge::Cards(c) => {
                    a = calls;
                    let child = &g.nodes[c as usize];
                    let v_mine = &below[child.reach[me] as usize..];
                    let v_theirs = &below[child.reach[you] as usize..];
                    match n.stage {
                        0 => {
                            let mine = &mut w.mine[..2 * PAIRS];
                            for (m, &i) in mine.iter_mut().zip(&t.unplay) {
                                *m = if (i as usize) < S * S { v_mine[i as usize] } else { 0.0 };
                            }
                            for c in 0..S {
                                add_product(
                                    theirs,
                                    &v_theirs[c * PAIRS..][..PAIRS],
                                    &t.seen[c * PAIRS..][..PAIRS],
                                );
                            }
                        }
                        1 => {
                            let child_reach =
                                [me, you].map(|p| &w.reach[child.reach[p] as usize..][..g.sizes(2)[p]]);
                            second_trick_up(
                                g,
                                r,
                                sigma,
                                child_reach,
                                [v_mine, v_theirs],
                                [win(L), win(F)],
                                &mut w.mine,
                                &mut w.mass,
                                theirs,
                            );
                        }
                        _ => {
                            w.mine[..len].copy_from_slice(&v_mine[..len]);
                            for (out, v) in theirs.chunks_exact_mut(S).zip(v_theirs.chunks_exact(2 * S)) {
                                // Mirrors the way down, card led by card led.
                                let (below_it, above_it) = if leader3 == L { (1, 0) } else { (0, 1) };
                                let mut higher: f32 = (0..S).map(|d| v[2 * d + below_it]).sum();
                                let mut lower = 0.0;
                                for y in 0..S {
                                    // Leads above `y` see a lower reply, and the other way round.
                                    higher -= v[2 * y + below_it];
                                    out[y] += higher + lower + v[2 * y + 1] * (1.0 - taken(y as u8));
                                    lower += v[2 * y + above_it];
                                }
                            }
                        }
                    }
                }
            }
        }
        let mine = &w.mine[..k * len];
        let cards = n.turn && n.stage < 2;
        if w.note == Some(id) {
            g.opponent_mass(n.stage, me, r[you], &mut w.mass[..len]);
            w.noted.clear();
            w.noted.extend_from_slice(mine);
            w.noted.extend_from_slice(&w.mass[..len]);
        }
        if mode == Mode::Best(me) {
            value.copy_from_slice(&mine[..len]);
            for a in 1..k {
                for (i, v) in value.iter_mut().enumerate() {
                    if !(cards && a == 1 && t.distinct[i % PAIRS] == 0.0) {
                        *v = v.max(mine[a * len + i]);
                    }
                }
            }
        } else {
            value.fill(0.0);
            for a in 0..k {
                add_product(value, &mine[a * len..], &sigma[a * len..][..len]);
            }
        }
        if let Mode::Predict { average: weight, .. } = mode {
            let (guess, total) = regret.split_at_mut(g.floats);
            for a in 0..k {
                let guess = &mut guess[at + a * len..][..len];
                let total = &mut total[at + a * len..][..len];
                let v = &mine[a * len..][..len];
                for i in 0..len {
                    let gain = v[i] - value[i];
                    total[i] = (total[i] + gain).max(0.0);
                    guess[i] = (total[i] + gain).max(0.0);
                }
                if cards && a == 1 {
                    for x in [guess, total] {
                        for x in x.chunks_exact_mut(PAIRS) {
                            x.iter_mut().zip(&t.distinct).for_each(|(x, d)| *x *= d);
                        }
                    }
                }
                if !average.is_empty() {
                    let avg = &mut average[at + a * len..][..len];
                    let s = &sigma[a * len..][..len];
                    for i in 0..len {
                        avg[i] += weight * r[me][i] * s[i];
                    }
                }
            }
        }
        if let Mode::Learn { positive, negative, average: weight } = mode {
            for a in 0..k {
                let reg = &mut regret[at + a * len..][..len];
                let v = &mine[a * len..][..len];
                for i in 0..len {
                    let old = reg[i].max(0.0) * positive + reg[i].min(0.0) * negative;
                    reg[i] = old + v[i] - value[i];
                }
                if cards && a == 1 {
                    for reg in reg.chunks_exact_mut(PAIRS) {
                        reg.iter_mut().zip(&t.distinct).for_each(|(x, d)| *x *= d);
                    }
                }
                if !average.is_empty() {
                    let avg = &mut average[at + a * len..][..len];
                    let s = &sigma[a * len..][..len];
                    for i in 0..len {
                        avg[i] += weight * r[me][i] * s[i];
                    }
                }
            }
        }
    }
    [L, F].map(|p| w.value[g.nodes[root].reach[p] as usize..][..PAIRS].try_into().unwrap())
}

/// Values of `F` replying in trick two, for every lead at once.
#[allow(clippy::too_many_arguments)]
fn second_trick_up(
    g: &Graph,
    r: [&[f32]; 2],
    sigma: &[f32],
    child_reach: [&[f32]; 2],
    [v_mine, v_theirs]: [&[f32]; 2],
    win: [f32; 2],
    mine: &mut [f32],
    mass: &mut [f32],
    theirs: &mut [f32],
) {
    let t = &g.t;
    let len = S * PAIRS;
    let mass = &mut mass[..len];
    g.opponent_mass(1, F, r[L], mass);
    let mut combo = g.combos.iter().peekable();
    let totals = |x: &[f32]| x.chunks_exact(S).map(|x| x.iter().sum()).collect::<Vec<f32>>();
    let total = g.shape.merge.then(|| child_reach.map(totals));
    for c in 0..S {
        let there = &r[L][c * S..][..S];
        let there_total: f32 = there.iter().sum();
        let out = &mut theirs[c * S..][..S];
        let mut sent = [0.0f32; PAD + 1];
        for slot in 0..2 {
            let s = &sigma[slot * len + c * PAIRS..][..PAIRS];
            add_product(&mut sent[slot * PAIRS..][..PAIRS], &r[F][c * PAIRS..][..PAIRS], s);
        }
        let mut v = [0.0f32; S * S + 1];
        // Payoffs times reach for hands that end here, by the card kept.
        let mut kept = [0.0f32; S];
        let mut all = 0.0;
        for f in 0..S {
            let row: [f32; S] = std::array::from_fn(|y| sent[t.play[f * S + y] as usize]);
            let row_total: f32 = row.iter().sum();
            let winner = g.ends[c][f];
            if winner != 255 {
                let u = win[winner as usize];
                all += u * row_total;
                for y in 0..S {
                    kept[y] += u * row[y];
                }
                // The lead's owner cannot hold what was just played either.
                out[f] += u * taken(f as u8) * (row_total - row[f] * taken(f as u8));
                for y in 0..S {
                    let i = t.play[f * S + y] as usize;
                    if i != PAD {
                        v[f * S + y] = u * mass[c * PAIRS + i % PAIRS];
                    }
                }
                continue;
            }
            let group = combo.next().unwrap().2 as usize;
            let (mut scale_mine, mut scale_theirs) = (1.0, 1.0);
            if let Some([mine, theirs]) = &total {
                scale_mine = ratio(there_total - there[f] * taken(f as u8), theirs[group]);
                scale_theirs = ratio(row_total, mine[group]);
            }
            // The reply was only possible if the lead's owner does not hold that card.
            for y in 0..S {
                v[f * S + y] = v_mine[group * S + y] * scale_mine;
            }
            let back = &v_theirs[group * S..][..S];
            add_scaled(out, back, scale_theirs);
            out[f] -= back[f] * scale_theirs * taken(f as u8);
        }
        for x in 0..S {
            out[x] -= all - kept[x] * taken(x as u8);
        }
        for slot in 0..2 {
            for p in 0..PAIRS {
                mine[slot * len + c * PAIRS + p] = v[t.unplay[slot * PAIRS + p] as usize];
            }
        }
    }
}

/// Solves one endgame and keeps its average strategy.
pub struct Endgame {
    pub graph: Rc<Graph>,
    pay: Payoff,
    reach: [Vec<f32>; 2],
    regret: Vec<f32>,
    pub average: Vec<f32>,
    work: Work,
    pub iterations: u32,
    pub slip: f32,
}

/// Discounts for iteration `t`, following DCFR with exponents 1.5, 0 and 2.
pub fn schedule(t: u32) -> Mode {
    let x = (t as f32).powf(1.5);
    Mode::Learn { positive: x / (x + 1.0), negative: 0.5, average: (t as f32 / 100.0).powi(2) }
}

impl Endgame {
    pub fn new(graph: Rc<Graph>, pay: Payoff, reach: [Vec<f32>; 2]) -> Self {
        let zeros = vec![0.0; graph.floats];
        let regret = vec![0.0; 2 * graph.floats];
        Endgame { graph, pay, reach, regret, average: zeros, work: Work::default(), iterations: 0, slip: 0.0 }
    }

    pub fn run(&mut self, iterations: u32) {
        for _ in 0..iterations {
            let average = (self.iterations as f32 / 100.0).powi(3);
            let mode = Mode::Predict { average, slip: self.slip };
            self.pass(mode);
            self.iterations += 1;
        }
    }

    pub fn pass(&mut self, mode: Mode) -> [[f32; PAIRS]; 2] {
        let reach = [&self.reach[0][..], &self.reach[1][..]];
        step(&self.graph, &self.pay, reach, &mut self.regret, &mut self.average, mode, &mut self.work)
    }

    /// What each action is worth to a hand, in payoff units, if both follow the average
    /// strategy.
    pub fn action_values(&mut self, spot: &Spot, index: usize) -> Vec<f32> {
        let graph = self.graph.clone();
        let id = graph.spots[&(spot.stage, spot.history)] as usize;
        let n = &graph.nodes[id];
        let size = graph.sizes(n.stage)[n.actor as usize];
        let at = graph.batch(n.stage, spot) * size / graph.batches(n.stage) + index;
        self.work.note = Some(id);
        self.pass(Mode::Average);
        self.work.note = None;
        let noted = &self.work.noted;
        let k = n.actions as usize;
        let reach = noted[k * size + at].max(1e-20);
        (0..k).map(|a| noted[a * size + at] / reach).collect()
    }

    /// `(value for L, average gain of a perfect opponent)`, per hand that gets here.
    pub fn quality(&mut self) -> (f32, f32) {
        let total: f32 = self.graph.mass(&self.reach[F]).iter().zip(&self.reach[L]).map(|(a, b)| a * b).sum();
        let mut score = |mode, p: usize| {
            let v = self.pass(mode)[p];
            v.iter().zip(&self.reach[p]).map(|(v, r)| v * r).sum::<f32>() / total
        };
        let value = score(Mode::Average, L);
        let gain = score(Mode::Best(L), L) + score(Mode::Best(F), F);
        (value, gain / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points() -> Payoff {
        [[0.0, 1.0, 2.0, 3.0, 4.0], [0.0, -1.0, -2.0, -3.0, -4.0]]
    }

    fn even() -> Vec<f32> {
        vec![1.0 / PAIRS as f32; PAIRS]
    }

    #[test]
    fn endgames_converge() {
        let c = Classes::new();
        for parda in [false, true] {
            for (stake, right) in [(1, NONE), (2, L as u8), (3, F as u8), (4, NONE)] {
                let g =
                    Rc::new(Graph::new(&c, Shape { parda, stake, right, max_raise: [3, 3], merge: false }));
                let mut e = Endgame::new(g, points(), [even(), even()]);
                e.run(300);
                let (value, gain) = e.quality();
                assert!(gain > -1e-4 && gain < 0.01, "{parda} {stake} {right}: {value} {gain}");
            }
        }
    }

    /// The two players' values must cancel out: the game is zero-sum.
    #[test]
    fn values_are_zero_sum() {
        let c = Classes::new();
        let shape = Shape { parda: false, stake: 1, right: NONE, max_raise: [3, 3], merge: false };
        let mut e = Endgame::new(Rc::new(Graph::new(&c, shape)), points(), [even(), even()]);
        e.run(20);
        let v = e.pass(Mode::Average);
        let sum = |p: usize| v[p].iter().zip(&e.reach[p]).map(|(v, r)| v * r).sum::<f32>();
        assert!((sum(L) + sum(F)).abs() < 1e-4, "{} {}", sum(L), sum(F));
    }

    /// A player holding the two best cards after winning the first trick cannot lose.
    #[test]
    fn unbeatable_hand_wins() {
        let c = Classes::new();
        let g = Rc::new(Graph::new(
            &c,
            Shape { parda: false, stake: 1, right: NONE, max_raise: [3, 3], merge: false },
        ));
        let mut nuts = vec![0.0; PAIRS];
        nuts[c.pair(12, 13).unwrap()] = 1.0;
        let mut e = Endgame::new(g, points(), [nuts, even()]);
        e.run(200);
        assert!((e.quality().0 - 1.0).abs() < 0.01, "{}", e.quality().0);
    }
}

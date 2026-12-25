//! Tricks two and three, solved for every pair of remaining cards at once.
//!
//! `L` leads the second trick: whoever won the first, or the mano after a parda. In
//! every case that reaches the third trick, `L` wins it with a card at least as good.
//!
//! The betting tree is the same whatever cards are played, so each of its nodes holds
//! all of them side by side: every lead in trick two, every lead and reply (a "board") in
//! trick three. Nothing is sampled, so repeated [`step`]s converge smoothly.
//!
//! Almost all of the solver's time is spent here. Everything is laid out so that the work
//! is done by the vector arithmetic in [`crate::rows`].
use crate::classes::{Classes, NONE, STRENGTHS};
use crate::gate::Gate;
use crate::rows::*;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

pub mod real;

pub const L: usize = 0;
pub const F: usize = 1;
pub const PAIRS: usize = 101;
const S: usize = STRENGTHS;
/// Rows of pairs and of strengths, padded to what vector instructions like.
const P: usize = 104;
const R: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Shape {
    /// First trick was a parda, rather than won by `L`.
    pub parda: bool,
    pub stake: u8,
    /// Who may raise: `L`, `F` or `NONE` for either.
    pub right: u8,
    /// Highest stake at which each player still gains from raising.
    pub max_raise: [u8; 2],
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
    /// Where its strategy is, if there is a choice to make.
    offset: u32,
    /// Where each player's reach and values are in the scratch space. Whatever does not
    /// change along an edge is shared with the parent.
    reach: [u32; 2],
    value: [u32; 2],
    /// End of the part of the values that belongs to this node alone.
    end: u32,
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

/// Marks a position that does not exist.
const PAD: usize = 2 * P;

struct Tables {
    /// Chance of both pairs being dealt, `pair * pair`.
    both: Vec<f32>,
    /// Chance of each pair having seen each strength, `pair * R + strength`.
    seen: Vec<f32>,
    /// `[strength * R + other]` to `slot * P + pair`, or `PAD`.
    play: Vec<u16>,
    /// The two cards of each pair: strength, and chance lost when it is held.
    cards: [[u8; PAIRS]; 2],
    lost: [[f32; PAIRS]; 2],
    /// Chance of each action for a player who picks at random, for every pair and lead:
    /// playing the first card, the second one, or a call. By whether there is a call.
    even: [[[Vec<f32>; 2]; 2]; 2],
    /// 1 where a pair's second slot is a different card, for every pair and lead.
    distinct: [Vec<f32>; 2],
}

pub struct Graph {
    pub shape: Shape,
    nodes: Vec<Node>,
    spots: HashMap<(u8, u32), u32>,
    pub floats: usize,
    scratch: [usize; 2],
    t: Tables,
    /// Cards that lead to a third trick, by the reply: the first board and the leads.
    boards: [(usize, Range<usize>); S],
    /// That number, padded.
    width: usize,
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
            value: [0; 2],
            end: 0,
            edges,
        });
        let id = self.nodes.len() as u32 - 1;
        self.spots.insert((stage, history), id);
        id
    }
}

/// Who wins the hand if trick two ends it.
fn end(parda: bool, c: u8, f: u8) -> Option<usize> {
    match c.cmp(&f) {
        std::cmp::Ordering::Greater => Some(L),
        std::cmp::Ordering::Equal if !parda => Some(L),
        std::cmp::Ordering::Less if parda => Some(F),
        _ => None,
    }
}

impl Graph {
    pub fn new(classes: &Classes, shape: Shape) -> Self {
        let mut b = Builder { shape, nodes: vec![], spots: HashMap::new() };
        b.build(0, shape.stake, NONE, shape.right, 1);
        let mut count = 0;
        let boards = std::array::from_fn(|f| {
            let leads = if shape.parda { f..f + 1 } else { 0..f };
            count += leads.len();
            (count - leads.len(), leads)
        });
        let width = count.next_multiple_of(16);
        let t = Tables::new(classes);
        let (nodes, spots) = (b.nodes, b.spots);
        let mut g = Graph { shape, nodes, spots, floats: 0, scratch: [0; 2], t, boards, width };
        g.lay_out();
        g
    }

    /// Finds a place for everything, from the root down.
    fn lay_out(&mut self) {
        let root = self.nodes.len() - 1;
        let [mut reach, mut value] = [0; 2];
        let take = |from: &mut usize, len: usize| {
            *from += len;
            (*from - len) as u32
        };
        self.nodes[root].reach = [L, F].map(|_| take(&mut reach, P));
        self.nodes[root].value = [L, F].map(|_| take(&mut value, P));
        self.nodes[root].end = 2 * P as u32;
        for id in (0..=root).rev() {
            let n = &mut self.nodes[id];
            let (me, k, mine) = (n.actor as usize, n.actions as usize, n.reach);
            let edges = n.edges;
            n.offset = self.floats as u32;
            if k > 1 {
                self.floats += k * self.sizes(self.nodes[id].stage)[me];
            }
            for edge in edges {
                let (Edge::Call(child) | Edge::Cards(child)) = edge else { continue };
                let size = self.sizes(self.nodes[child as usize].stage);
                let calls = matches!(edge, Edge::Call(_));
                let to = &mut self.nodes[child as usize];
                for p in 0..2 {
                    // Calls tell nothing about the other player's cards, and nor does the
                    // only thing that a player could do.
                    let same = calls && (p != me || k == 1) || to.stage == 3 && p == me && k == 1;
                    to.reach[p] = if same { mine[p] } else { take(&mut reach, size[p]) };
                    to.value[p] = take(&mut value, size[p]);
                }
                to.end = value as u32;
            }
        }
        self.scratch = [reach, value];
    }

    /// Values each player has at a stage, over all cards on the table.
    fn sizes(&self, stage: u8) -> [usize; 2] {
        let w = self.width;
        match stage {
            0 => [P, P],
            1 => [S * R, PAIRS * R],
            2 => [R * w; 2],
            _ if self.shape.parda => [R * w, 2 * R * w],
            _ => [2 * R * w, R * w],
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

    /// Strategy for one hand at a spot, over cards by slot and then calls.
    pub fn strategy(&self, sums: &[f32], spot: &Spot, index: usize, out: &mut [f32; 8]) -> usize {
        let n = &self.nodes[self.spots[&(spot.stage, spot.history)] as usize];
        let len = self.sizes(n.stage)[n.actor as usize];
        let k = n.actions as usize;
        if k == 1 {
            out[0] = 1.0;
            return 1;
        }
        let leader = if self.shape.parda { L } else { F };
        let at = match n.stage {
            0 => index,
            1 => index * R + spot.second[0] as usize,
            stage => {
                let [c, f] = spot.second.map(|x| x as usize);
                let (first, leads) = &self.boards[f];
                assert!(leads.contains(&c), "trick two did not end the hand");
                let board = first + c - leads.start;
                let row = if stage == 3 && n.actor as usize != leader {
                    // Who wins, then the card led.
                    index % 2 * R + index / 2
                } else {
                    index
                };
                row * self.width + board
            }
        };
        let mut total = 0.0;
        for (a, o) in out[..k].iter_mut().enumerate() {
            *o = sums[n.offset as usize + a * len + at].max(0.0);
            total += *o;
        }
        let repeated = n.turn && n.stage < 2 && self.t.cards[0][index] == self.t.cards[1][index];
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
        let mut play = vec![PAD as u16; S * R];
        for s in 0..S {
            for x in 0..S {
                if let Some(p) = classes.pair(s as u8, x as u8) {
                    play[s * R + x] = ((s > x) as usize * P + p) as u16;
                }
            }
        }
        let each = |f: &dyn Fn(&[u8; 2]) -> f32| std::array::from_fn(|i| f(&pairs[i]));
        // With one place for each pair, or 16.
        let row = |f: &dyn Fn(&[u8; 2]) -> f32| {
            [1, R].map(|n| (0..P * n).map(|i| pairs.get(i / n).map_or(0.0, f)).collect::<Vec<f32>>())
        };
        let two = |p: &[u8; 2]| (p[0] != p[1]) as u8 as f32;
        let mut seen = vec![0.0; PAIRS * R];
        for (i, s) in seen.iter_mut().enumerate().filter(|(i, _)| i % R < S) {
            *s = one((i % R) as u8, &pairs[i / R]);
        }
        let lost = [
            // Two equal cards count once, with both of them gone.
            each(&|p| 1.0 - one(p[0], p)),
            each(&|p| if p[0] == p[1] { 0.0 } else { 1.0 - one(p[1], p) }),
        ];
        Tables {
            both: pairs.iter().flat_map(|a| pairs.iter().map(move |b| one(a[0], b) * one(a[1], b))).collect(),
            seen,
            play,
            cards: [0, 1].map(|s| std::array::from_fn(|i| pairs[i][s])),
            lost,
            even: [0.0, 1.0].map(|call| {
                [row(&|p| 1.0 / (1.0 + two(p) + call)), row(&|p| two(p) / (1.0 + two(p) + call))]
            }),
            distinct: row(&two),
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
    /// Values of actions that are worked out on the spot, `[action][hand]`.
    mine: Vec<f32>,
    /// Reach times strategy, `[action][hand]`.
    sent: Vec<f32>,
    mass: Vec<f32>,
}

/// Boards per row, at most.
const WIDTH: usize = 96;
static EVEN: [[f32; 2 * R * WIDTH]; 2] = [[1.0 / 2.0; 2 * R * WIDTH], [1.0 / 3.0; 2 * R * WIDTH]];

impl Graph {
    /// What picking at random looks like at a node.
    fn even(&self, n: &Node) -> [&[f32]; 3] {
        let k = n.actions as usize;
        let same = &EVEN[k - 2][..];
        if n.turn && n.stage < 2 {
            let [a, b] = [0, 1].map(|a| &self.t.even[k - 2][a][n.stage as usize]);
            // A call is as likely as the first card.
            [a, b, a]
        } else {
            [same; 3]
        }
    }

    /// Total reach of the opponent compatible with each hand of `me`.
    fn opponent_mass(&self, stage: u8, me: usize, other: &[f32], out: &mut [f32]) {
        let t = &self.t;
        let w = self.width;
        match stage {
            0 => times(&t.both, &other[..PAIRS], &mut out[..PAIRS]),
            1 if me == F => {
                let mut total = [0.0; R];
                rows(other).for_each(|r| add(&mut total, r));
                let other = other.as_chunks::<R>().0;
                for (j, out) in out.as_chunks_mut::<R>().0.iter_mut().enumerate().take(PAIRS) {
                    let [a, b] = [0, 1].map(|s| &other[t.cards[s][j] as usize]);
                    let [lost_a, lost_b] = [0, 1].map(|s| V::splat(t.lost[s][j]));
                    each(out, &total, a, |_, total, a| total - a * lost_a);
                    each(out, b, b, |o, b, _| o - b * lost_b);
                }
            }
            1 => {
                let mut total = [0.0; R];
                let mut lost = [[0.0; R]; S];
                for (j, r) in rows(other).enumerate().take(PAIRS) {
                    add(&mut total, r);
                    add_scaled(&mut lost[t.cards[0][j] as usize], r, t.lost[0][j]);
                    add_scaled(&mut lost[t.cards[1][j] as usize], r, t.lost[1][j]);
                }
                for (out, lost) in out.as_chunks_mut::<R>().0.iter_mut().zip(&lost) {
                    each(out, &total, lost, |_, total, lost| total - lost);
                }
            }
            2 => {
                let mut total = [0.0; WIDTH];
                let total = &mut total[..w];
                other.chunks_exact(w).for_each(|r| add(total, r));
                for (x, (r, out)) in other.chunks_exact(w).zip(out.chunks_exact_mut(w)).enumerate().take(S) {
                    let taken = V::splat(taken(x as u8));
                    each(out, r, total, |_, r, total| total - r * taken);
                }
            }
            _ if out.len() < other.len() => {
                let (a, b) = other.split_at(out.len());
                each(out, a, b, |_, a, b| a + b);
            }
            _ => out.chunks_exact_mut(other.len()).for_each(|o| o.copy_from_slice(other)),
        }
    }

    /// A lead in trick three splits replies into those that `L` loses to and wins against.
    /// Follows both players' reach from before the lead to after it.
    fn lead_down(&self, reach: &[f32], out: &mut [f32]) {
        let w = self.width;
        let mut total = [0.0; WIDTH];
        let mut lower = [0.0; WIDTH];
        let (total, lower) = (&mut total[..w], &mut lower[..w]);
        reach.chunks_exact(w).for_each(|r| add(total, r));
        let (l_loses, l_wins) = out.split_at_mut(R * w);
        let rows = l_loses.chunks_exact_mut(w).zip(l_wins.chunks_exact_mut(w));
        for (d, (r, (lose, win))) in reach.chunks_exact(w).zip(rows).enumerate().take(S) {
            let still = 1.0 - taken(d as u8);
            // Replies below, equal to and above the card led. `L` wins ties.
            let (below, above) = if self.shape.parda { (win, lose) } else { (lose, win) };
            let tie = if self.shape.parda { [still, 0.0] } else { [0.0, still] }.map(V::splat);
            let (below, above, lower) = (lanes_mut(below), lanes_mut(above), lanes_mut(lower));
            for i in 0..w / 8 {
                let [r, total, low] = [&lanes(r)[i], &lanes(total)[i], &lower[i]].map(|x| V::from_array(*x));
                below[i] = (low + r * tie[0]).to_array();
                above[i] = (total - low - r + r * tie[1]).to_array();
                lower[i] = (low + r).to_array();
            }
        }
    }

    /// The way back: adds the values of the player who follows.
    fn lead_up(&self, value: &[f32], out: &mut [f32]) {
        let w = self.width;
        let (l_loses, l_wins) = value.split_at(R * w);
        // Leads above `y` see a lower reply, and the other way round.
        let (below, above) = if self.shape.parda { (l_wins, l_loses) } else { (l_loses, l_wins) };
        let mut higher = [0.0; WIDTH];
        let mut lower = [0.0; WIDTH];
        let (higher, lower) = (&mut higher[..w], &mut lower[..w]);
        below.chunks_exact(w).take(S).for_each(|v| add(higher, v));
        let rows = below.chunks_exact(w).zip(above.chunks_exact(w)).zip(l_wins.chunks_exact(w));
        for (y, (out, ((below, above), win))) in out.chunks_exact_mut(w).zip(rows).enumerate().take(S) {
            let still = 1.0 - taken(y as u8);
            let still = V::splat(still);
            let (out, lower, higher) = (lanes_mut(out), lanes_mut(lower), lanes_mut(higher));
            for i in 0..w / 8 {
                let [below, above, win] = [below, above, win].map(|x| V::from_array(lanes(x)[i]));
                let high = V::from_array(higher[i]) - below;
                let low = V::from_array(lower[i]);
                out[i] = (V::from_array(out[i]) + high + low + win * still).to_array();
                higher[i] = high.to_array();
                lower[i] = (low + above).to_array();
            }
        }
    }
}

/// Rows of 16, with one place for each lead in trick two.
fn rows(x: &[f32]) -> impl Iterator<Item = &[f32; R]> {
    x.as_chunks::<R>().0.iter()
}

/// One full pass. `reach` holds both players' weights over pairs; `regret` and
/// `average` have twice and once `graph.floats` entries (`average` may be empty while
/// learning). Returns each player's value per pair, weighted by the opponent's reach.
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
    let width = g.width;
    w.reach.resize(g.scratch[0].max(w.reach.len()), 0.0);
    w.value.resize(g.scratch[1].max(w.value.len()), 0.0);
    w.sigma.resize(g.floats.max(w.sigma.len()), 0.0);
    let most = 3 * 2 * R * WIDTH;
    for x in [&mut w.mine, &mut w.sent, &mut w.mass] {
        x.resize(most, 0.0);
    }
    let root = g.nodes.len() - 1;
    for p in [L, F] {
        let to = &mut w.reach[g.nodes[root].reach[p] as usize..][..P];
        to.fill(0.0);
        to[..PAIRS].copy_from_slice(&reach[p][..PAIRS]);
    }
    let slip = if let Mode::Predict { slip, .. } = mode { slip } else { 0.0 };

    // Down: parents come after their children.
    for n in g.nodes.iter().rev() {
        let size = g.sizes(n.stage);
        let (me, k, at) = (n.actor as usize, n.actions as usize, n.offset as usize);
        let you = 1 - me;
        let len = size[me];
        if k > 1 {
            let source = if let Mode::Predict { .. } = mode { &*regret } else { &*average };
            let (from, to) = (&source[at..], &mut w.sigma[at..at + k * len]);
            let [a, b, c] = g.even(n);
            if k == 2 {
                normalize(from, to, slip, [a, b]);
            } else {
                normalize(from, to, slip, [a, b, c]);
            }
        }
        let sigma = |a: usize| &w.sigma[at + a * len..][..len];
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::None => continue,
                Edge::Fold | Edge::Show => {}
                Edge::Call(child) => {
                    let to = g.nodes[child as usize].reach[me] as usize;
                    if to != n.reach[me] as usize {
                        let (own, below) = w.reach.split_at_mut(to);
                        product(&mut below[..len], &own[n.reach[me] as usize..], sigma(a));
                    }
                }
                Edge::Cards(child) => {
                    let to = g.nodes[child as usize].reach;
                    // A forced lead leaves the leader's reach where it was.
                    let start = if to[me] == n.reach[me] { to[you] } else { to[me].min(to[you]) } as usize;
                    let (own, below) = w.reach.split_at_mut(start);
                    let mine = &own[n.reach[me] as usize..][..len];
                    let theirs = &own[n.reach[you] as usize..][..size[you]];
                    match n.stage {
                        0 => {
                            let mut sent = [0.0; PAD + 1];
                            product(&mut sent[..P], mine, sigma(0));
                            product(&mut sent[P..2 * P], mine, sigma(1));
                            // By the card left, then the lead.
                            let to_me = &mut below[to[me] as usize - start..][..S * R];
                            to_me.fill(0.0);
                            for x in 0..S {
                                for c in 0..S {
                                    to_me[x * R + c] = sent[t.play[c * R + x] as usize];
                                }
                            }
                            let to_you = &mut below[to[you] as usize - start..][..PAIRS * R];
                            for ((to, seen), r) in to_you.as_chunks_mut::<R>().0.iter_mut().zip(rows(&t.seen)).zip(theirs) {
                                scale(to, seen, *r);
                            }
                            a += 1;
                        }
                        1 => {
                            let sent = &mut w.sent[..2 * len];
                            product(&mut sent[..len], mine, sigma(0));
                            product(&mut sent[len..], mine, sigma(1));
                            // Not every pair of strengths exists, and rows have padding.
                            let to_me = &mut below[to[me] as usize - start..][..R * width];
                            to_me.fill(0.0);
                            for slot in 0..2 {
                                for (j, sent) in rows(&sent[slot * len..][..len]).enumerate() {
                                    let [f, y] = [slot, 1 - slot].map(|s| t.cards[s][j] as usize);
                                    if slot == 0 || f != y {
                                        let (first, leads) = &g.boards[f];
                                        to_me[y * width + first..][..leads.len()].copy_from_slice(&sent[leads.clone()]);
                                    }
                                }
                            }
                            let to_you = &mut below[to[you] as usize - start..][..R * width];
                            to_you.fill(0.0);
                            for ((x, to), own) in to_you.chunks_exact_mut(width).enumerate().zip(rows(theirs)) {
                                for (first, leads) in &g.boards {
                                    to[*first..][..leads.len()].copy_from_slice(&own[leads.clone()]);
                                }
                                // The reply was only possible if this is not that card.
                                let (first, leads) = &g.boards[x];
                                to[*first..][..leads.len()].iter_mut().for_each(|to| *to *= 1.0 - taken(x as u8));
                            }
                            a += 1;
                        }
                        _ => {
                            if to[me] != n.reach[me] {
                                product(&mut below[to[me] as usize - start..][..len], mine, sigma(0));
                            }
                            g.lead_down(theirs, &mut below[to[you] as usize - start..][..2 * R * width]);
                        }
                    }
                }
            }
            a += 1;
        }
    }

    // Up.
    for n in g.nodes.iter() {
        let size = g.sizes(n.stage);
        let (me, k, at) = (n.actor as usize, n.actions as usize, n.offset as usize);
        let you = 1 - me;
        let len = size[me];
        let r = [L, F].map(|p| &w.reach[n.reach[p] as usize..][..size[p]]);
        let sigma = &w.sigma[at..];
        let (here, below) = w.value.split_at_mut(n.end as usize);
        let [value, theirs] = here
            .get_disjoint_mut([
                n.value[me] as usize..n.value[me] as usize + len,
                n.value[you] as usize..n.value[you] as usize + size[you],
            ])
            .unwrap();
        theirs.fill(0.0);
        let sign = if me == L { 1.0 } else { -1.0 };
        let win = |winner: usize| sign * pay[winner][n.stake as usize];
        // Where each action's values are: below, or worked out here.
        let mut from = [None; 3];
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::None => continue,
                Edge::Call(child) => {
                    let v = g.nodes[child as usize].value.map(|v| v as usize - n.end as usize);
                    from[a] = Some(v[me]);
                    add(theirs, &below[v[you]..]);
                }
                Edge::Fold => {
                    // The one who raised takes the stake.
                    let u = win(you);
                    let mass = &mut w.mass[..len];
                    g.opponent_mass(n.stage, me, r[you], mass);
                    scale(&mut w.mine[a * len..][..len], mass, u);
                    let sent = &mut w.sent[..len];
                    product(sent, r[me], &sigma[a * len..]);
                    let back = &mut w.mass[..size[you]];
                    g.opponent_mass(n.stage, you, sent, back);
                    add_scaled(theirs, back, -u);
                }
                Edge::Show => {
                    let half = len / 2;
                    for (l_wins, u) in [win(F), win(L)].into_iter().enumerate() {
                        let at = l_wins * half;
                        scale(&mut w.mine[at..][..half], r[you], u);
                        if k > 1 {
                            let u = V::splat(u);
                            each(theirs, &r[me][at..], &sigma[at..], |o, r, s| o - u * r * s);
                        } else {
                            add_scaled(theirs, &r[me][at..], -u);
                        }
                    }
                }
                Edge::Cards(child) => {
                    let v = g.nodes[child as usize].value.map(|v| v as usize - n.end as usize);
                    match n.stage {
                        0 => {
                            let v_mine = &below[v[me]..][..S * R];
                            let mine = &mut w.mine[..2 * P];
                            mine.fill(0.0);
                            for c in 0..S {
                                for x in 0..S {
                                    if let Some(m) = mine.get_mut(t.play[c * R + x] as usize) {
                                        *m = v_mine[x * R + c];
                                    }
                                }
                            }
                            let v_theirs = rows(&below[v[you]..][..PAIRS * R]);
                            for ((o, v), s) in theirs.iter_mut().zip(v_theirs).zip(rows(&t.seen)) {
                                let mut all = [0.0; R];
                                product(&mut all, v, s);
                                *o += sum(&all);
                            }
                            a += 1;
                        }
                        1 => {
                            let v_mine = &below[v[me]..][..R * width];
                            let mass = &mut w.mass[..len];
                            g.opponent_mass(1, F, r[L], mass);
                            let ends = g.ends([win(L), win(F)]);
                            for slot in 0..2 {
                                let mine = w.mine[slot * len..][..len].as_chunks_mut::<R>().0;
                                for (j, (mine, mass)) in mine.iter_mut().zip(rows(mass)).enumerate() {
                                    let [f, y] = [slot, 1 - slot].map(|s| t.cards[s][j] as usize);
                                    product(mine, mass, &ends[f]);
                                    let (first, leads) = &g.boards[f];
                                    mine[leads.clone()].copy_from_slice(&v_mine[y * width + first..][..leads.len()]);
                                }
                            }
                            let sent = &mut w.sent[..2 * len];
                            product(&mut sent[..len], r[me], sigma);
                            product(&mut sent[len..], r[me], &sigma[len..]);
                            g.reply_up(sent, &below[v[you]..][..R * width], &ends, theirs);
                            a += 1;
                        }
                        _ => {
                            from[a] = Some(v[me]);
                            g.lead_up(&below[v[you]..][..2 * R * width], theirs);
                        }
                    }
                }
            }
            a += 1;
        }
        let mine: [&[f32]; 3] = std::array::from_fn(|a| {
            if a < k {
                from[a].map_or(&w.mine[a * len..][..len], |at| &below[at..][..len])
            } else {
                &[]
            }
        });
        if k == 1 {
            value.copy_from_slice(mine[0]);
            continue;
        }
        let cards = n.turn && n.stage < 2;
        let distinct = &t.distinct[n.stage.min(1) as usize];
        if mode == Mode::Best(me) {
            value.copy_from_slice(mine[0]);
            for (a, v) in mine[..k].iter().enumerate().skip(1) {
                if cards && a == 1 {
                    each(value, v, distinct, |o, v, d| d.simd_gt(V::ZERO).select(o.max(v), o));
                } else {
                    each(value, v, v, |o, v, _| o.max(v));
                }
            }
            continue;
        }
        let Mode::Predict { average: weight, .. } = mode else {
            value.fill(0.0);
            (0..k).for_each(|a| add_product(value, mine[a], &sigma[a * len..]));
            continue;
        };
        let (guess, total) = regret.split_at_mut(g.floats);
        let to = Learned {
            guess: &mut guess[at..],
            total: &mut total[at..],
            average: if average.is_empty() { &mut [] } else { &mut average[at..] },
        };
        let real = if cards { Some(&distinct[..]) } else { None };
        if k == 2 {
            learn(to, value, [mine[0], mine[1]], sigma, [None, real], r[me], weight);
        } else {
            learn(to, value, mine, sigma, [None, real, None], r[me], weight);
        }
    }
    [L, F].map(|p| w.value[g.nodes[root].value[p] as usize..][..PAIRS].try_into().unwrap())
}

impl Graph {
    /// What each reply in trick two is worth, by lead, if it ends the hand.
    fn ends(&self, win: [f32; 2]) -> [[f32; R]; S] {
        let end = |c: usize, f| if c < S { end(self.shape.parda, c as u8, f as u8) } else { None };
        std::array::from_fn(|f| std::array::from_fn(|c| end(c, f).map_or(0.0, |w| win[w])))
    }

    /// Adds what the replies in trick two are worth to `L`, by card left and lead. `sent`
    /// is how likely each reply is, `back` what `L` gets in the third trick.
    fn reply_up(&self, sent: &[f32], back: &[f32], ends: &[[f32; R]; S], out: &mut [f32]) {
        let t = &self.t;
        // How likely each reply is, also with the same card left, and payoffs by the card
        // left.
        let [mut row, mut same, mut kept] = [[[0.0f32; R]; S]; 3];
        for (slot, sent) in sent.chunks_exact(PAIRS * R).enumerate() {
            for (j, sent) in rows(sent).enumerate().take(PAIRS) {
                let [f, y] = [slot, 1 - slot].map(|s| t.cards[s][j] as usize);
                add(&mut row[f], sent);
                add_product(&mut kept[y], sent, &ends[f]);
                if f == y {
                    add(&mut same[f], sent);
                }
            }
        }
        let mut all = [0.0f32; R];
        row.iter().zip(ends).for_each(|(r, u)| add_product(&mut all, r, u));
        for (x, out) in out.as_chunks_mut::<R>().0.iter_mut().enumerate().take(S) {
            let taken = taken(x as u8);
            let (row, same, kept, u) = (&row[x], &same[x], &kept[x], &ends[x]);
            let by = V::splat(taken);
            for i in 0..R / 8 {
                let [row, same, kept, u, all] = [row, same, kept, u, &all].map(|x| V::from_array(lanes(x)[i]));
                let old = V::from_array(lanes(out)[i]);
                lanes_mut(out)[i] = (old + u * by * (row - same * by) - (all - kept * by)).to_array();
            }
            let back = &back[x * self.width..][..self.width];
            for (f, (first, leads)) in self.boards.iter().enumerate() {
                let still = if f == x { 1.0 - taken } else { 1.0 };
                let back = &back[*first..][..leads.len()];
                out[leads.clone()].iter_mut().zip(back).for_each(|(o, v)| *o += v * still);
            }
        }
    }
}

/// Solves one endgame and keeps its average strategy.
pub struct Endgame {
    pub graph: Arc<Graph>,
    pay: Payoff,
    reach: [Vec<f32>; 2],
    regret: Vec<f32>,
    pub average: Vec<f32>,
    work: Work,
    pub iterations: u32,
    pub slip: f32,
    /// The player it protects against, and how.
    gate: Option<(usize, Gate)>,
}

impl Endgame {
    pub fn new(graph: Arc<Graph>, pay: Payoff, reach: [Vec<f32>; 2]) -> Self {
        let zeros = vec![0.0; graph.floats];
        let regret = vec![0.0; 2 * graph.floats];
        Endgame { graph, pay, reach, regret, average: zeros, work: Work::default(), iterations: 0, slip: 0.0, gate: None }
    }

    pub fn run(&mut self, iterations: u32) {
        for _ in 0..iterations {
            let average = (self.iterations as f32 / 100.0).powi(3);
            let mode = Mode::Predict { average, slip: self.slip };
            if let Some((you, gate)) = &self.gate {
                self.reach[*you].iter_mut().zip(gate.reach()).for_each(|(to, r)| *to = r);
            }
            let v = self.pass(mode);
            if let Some((you, gate)) = &mut self.gate {
                gate.learn(v[*you].iter().copied());
            }
            self.iterations += 1;
        }
    }

    /// Looks for a strategy against which no hand of this player does better than `old`, in
    /// the units of `pass`.
    pub fn protect(&mut self, against: usize, old: Vec<f32>) {
        self.gate = Some((against, Gate::new(&self.reach[against], old)));
    }

    pub fn pass(&mut self, mode: Mode) -> [[f32; PAIRS]; 2] {
        let reach = [&self.reach[0][..], &self.reach[1][..]];
        step(&self.graph, &self.pay, reach, &mut self.regret, &mut self.average, mode, &mut self.work)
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
                let g = Arc::new(Graph::new(&c, Shape { parda, stake, right, max_raise: [3, 3] }));
                let mut e = Endgame::new(g, points(), [even(), even()]);
                e.run(300);
                let (value, gain) = e.quality();
                assert!(gain > -1e-4 && gain < 0.01, "{parda} {stake} {right}: {value} {gain}");
            }
        }
    }

    /// Endgames of all shapes take turns with the same scratch space.
    #[test]
    fn scratch_space_leaves_no_trace() {
        let c = Classes::new();
        let uneven = |p: usize| (0..PAIRS).map(|i| ((i * 7 + p * 13) % 5) as f32 / 200.0).collect::<Vec<_>>();
        let reach = [uneven(0), uneven(1)];
        let graphs = [(false, 1, NONE), (true, 1, NONE), (false, 3, F as u8), (true, 2, L as u8)]
            .map(|(parda, stake, right)| Graph::new(&c, Shape { parda, stake, right, max_raise: [3, 3] }));
        let mode = Mode::Predict { average: 0.0, slip: 0.0 };
        let mut shared = Work::default();
        let mut regrets = graphs.each_ref().map(|g| [0; 2].map(|_| vec![0.0; 2 * g.floats]));
        for _ in 0..20 {
            for (g, [a, b]) in graphs.iter().zip(&mut regrets) {
                let reach = [&reach[0][..], &reach[1][..]];
                let one = step(g, &points(), reach, a, &mut [], mode, &mut shared);
                let two = step(g, &points(), reach, b, &mut [], mode, &mut Work::default());
                assert_eq!(one, two);
            }
        }
    }

    /// The two players' values must cancel out: the game is zero-sum.
    #[test]
    fn values_are_zero_sum() {
        let c = Classes::new();
        let shape = Shape { parda: false, stake: 1, right: NONE, max_raise: [3, 3] };
        let mut e = Endgame::new(Arc::new(Graph::new(&c, shape)), points(), [even(), even()]);
        e.run(20);
        let v = e.pass(Mode::Average);
        let sum = |p: usize| v[p].iter().zip(&e.reach[p]).map(|(v, r)| v * r).sum::<f32>();
        assert!((sum(L) + sum(F)).abs() < 1e-4, "{} {}", sum(L), sum(F));
    }

    /// A player holding the two best cards after winning the first trick cannot lose.
    #[test]
    fn unbeatable_hand_wins() {
        let c = Classes::new();
        let g = Arc::new(Graph::new(&c, Shape { parda: false, stake: 1, right: NONE, max_raise: [3, 3] }));
        let mut nuts = vec![0.0; PAIRS];
        nuts[c.pair(12, 13).unwrap()] = 1.0;
        let mut e = Endgame::new(g, points(), [nuts, even()]);
        e.run(200);
        assert!((e.quality().0 - 1.0).abs() < 0.01, "{}", e.quality().0);
    }
}

//! Tricks two and three with real cards, solved for the one endgame that is asked about.
//!
//! Unlike the rest of this module it keeps suits, so it knows exactly which hands can
//! meet: a declared envido or a card on the table often pins down the actual cards. The
//! betting tree is the same. Everything here comes in rows of 40 cards, sorted by strength.
use super::{Builder, Edge, Node, Payoff, Shape, Spot, F, L};
use crate::cards::Card;
use crate::classes::NONE;
use crate::gate::Gate;
use crate::rows::*;
use std::collections::HashMap;

const W: usize = 40;
const ACTIONS: usize = 3;
type Row = [f32; W];
const ZERO: Row = [0.0; W];
const ONE: Row = [1.0; W];
const NOWHERE: u16 = u16::MAX;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Learn, giving this iteration some weight in the average.
    Learn(f32),
    Average,
    /// One player responds perfectly to the other's average strategy.
    Best(usize),
}

/// Everything that stays the same between iterations.
struct Table {
    nodes: Vec<Node>,
    spots: HashMap<(u8, u32), u32>,
    pay: Payoff,
    parda: bool,
    deck: Vec<Card>,
    strength: [u8; W],
    /// Range of cards with the same strength as each card.
    equal: [(usize, usize); W],
    pairs: [Vec<[u8; 2]>; 2],
    /// For each card, the cards that can come with it and the place of that pair.
    with: [Vec<Vec<(u8, u8, u8)>>; 2],
    /// `[card * W + other]` to the pair, or `NOWHERE`.
    pair_at: [Vec<u16>; 2],
    reach: [Vec<Row>; 2],
    /// `[lead][row of pairs]`: 1 where the lower or the higher card of `F`'s pair loses the
    /// hand at once and the other card does not.
    concedes: Vec<Vec<[Row; 2]>>,
    /// Where a node's rows start within its block.
    offset: Vec<usize>,
    /// Second trick, one block per lead.
    leads: (usize, usize),
    /// Third trick, for each way of betting before it: one block per lead and reply.
    boards: Vec<(usize, usize)>,
    /// Which of those each node belongs to.
    within: Vec<usize>,
    board: Vec<u16>,
    slip: f32,
}

struct Memory {
    /// For each row of hands: expected regrets, which decide the strategy, then regrets so
    /// far, then the sums that make the average strategy; each for all actions.
    rows: Vec<Row>,
    mode: Mode,
    /// Note the values of the row that starts here.
    note: Option<usize>,
    noted: [Row; ACTIONS],
}

pub struct RealEndgame {
    table: Table,
    memory: Memory,
    /// The player it protects against, how, and their real range.
    gate: Option<(usize, Gate, Vec<Row>)>,
    pub iterations: u32,
}

fn total(r: &[Row]) -> f32 {
    r.iter().map(|r| sum(r)).sum()
}

#[inline(always)]
fn times(a: &Row, b: &Row) -> Row {
    let mut out = ZERO;
    product(&mut out, a, b);
    out
}

#[inline(always)]
fn scaled(a: &Row, by: f32) -> Row {
    let mut out = ZERO;
    scale(&mut out, a, by);
    out
}

/// `by * (all - row)`: payoffs against everything but one's own card.
#[inline(always)]
fn against(row: &Row, all: f32, by: f32) -> Row {
    let mut out = ZERO;
    let (all, by) = (V::splat(all), V::splat(by));
    each(&mut out, row, row, |_, r, _| by * (all - r));
    out
}

static EVEN: [Row; 2] = [[1.0 / 2.0; W], [1.0 / 3.0; W]];

impl Memory {
    /// The strategy of a row of hands with `k` actions.
    #[inline(always)]
    fn open(&self, at: usize, k: usize, slip: f32) -> [Row; ACTIONS] {
        let learning = matches!(self.mode, Mode::Learn(_));
        let from = &self.rows[at + if learning { 0 } else { 2 * k }..];
        let slip = if learning { slip } else { 0.0 };
        let mut out = [ZERO; ACTIONS];
        let to = out[..k].as_flattened_mut();
        let even = &EVEN[k - 2][..];
        if k == 2 {
            normalize(from.as_flattened(), to, slip, [even; 2]);
        } else {
            normalize(from.as_flattened(), to, slip, [even; 3]);
        }
        out
    }

    /// Takes in what each action turned out to be worth. Returns the value of each hand.
    fn close(
        &mut self,
        player: usize,
        at: usize,
        k: usize,
        values: &[Row; ACTIONS],
        sigma: &[Row; ACTIONS],
        reach: &Row,
    ) -> Row {
        if self.note == Some(at) {
            self.noted = *values;
        }
        if self.mode == Mode::Best(player) {
            let mut out = values[0];
            values[1..k].iter().for_each(|v| each(&mut out, v, v, |o, v, _| o.max(v)));
            return out;
        }
        let Mode::Learn(weight) = self.mode else {
            let mut out = ZERO;
            (0..k).for_each(|a| add_product(&mut out, &values[a], &sigma[a]));
            return out;
        };
        let rows = self.rows[at..at + 3 * k].as_flattened_mut();
        let (guess, rest) = rows.split_at_mut(k * W);
        let (total, average) = rest.split_at_mut(k * W);
        let to = Learned { guess, total, average };
        let mut out = ZERO;
        let [a, b, c] = values;
        let sigma = sigma.as_flattened();
        if k == 2 {
            learn(to, &mut out, [a, b], sigma, [None; 2], reach, weight);
        } else {
            learn(to, &mut out, [a, b, c], sigma, [None; 3], reach, weight);
        }
        out
    }
}

impl Table {
    fn win(&self, player: usize, winner: usize, stake: u8) -> f32 {
        let u = self.pay[winner][stake as usize];
        if player == L {
            u
        } else {
            -u
        }
    }

    /// Total weight of each card in a player's pairs.
    fn by_card(&self, player: usize, reach: &[Row]) -> Row {
        let mut out = ZERO;
        for (pair, r) in self.pairs[player].iter().zip(reach.iter().flatten()) {
            out[pair[0] as usize] += r;
            out[pair[1] as usize] += r;
        }
        out
    }

    /// Before the lead: weight of the opponent's pairs that can meet each of mine.
    fn mass0(&self, me: usize, theirs: &[Row]) -> Vec<Row> {
        let (all, cards) = (total(theirs), self.by_card(1 - me, theirs));
        let mut out = vec![ZERO; self.reach[me].len()];
        for (i, [a, b]) in self.pairs[me].iter().enumerate() {
            let same = self.pair_at[1 - me][*a as usize * W + *b as usize];
            let same = if same == NOWHERE { 0.0 } else { theirs[same as usize / W][same as usize % W] };
            out[i / W][i % W] = all - cards[*a as usize] - cards[*b as usize] + same;
        }
        out
    }

    /// After the lead: `F` still has two cards and `L` one.
    fn mass1_pairs(&self, theirs: &Row, led: usize) -> Vec<Row> {
        let all = sum(theirs);
        let mut out = vec![ZERO; self.reach[F].len()];
        for (i, &[a, b]) in self.pairs[F].iter().enumerate() {
            let (a, b) = (a as usize, b as usize);
            if a != led && b != led {
                out[i / W][i % W] = all - theirs[a] - theirs[b];
            }
        }
        out
    }

    fn mass1_cards(&self, theirs: &[Row]) -> Row {
        let (all, cards) = (total(theirs), self.by_card(F, theirs));
        against(&cards, all, 1.0)
    }

    fn lead(&self, m: &mut Memory, id: u32, reach: [&[Row]; 2]) -> [Vec<Row>; 2] {
        let n = &self.nodes[id as usize];
        let (me, you, k) = (n.actor as usize, 1 - n.actor as usize, n.actions as usize);
        let rows = reach[me].len();
        let at = self.offset[id as usize];
        let sigma: Vec<_> = (0..rows).map(|r| m.open(at + 3 * r * k, k, self.slip)).collect();
        let sent = |a: usize| -> Vec<Row> { (0..rows).map(|r| times(&reach[me][r], &sigma[r][a])).collect() };
        let mut mine = vec![[ZERO; ACTIONS]; rows];
        let mut theirs = vec![ZERO; reach[you].len()];
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::None | Edge::Show => {}
                Edge::Call(child) => {
                    let sent = sent(a);
                    let v = self.lead(m, child, if me == L { [&sent, reach[F]] } else { [reach[L], &sent] });
                    mine.iter_mut().zip(&v[me]).for_each(|(o, v)| o[a] = *v);
                    theirs.iter_mut().zip(&v[you]).for_each(|(o, v)| add(o, v));
                    a += 1;
                }
                Edge::Fold => {
                    let u = self.win(me, you, n.stake);
                    let mass = self.mass0(me, reach[you]);
                    mine.iter_mut().zip(&mass).for_each(|(o, v)| o[a] = scaled(v, u));
                    let mass = self.mass0(you, &sent(a));
                    theirs.iter_mut().zip(&mass).for_each(|(o, v)| add_scaled(o, v, -u));
                    a += 1;
                }
                Edge::Cards(child) => {
                    let sent = [sent(0), sent(1)];
                    for c in 0..self.deck.len() {
                        // One card to L's other one.
                        let mut kept = ZERO;
                        let with = &self.with[L][c];
                        if with.is_empty() {
                            continue;
                        }
                        for &(x, row, i) in with {
                            kept[x as usize] = sent[(c > x as usize) as usize][row as usize][i as usize];
                        }
                        let mut other = reach[F].to_vec();
                        for &(_, row, i) in &self.with[F][c] {
                            other[row as usize][i as usize] = 0.0;
                        }
                        let (v, back) = self.reply(m, child, c, &kept, &other);
                        for &(x, row, i) in with {
                            mine[row as usize][(c > x as usize) as usize][i as usize] = v[x as usize];
                        }
                        theirs.iter_mut().zip(&back).for_each(|(o, v)| add(o, v));
                    }
                    a = 2;
                }
            }
        }
        let value =
            (0..rows).map(|r| m.close(me, at + 3 * r * k, k, &mine[r], &sigma[r], &reach[me][r])).collect();
        if me == L {
            [value, theirs]
        } else {
            [theirs, value]
        }
    }

    /// `L` has led `c`. Values are over `L`'s last card and `F`'s pairs.
    fn reply(&self, m: &mut Memory, id: u32, c: usize, one: &Row, two: &[Row]) -> (Row, Vec<Row>) {
        let n = &self.nodes[id as usize];
        let k = n.actions as usize;
        let at = self.leads.0 + c * self.leads.1 + self.offset[id as usize];
        if n.actor as usize == L {
            // Answering a raise.
            let sigma = m.open(at, k, self.slip);
            let mut mine = [ZERO; ACTIONS];
            let mut theirs = vec![ZERO; two.len()];
            let mut a = 0;
            for edge in &n.edges {
                let sent = times(one, &sigma[a.min(k - 1)]);
                match *edge {
                    Edge::Call(child) => {
                        let (v, back) = self.reply(m, child, c, &sent, two);
                        mine[a] = v;
                        theirs.iter_mut().zip(&back).for_each(|(o, v)| add(o, v));
                    }
                    Edge::Fold => {
                        let u = self.win(L, F, n.stake);
                        mine[a] = scaled(&self.mass1_cards(two), u);
                        let back = self.mass1_pairs(&sent, c);
                        theirs.iter_mut().zip(&back).for_each(|(o, v)| add_scaled(o, v, -u));
                    }
                    _ => continue,
                }
                a += 1;
            }
            return (m.close(L, at, k, &mine, &sigma, one), theirs);
        }
        let rows = two.len();
        let mut sigma: Vec<_> = (0..rows).map(|r| m.open(at + 3 * r * k, k, self.slip)).collect();
        // Giving up the hand is never better than staying in it, since folding later costs
        // the same. But when a hand is all but lost the two come out about equal, and a
        // real opponent could still make a mistake. So play the other card instead.
        let plays_cards = n.edges.iter().any(|e| matches!(e, Edge::Cards(_)));
        if plays_cards {
            for (s, concedes) in sigma.iter_mut().zip(&self.concedes[c]) {
                let moved = [0, 1].map(|a| times(&s[a], &concedes[a]));
                for a in 0..2 {
                    add_scaled(&mut s[a], &moved[a], -1.0);
                    add(&mut s[1 - a], &moved[a]);
                }
            }
        }
        let sent = |a: usize| -> Vec<Row> { (0..rows).map(|r| times(&two[r], &sigma[r][a])).collect() };
        let mut mine = vec![[ZERO; ACTIONS]; rows];
        let mut theirs = ZERO;
        let mut a = 0;
        for edge in &n.edges {
            match *edge {
                Edge::None | Edge::Show => {}
                Edge::Call(child) => {
                    let (back, v) = self.reply(m, child, c, one, &sent(a));
                    mine.iter_mut().zip(&v).for_each(|(o, v)| o[a] = *v);
                    add(&mut theirs, &back);
                    a += 1;
                }
                Edge::Fold => {
                    let u = self.win(F, L, n.stake);
                    let mass = self.mass1_pairs(one, c);
                    mine.iter_mut().zip(&mass).for_each(|(o, v)| o[a] = scaled(v, u));
                    add_scaled(&mut theirs, &self.mass1_cards(&sent(a)), -u);
                    a += 1;
                }
                Edge::Cards(child) => {
                    let sent = [sent(0), sent(1)];
                    let all = sum(one);
                    for f in (0..self.deck.len()).filter(|&f| f != c) {
                        let mut kept = ZERO;
                        let with = &self.with[F][f];
                        if with.is_empty() {
                            continue;
                        }
                        for &(y, row, i) in with {
                            kept[y as usize] = sent[(f > y as usize) as usize][row as usize][i as usize];
                        }
                        kept[c] = 0.0;
                        let (mut back, v);
                        if let Some(winner) = self.end(c, f) {
                            let u = self.win(F, winner, n.stake);
                            let (all, total) = (all - one[f], sum(&kept));
                            v = against(one, all, u);
                            back = against(&kept, total, -u);
                        } else {
                            let mut one = *one;
                            one[f] = 0.0;
                            let base = self.block(child as usize, c, f);
                            [back, v] = if self.parda {
                                self.third(m, child, base, [&one, &kept])
                            } else {
                                let [v, back] = self.third(m, child, base, [&kept, &one]);
                                [back, v]
                            };
                        }
                        back[f] = 0.0;
                        add(&mut theirs, &back);
                        for &(y, row, i) in with.iter().filter(|w| w.0 as usize != c) {
                            mine[row as usize][(f > y as usize) as usize][i as usize] = v[y as usize];
                        }
                    }
                    a = 2;
                }
            }
        }
        let value = (0..rows)
            .map(|r| {
                let at = at + 3 * r * k;
                let real = mine[r];
                if plays_cards {
                    // Learn as if both cards were the other one.
                    for a in 0..2 {
                        let instead = &self.concedes[c][r][a];
                        each(&mut mine[r][a], &real[1 - a], instead, |v, other, i| v + i * (other - v));
                    }
                }
                let value = m.close(F, at, k, &mine[r], &sigma[r], &two[r]);
                if m.note == Some(at) {
                    m.noted = real;
                }
                value
            })
            .collect();
        (theirs, value)
    }

    fn end(&self, c: usize, f: usize) -> Option<usize> {
        match self.strength[c].cmp(&self.strength[f]) {
            std::cmp::Ordering::Greater => Some(L),
            std::cmp::Ordering::Equal if !self.parda => Some(L),
            std::cmp::Ordering::Less if self.parda => Some(F),
            _ => None,
        }
    }

    /// Where the rows for the third trick start, given the cards of the second.
    fn block(&self, node: usize, c: usize, f: usize) -> usize {
        let (start, size) = self.boards[self.within[node]];
        start + self.board[c * W + f] as usize * size
    }

    /// Leading the third trick. Reach and values are `[leader, follower]`.
    fn third(&self, m: &mut Memory, id: u32, base: usize, reach: [&Row; 2]) -> [Row; 2] {
        let n = &self.nodes[id as usize];
        let leader = if self.parda { L } else { F };
        let me = (n.actor as usize != leader) as usize;
        let player = n.actor as usize;
        let k = n.actions as usize;
        let at = base + self.offset[id as usize];
        let mut mine = [ZERO; ACTIONS];
        let mut theirs = ZERO;
        let mut a = 0;
        let sigma = if k > 1 { m.open(at, k, self.slip) } else { [ONE; ACTIONS] };
        for edge in &n.edges {
            if let Edge::None = edge {
                continue;
            }
            let sent = if k > 1 { times(reach[me], &sigma[a]) } else { *reach[me] };
            let pass = if me == 0 { [&sent, reach[1]] } else { [reach[0], &sent] };
            match *edge {
                Edge::Call(child) => {
                    let v = self.third(m, child, base, pass);
                    mine[a] = v[me];
                    add(&mut theirs, &v[1 - me]);
                }
                Edge::Fold => {
                    let u = self.win(player, 1 - player, n.stake);
                    let (all, back) = (sum(reach[1 - me]), sum(&sent));
                    mine[a] = against(reach[1 - me], all, u);
                    add(&mut theirs, &against(&sent, back, -u));
                }
                Edge::Cards(child) => {
                    // Following: does it beat the lead or not? That is all that matters now.
                    let sums = self.sums(reach[1]);
                    let mut lower = ZERO;
                    let mut higher = ZERO;
                    for x in 0..self.deck.len() {
                        let (lo, hi) = self.equal[x];
                        let equal = sums[hi] - sums[lo] - reach[1][x];
                        lower[x] = sums[lo];
                        higher[x] = sums[W] - sums[hi];
                        // A tie in the last trick goes to `L`.
                        *if leader == L { &mut lower[x] } else { &mut higher[x] } += equal;
                    }
                    let [v, below, above] = self.last(m, child, base, &sent, [&lower, &higher]);
                    mine[a] = v;
                    let (below, above) = (self.sums(&below), self.sums(&above));
                    for y in 0..self.deck.len() {
                        let (lo, hi) = self.equal[y];
                        let from = if leader == L { &below } else { &above };
                        let equal = from[hi] - from[lo] - (from[y + 1] - from[y]);
                        // Leads above `y` see a lower reply, and the other way round.
                        theirs[y] += below[W] - below[hi] + above[lo] + equal;
                    }
                }
                _ => unreachable!(),
            }
            a += 1;
        }
        let value = if k > 1 { m.close(player, at, k, &mine, &sigma, reach[me]) } else { mine[0] };
        if me == 0 {
            [value, theirs]
        } else {
            [theirs, value]
        }
    }

    fn sums(&self, r: &Row) -> [f32; W + 1] {
        let mut out = [0.0; W + 1];
        for i in 0..W {
            out[i + 1] = out[i] + r[i];
        }
        out
    }

    /// The last card is led. Rows are over that card; the follower either loses to it or
    /// beats it. Returns the leader's values, then the follower's for both cases.
    fn last(&self, m: &mut Memory, id: u32, base: usize, lead: &Row, reply: [&Row; 2]) -> [Row; 3] {
        let n = &self.nodes[id as usize];
        let leader = if self.parda { L } else { F };
        let k = n.actions as usize;
        let at = base + self.offset[id as usize];
        let mut a = 0;
        if n.actor as usize == leader {
            let sigma = m.open(at, k, self.slip);
            let mut mine = [ZERO; ACTIONS];
            let mut back = [ZERO; 2];
            for edge in &n.edges {
                match *edge {
                    Edge::Call(child) => {
                        let v = self.last(m, child, base, &times(lead, &sigma[a]), reply);
                        mine[a] = v[0];
                        add(&mut back[0], &v[1]);
                        add(&mut back[1], &v[2]);
                    }
                    Edge::Fold => {
                        let u = self.win(leader, 1 - leader, n.stake);
                        mine[a] = scaled(reply[0], u);
                        add_scaled(&mut mine[a], reply[1], u);
                        for b in &mut back {
                            add_scaled(b, &times(lead, &sigma[a]), -u);
                        }
                    }
                    _ => continue,
                }
                a += 1;
            }
            return [m.close(leader, at, k, &mine, &sigma, lead), back[0], back[1]];
        }
        let you = 1 - leader;
        if k == 1 {
            // Turn over the last card.
            let [lose, win] = [leader, you].map(|w| self.win(you, w, n.stake));
            let mut back = scaled(reply[0], -lose);
            add_scaled(&mut back, reply[1], -win);
            return [back, scaled(lead, lose), scaled(lead, win)];
        }
        let sigma = [0, 1].map(|o| m.open(at + 3 * o * k, k, self.slip));
        let mut mine = [[ZERO; ACTIONS]; 2];
        let mut back = ZERO;
        for edge in &n.edges {
            if let Edge::None = edge {
                continue;
            }
            let sent = [times(reply[0], &sigma[0][a]), times(reply[1], &sigma[1][a])];
            if let Edge::Call(child) = *edge {
                let v = self.last(m, child, base, lead, [&sent[0], &sent[1]]);
                add(&mut back, &v[0]);
                mine[0][a] = v[1];
                mine[1][a] = v[2];
            } else {
                for o in 0..2 {
                    let wins = matches!(edge, Edge::Show) && o == 1;
                    let u = self.win(you, if wins { you } else { leader }, n.stake);
                    mine[o][a] = scaled(lead, u);
                    add_scaled(&mut back, &sent[o], -u);
                }
            }
            a += 1;
        }
        let v = [0, 1].map(|o| m.close(you, at + 3 * o * k, k, &mine[o], &sigma[o], reply[o]));
        [back, v[0], v[1]]
    }
}

/// What is on the table since the second trick began.
#[derive(Clone, Copy, Default, Debug)]
pub struct Seen {
    /// Second trick: the lead, then the reply.
    pub second: [Option<Card>; 2],
    /// Third trick: the lead.
    pub third: Option<Card>,
}

fn order(c: &Card) -> (u8, Card) {
    (c.strength(), *c)
}

/// Whether two cards are the other way round than in the deck.
fn swapped(cards: &[Card]) -> bool {
    matches!(cards, [a, b] if order(a) > order(b))
}

/// Share of the opponent's hands that play on no matter what, when solving safely.
const STAY: f32 = 0.5;

impl RealEndgame {
    /// `hands` are both players' remaining pairs of cards and how likely they are.
    pub fn new(shape: Shape, pay: Payoff, hands: [Vec<([Card; 2], f32)>; 2]) -> Self {
        let mut b = Builder { shape, nodes: vec![], spots: HashMap::new() };
        b.build(0, shape.stake, NONE, shape.right, 1);
        let mut deck: Vec<Card> = hands.iter().flatten().flat_map(|h| h.0).collect();
        deck.sort_by_key(order);
        deck.dedup();
        let mut strength = [NONE; W];
        deck.iter().zip(&mut strength).for_each(|(c, s)| *s = c.strength());
        let equal = std::array::from_fn(|i| {
            (strength.partition_point(|&s| s < strength[i]), strength.partition_point(|&s| s <= strength[i]))
        });
        let place = |c: Card| deck.iter().position(|&d| d == c).unwrap() as u8;
        let mut pairs = [vec![], vec![]];
        let mut pair_at = [vec![NOWHERE; W * W], vec![NOWHERE; W * W]];
        let mut reach = [vec![], vec![]];
        for p in 0..2 {
            let all: f32 = hands[p].iter().map(|h| h.1).sum();
            reach[p] = vec![ZERO; hands[p].len().div_ceil(W)];
            for (i, (cards, w)) in hands[p].iter().enumerate() {
                let mut pair = cards.map(place);
                pair.sort();
                pairs[p].push(pair);
                let [a, b] = pair.map(|x| x as usize);
                pair_at[p][a * W + b] = i as u16;
                pair_at[p][b * W + a] = i as u16;
                reach[p][i / W][i % W] = w / all;
            }
        }
        let with = [0, 1].map(|p| {
            let row = |at: &[u16]| {
                let at = at.iter().enumerate().filter(|(_, &p)| p != NOWHERE);
                at.map(|(x, &p)| (x as u8, (p as usize / W) as u8, (p as usize % W) as u8)).collect()
            };
            pair_at[p].chunks(W).map(row).collect()
        });
        let mut entry = vec![NOWHERE; b.nodes.len()];
        for n in b.nodes.iter().filter(|n| n.stage == 1) {
            if let Edge::Cards(child) = n.edges[0] {
                entry[child as usize] = 0;
            }
        }
        // Rows of each node within its block: hands, or two cases for the last reply.
        let mut size = [0; 4];
        let mut offset = vec![];
        let mut within = vec![];
        let leader = if shape.parda { L } else { F };
        let mut sizes: Vec<usize> = vec![];
        for (id, n) in b.nodes.iter().enumerate() {
            within.push(sizes.len());
            let rows = match (n.stage, n.actor as usize) {
                (0, p) => reach[p].len(),
                (1, F) => reach[F].len(),
                (3, p) if p != leader => 2,
                _ => 1,
            };
            // Nothing to learn where there is no choice.
            let rows = if n.actions > 1 { rows } else { 0 };
            let block = &mut size[if n.stage == 3 { 2 } else { n.stage as usize }];
            offset.push(*block);
            *block += 3 * rows * n.actions as usize;
            if entry[id] != NOWHERE {
                // Everything after this entrance is together, for the sake of speed.
                sizes.push(size[2]);
                size[2] = 0;
            }
        }
        let mut table = Table {
            nodes: b.nodes,
            spots: b.spots,
            pay,
            parda: shape.parda,
            strength,
            equal,
            pairs,
            with,
            pair_at,
            reach,
            concedes: vec![],
            offset,
            leads: (size[0], size[1]),
            boards: vec![],
            within,
            board: vec![NOWHERE; W * W],
            deck,
            slip: 0.002,
        };
        table.concedes = (0..table.deck.len())
            .map(|c| {
                let mut out = vec![[ZERO; 2]; table.reach[F].len()];
                for (i, pair) in table.pairs[F].iter().enumerate() {
                    let loses = pair.map(|f| f as usize != c && table.end(c, f as usize) == Some(L));
                    if loses[0] != loses[1] {
                        out[i / W][loses[1] as usize][i % W] = 1.0;
                    }
                }
                out
            })
            .collect();
        let mut count = 0;
        for (c, f) in (0..table.deck.len()).flat_map(|c| (0..table.deck.len()).map(move |f| (c, f))) {
            let held = |p: usize, x: usize| table.pair_at[p][x * W..][..W].iter().any(|&p| p != NOWHERE);
            if c != f && table.end(c, f).is_none() && held(L, c) && held(F, f) {
                table.board[c * W + f] = count;
                count += 1;
            }
        }
        let mut end = table.leads.0 + table.deck.len() * table.leads.1;
        for size in sizes {
            table.boards.push((end, size));
            end += count as usize * size;
        }
        let memory =
            Memory { rows: vec![ZERO; end], mode: Mode::Average, note: None, noted: [ZERO; ACTIONS] };
        RealEndgame { table, memory, gate: None, iterations: 0 }
    }

    pub fn megabytes(&self) -> usize {
        (self.memory.rows.len() * W * 4) >> 20
    }

    fn pass(&mut self, mode: Mode) -> [Vec<Row>; 2] {
        self.memory.mode = mode;
        let t = &self.table;
        t.lead(&mut self.memory, t.nodes.len() as u32 - 1, [&t.reach[0], &t.reach[1]])
    }

    pub fn run(&mut self, iterations: u32) {
        for _ in 0..iterations {
            self.iterations += 1;
            if let Some((you, gate, _)) = &self.gate {
                let reach = self.table.reach[*you].as_flattened_mut();
                reach.iter_mut().zip(gate.reach()).for_each(|(to, r)| *to = r);
            }
            let v = self.pass(Mode::Learn((self.iterations as f32 / 100.0).powi(3)));
            if let Some((you, gate, range)) = &mut self.gate {
                gate.learn(v[*you].as_flattened().iter().copied());
                self.table.reach[*you].copy_from_slice(range);
            }
        }
    }

    /// Solves for a strategy against which no pair of this player does better than it did
    /// before. `worth` is relative to the same center as the payoffs.
    pub fn protect(&mut self, against: usize, worth: impl Fn([Card; 2]) -> f32) {
        let t = &self.table;
        let mut old = t.mass0(against, &t.reach[1 - against]);
        for (pair, met) in t.pairs[against].iter().zip(old.as_flattened_mut()) {
            *met *= worth(pair.map(|c| t.deck[c as usize]));
        }
        let range = t.reach[against].clone();
        let dealt = range.as_flattened().iter().map(|&r| (r > 0.0) as u8 as f32);
        self.gate =
            Some((against, Gate::new(STAY, range.as_flattened(), dealt, old.into_flattened()), range));
    }

    /// `(value for L, average gain of a perfect opponent)`, per hand that gets here.
    pub fn quality(&mut self) -> (f32, f32) {
        let mut score = |mode, p: usize| {
            let v = self.pass(mode);
            let sum = v[p].iter().zip(&self.table.reach[p]).map(|(v, r)| sum(&times(v, r))).sum::<f32>();
            let met = self.table.mass0(p, &self.table.reach[1 - p]);
            sum / met.iter().zip(&self.table.reach[p]).map(|(v, r)| self::sum(&times(v, r))).sum::<f32>()
        };
        let value = score(Mode::Average, L);
        (value, (score(Mode::Best(L), L) + score(Mode::Best(F), F)) / 2.0)
    }

    /// Row and place of a hand. `cards` are what the acting player has left.
    fn find(&self, spot: &Spot, seen: &Seen, cards: &[Card]) -> Option<(usize, usize, usize)> {
        let t = &self.table;
        let id = *t.spots.get(&(spot.stage, spot.history))? as usize;
        let n = &t.nodes[id];
        let k = n.actions as usize;
        if k == 1 {
            return Some((0, 0, 1));
        }
        let place = |c: Card| t.deck.iter().position(|&d| d == c);
        let [c, f] = seen.second.map(|c| c.and_then(place));
        let offset = t.offset[id];
        let base = match n.stage {
            0 => offset,
            1 => t.leads.0 + c? * t.leads.1 + offset,
            _ => {
                if t.board[c? * W + f?] == NOWHERE {
                    return None;
                }
                t.block(id, c?, f?) + offset
            }
        };
        let leader = if t.parda { L } else { F };
        Some(if let [a, b] = cards {
            let p = t.pair_at[n.actor as usize][place(*a)? * W + place(*b)?];
            if p == NOWHERE {
                return None;
            }
            (base + 3 * (p as usize / W) * k, p as usize % W, k)
        } else if n.stage < 3 {
            (base, place(cards[0])?, k)
        } else if n.actor as usize == leader {
            (base, place(seen.third?)?, k)
        } else {
            let (lead, mine) = (seen.third?, cards[0]);
            let beats = mine.strength() > lead.strength()
                || mine.strength() == lead.strength() && n.actor as usize == L;
            (base + 3 * beats as usize * k, place(lead)?, k)
        })
    }

    /// The acting player's strategy, over `cards` and then calls. False if this hand or situation was ruled out.
    pub fn strategy(&self, spot: &Spot, seen: &Seen, cards: &[Card], out: &mut [f32; 8]) -> bool {
        out.fill(0.0);
        let Some((at, i, k)) = self.find(spot, seen, cards) else { return false };
        if k == 1 {
            out[0] = 1.0;
            return true;
        }
        let average = |a: usize| self.memory.rows[at + 2 * k + a][i];
        let total: f32 = (0..k).map(average).sum();
        for (a, o) in out[..k].iter_mut().enumerate() {
            *o = if total > 1e-25 { average(a) / total } else { 1.0 / k as f32 };
        }
        // Practice slips are not advice.
        out[..k].iter_mut().for_each(|x| *x = (*x - 1.5 * self.table.slip / k as f32).max(0.0));
        let total: f32 = out.iter().sum();
        out.iter_mut().for_each(|x| *x /= total);
        if swapped(cards) {
            out.swap(0, 1);
        }
        true
    }

    /// What each action is worth to a hand, in payoff units, if both follow the average
    /// strategy.
    pub fn action_values(&mut self, spot: &Spot, seen: &Seen, cards: &[Card]) -> Option<Vec<f32>> {
        let (at, i, k) = self.find(spot, seen, cards)?;
        if k == 1 {
            return Some(vec![0.0]);
        }
        self.memory.note = Some(at);
        self.pass(Mode::Average);
        let values = self.memory.noted;
        // If every ending pays 1, the value is the chance of getting here.
        let pay = std::mem::replace(&mut self.table.pay, [[1.0; 5]; 2]);
        self.pass(Mode::Average);
        self.table.pay = pay;
        self.memory.note = None;
        let chance = self.memory.noted[0][i].abs().max(1e-20);
        let mut out: Vec<f32> = (0..k).map(|a| values[a][i] / chance).collect();
        if swapped(cards) {
            out.swap(0, 1);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::full_deck;

    fn all_pairs(gone: &[Card]) -> Vec<([Card; 2], f32)> {
        let deck: Vec<Card> = full_deck().into_iter().filter(|c| !gone.contains(c)).collect();
        let n = deck.len();
        (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).map(|(i, j)| ([deck[i], deck[j]], 1.0)).collect()
    }

    fn payoff() -> Payoff {
        [[0.0, 0.01, 0.02, 0.03, 0.04], [0.0, -0.01, -0.02, -0.03, -0.04]]
    }

    #[test]
    fn converges_and_adds_up() {
        for parda in [false, true] {
            let gone: Vec<Card> = ["6e", if parda { "6b" } else { "5b" }].map(|c| c.parse().unwrap()).into();
            let shape = Shape { parda, stake: 1, right: NONE, max_raise: [3, 3] };
            let mut e = RealEndgame::new(shape, payoff(), [all_pairs(&gone), all_pairs(&gone)]);
            e.run(100);
            let met = |p: usize, e: &RealEndgame, v: &[Row]| -> f32 {
                v.iter().zip(&e.table.reach[p]).map(|(v, r)| sum(&times(v, r))).sum()
            };
            let v = e.pass(Mode::Average);
            let both = met(L, &e, &v[L]) + met(F, &e, &v[F]);
            assert!(both.abs() < 2e-7, "values must cancel out: {both}");
            let (value, gain) = e.quality();
            println!("parda {parda}: value {value} gain {gain} MB {}", e.megabytes());
            assert!(gain > -1e-6 && gain < 1.5e-4, "{gain}");
        }
    }
}

//! Sampled CFR over the full deck.
//!
//! Each pass samples one hand for the opponent and updates every class of hand of the
//! other player at once. Until the first trick ends, a player's information set is its
//! class plus the public history. Later tricks group similar histories to fit in memory.
use crate::classes::{Classes, NONE, STRENGTHS};
use crate::public::{Act, Acts, Envido, Equity, Public, NO_SCORE};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;

/// The keys are already well mixed bits, so one multiplication is enough.
#[derive(Default)]
pub struct KeyHasher(u64);
impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!()
    }
    fn write_u64(&mut self, x: u64) {
        let h = x.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 29);
    }
}
type KeyMap<V> = HashMap<u64, V, BuildHasherDefault<KeyHasher>>;

/// First envido score of each bucket while the first trick is being played.
const FINE: [u8; 9] = [0, 20, 24, 26, 28, 30, 32, 33, 34];
/// Coarser version for later tricks.
const COARSE: [u8; 9] = [0, 0, 1, 1, 2, 3, 4, 4, 5];

pub fn score_bucket(score: u8) -> usize {
    (1..FINE.len()).find(|&b| score < FINE[b]).unwrap() - 1
}

/// Strengths grouped for remembering cards of earlier tricks.
fn card_bucket(s: u8) -> u64 {
    [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3][s as usize]
}

/// What a player's hand looks like after playing some cards.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Domain {
    /// Whole hands: a range of classes.
    Hand,
    /// The mano's hands, having led this strength with the first trick unfinished.
    Led(u8),
    Pair,
    Single,
    /// Nothing hidden.
    Known,
}

pub fn domain(p: &Public, player: usize) -> Domain {
    match (p.trick, p.cards_played(player)) {
        (0, 0) => Domain::Hand,
        (0, _) => Domain::Led(p.played[0][player]),
        (_, 1) => Domain::Pair,
        (_, 2) => Domain::Single,
        _ => Domain::Known,
    }
}

/// Position of a hand within a domain. Cards already played have been removed.
#[derive(Clone, Copy, Debug)]
pub struct Holding {
    pub class: u16,
    /// Remaining strengths, increasing; the first `3 - cards played` are valid.
    pub cards: [u8; 3],
}

impl Holding {
    pub fn new(c: &Classes, class: usize) -> Self {
        Holding { class: class as u16, cards: c.cards[class] }
    }

    pub fn without(mut self, slot: usize) -> Self {
        for i in slot..2 {
            self.cards[i] = self.cards[i + 1];
        }
        self.cards[2] = NONE;
        self
    }

    /// Whether this slot is a real choice rather than a repeated strength.
    pub fn distinct(&self, slot: usize) -> bool {
        slot == 0 || self.cards[slot] != self.cards[slot - 1]
    }
}

struct Node {
    offset: usize,
    /// First index of the domain stored, for hands with a known envido range.
    base: u32,
    len: u32,
}

pub struct Tables {
    pub classes: Classes,
    /// Classes whose envido score falls in each fine bucket start here.
    bucket_start: [usize; 9],
    /// `slot_ok[domain][slot][index]` is 1 where that slot is a real choice.
    hand_ok: [Vec<f32>; 3],
    pair_ok: [Vec<f32>; 2],
    led_index: Vec<Vec<u16>>,
    cumulative: Vec<f32>,
}

impl Default for Tables {
    fn default() -> Self {
        Self::new()
    }
}

impl Tables {
    pub fn new() -> Self {
        let c = Classes::new();
        let ok = |a: u8, b: u8| (a != b) as u8 as f32;
        let hand_ok = [0, 1, 2].map(|s| {
            c.cards.iter().map(|h| if s == 0 { 1.0 } else { ok(h[s], h[s - 1]) }).collect::<Vec<_>>()
        });
        let pair_ok = [vec![1.0; c.pairs.len()], c.pairs.iter().map(|p| ok(p[0], p[1])).collect()];
        let led_index = c.with.iter().map(|l| {
            let mut v = vec![u16::MAX; c.len()];
            l.iter().enumerate().for_each(|(i, x)| v[x.0 as usize] = i as u16);
            v
        });
        let mut total = 0.0;
        Tables {
            bucket_start: FINE.map(|f| c.envido.partition_point(|&e| e < f)),
            hand_ok,
            pair_ok,
            led_index: led_index.collect(),
            cumulative: c
                .prob
                .iter()
                .map(|p| {
                    total += p;
                    total
                })
                .collect(),
            classes: c,
        }
    }

    pub fn domain_len(&self, d: Domain) -> usize {
        match d {
            Domain::Hand => self.classes.len(),
            Domain::Led(s) => self.classes.with[s as usize].len(),
            Domain::Pair => self.classes.pairs.len(),
            Domain::Single => STRENGTHS,
            Domain::Known => 1,
        }
    }

    pub fn index(&self, d: Domain, h: &Holding) -> usize {
        match d {
            Domain::Hand => h.class as usize,
            Domain::Led(s) => self.led_index[s as usize][h.class as usize] as usize,
            Domain::Pair => self.classes.pair(h.cards[0], h.cards[1]).unwrap(),
            Domain::Single => h.cards[0] as usize,
            Domain::Known => 0,
        }
    }

    fn slot_ok(&self, d: Domain, slot: usize) -> Option<&[f32]> {
        match d {
            Domain::Hand => Some(&self.hand_ok[slot]),
            Domain::Pair => Some(&self.pair_ok[slot]),
            _ => None,
        }
    }

    /// Envido score of each index, where it still matters.
    fn envido_at(&self, d: Domain, i: usize) -> u8 {
        match d {
            Domain::Hand => self.classes.envido[i],
            Domain::Led(s) => self.classes.envido[self.classes.with[s as usize][i].0 as usize],
            _ => unreachable!(),
        }
    }

    /// Classes a player can hold given the envido scores shown.
    fn known_range(&self, p: &Public, player: usize) -> Range<usize> {
        let b = &self.bucket_start;
        match p.envido {
            Envido::Accepted { mano, .. } if player == 0 => {
                let k = score_bucket(mano);
                b[k]..b[k + 1]
            }
            Envido::Accepted { mano, pie: NO_SCORE, .. } => 0..b[score_bucket(mano) + 1],
            Envido::Accepted { pie, .. } => {
                let k = score_bucket(pie);
                b[k]..b[k + 1]
            }
            _ => 0..self.classes.len(),
        }
    }
}

/// Identifies a group of public situations that share a strategy.
pub fn public_key(p: &Public) -> u64 {
    let truco = p.stake as u64 | (p.raised_by as u64 & 3) << 3 | (p.right as u64 & 3) << 5;
    let small = |x: u8, coarse: bool| {
        let b = score_bucket(x);
        if coarse {
            COARSE[b] as u64
        } else {
            b as u64
        }
    };
    let envido = |coarse: bool| match p.envido {
        Envido::Open => 0,
        Envido::Unused => 1,
        Envido::Pending(c) => {
            let falta = !p.bets.can(crate::envido::Call::Falta) as u64;
            let real = !p.bets.can(crate::envido::Call::Real) as u64;
            // The refusal price tells the remaining histories apart.
            2 | (c as u64) << 3
                | falta << 4
                | real << 5
                | (p.bets.refused_points() as u64) << 6
                | (p.bets.accepted_points(0) as u64) << 10
                | (p.bets.can(crate::envido::Call::Envido) as u64) << 14
        }
        Envido::Refused { winner } => {
            let pot = if coarse { (p.pot > 2) as u64 } else { p.pot as u64 };
            3 | (winner as u64) << 3 | pot << 4
        }
        Envido::Accepted { winner, mano, pie } => {
            let pot = match (coarse, p.pot) {
                (false, x) => x as u64,
                (true, 0..=5) => 0,
                _ => 1,
            };
            let other = if pie == NO_SCORE { 15 } else { small(pie, coarse) };
            4 | (winner as u64) << 3 | pot << 4 | small(mano, coarse) << 9 | other << 13
        }
    };
    let t = p.trick as u64;
    // Which calls are left depends on the exact score, which the rest may blur.
    let head = t | truco << 2 | (p.actions().len() as u64) << 60;
    if t == 0 {
        return head | (p.played[0][0] as u64) << 9 | envido(false) << 16;
    }
    let first = match p.trick_winner(0) {
        Some(w) => w as u64,
        None => 2,
    };
    let [m, q] = p.played[0];
    let past = first | card_bucket(m) << 2 | card_bucket(q) << 4;
    let lead = p.played[p.trick as usize][p.leader as usize] as u64;
    let mut key = head | past << 9 | lead << 15 | envido(true) << 19;
    if t == 2 {
        key |= (card_bucket(p.played[1][0]) << 2 | card_bucket(p.played[1][1])) << 40;
    }
    key
}

/// Weights carried down for the player being updated, over its current domain.
struct Mine {
    /// Probability of holding each hand, given the opponent's.
    chance: Vec<f32>,
    /// Prior times the probability of having played this way.
    reach: Vec<f32>,
    /// Indices still possible.
    range: Range<usize>,
}

pub struct Blueprint<'a> {
    pub t: &'a Tables,
    pub equity: &'a Equity,
    nodes: KeyMap<Node>,
    /// Per node: regrets `[action][index]`, then the average strategy likewise.
    data: Vec<f32>,
    pub iterations: u64,
    weight: f32,
    pub alpha: f64,
    pub gamma: f64,
    pub floor: f32,
    avg_weight: f32,
    rng: u64,
    pool: Vec<Vec<f32>>,
    value_sum: [f64; 2],
}

impl<'a> Blueprint<'a> {
    pub fn new(t: &'a Tables, equity: &'a Equity) -> Self {
        Blueprint {
            t,
            equity,
            nodes: KeyMap::default(),
            data: Vec::new(),
            iterations: 0,
            weight: 0.0,
            alpha: 1.0,
            gamma: 1.0,
            floor: f32::NEG_INFINITY,
            avg_weight: 0.0,
            rng: 0x9E37_79B9_7F4A_7C15,
            pool: Vec::new(),
            value_sum: [0.0; 2],
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn megabytes(&self) -> usize {
        self.data.len() * 4 >> 20
    }

    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn take(&mut self, len: usize) -> Vec<f32> {
        let mut v = self.pool.pop().unwrap_or_default();
        v.clear();
        v.resize(len, 0.0);
        v
    }

    fn give(&mut self, v: Vec<f32>) {
        self.pool.push(v);
    }

    /// Runs passes from the start of a hand at this score.
    pub fn run(&mut self, score: [u8; 2], passes: u64) {
        let n = self.t.classes.len();
        for _ in 0..passes {
            self.iterations += 1;
            self.weight = (self.iterations as f64).powf(self.alpha) as f32;
            self.avg_weight = (self.iterations as f64 / 1000.0).powf(self.gamma) as f32;
            for me in 0..2 {
                // Evenly spread samples of the opponent's hand.
                let u = (self.iterations as f64 * 0.618_033_988_749_895 + 0.5 * me as f64).fract() as f32;
                let o = self.t.cumulative.partition_point(|&c| c < u).min(n - 1);
                let mut mine = Mine { chance: self.take(n), reach: self.take(n), range: 0..n };
                mine.chance.copy_from_slice(&self.t.classes.given[o * n..(o + 1) * n]);
                mine.reach.copy_from_slice(&self.t.classes.prob);
                let v = self.walk(&Public::new(score), me, &mine, &Holding::new(&self.t.classes, o));
                let value: f32 = v.iter().zip(&mine.chance).map(|(v, c)| v * c).sum();
                self.value_sum[me] += value as f64 * self.iterations as f64;
                self.give(v);
                self.give(mine.chance);
                self.give(mine.reach);
            }
        }
    }

    /// Running estimate of the mano's match equity at the root.
    pub fn value(&self) -> f64 {
        let total = (self.iterations * (self.iterations + 1) / 2) as f64;
        (self.value_sum[0] + total - self.value_sum[1]) / 2.0 / total
    }

    fn node(&mut self, p: &Public, actor: usize, actions: usize) -> (usize, usize, usize) {
        let key = public_key(p);
        if let Some(n) = self.nodes.get(&key) {
            return (n.offset, n.base as usize, n.len as usize);
        }
        let d = domain(p, actor);
        let range = match d {
            Domain::Hand => self.t.known_range(p, actor),
            _ => 0..self.t.domain_len(d),
        };
        let offset = self.data.len();
        self.data.resize(offset + 2 * actions * range.len(), 0.0);
        self.nodes.insert(key, Node { offset, base: range.start as u32, len: range.len() as u32 });
        (offset, range.start, range.len())
    }

    /// Value for `me` of every hand in its domain, against `opp`.
    fn walk(&mut self, p: &Public, me: usize, mine: &Mine, opp: &Holding) -> Vec<f32> {
        let actor = p.to_act();
        let acts = p.actions();
        let (offset, base, len) = self.node(p, actor, acts.len());
        if actor == me {
            self.walk_mine(p, me, mine, opp, &acts, (offset, base, len))
        } else {
            let i = self.t.index(domain(p, actor), opp) - base;
            let mut sigma = [0.0; 8];
            current(&self.data[offset..], len, i, &acts, opp, &mut sigma);
            let mut x = self.random();
            let mut pick = usize::MAX;
            for (a, &s) in sigma[..acts.len()].iter().enumerate() {
                if s > 0.0 {
                    pick = a;
                    x -= s;
                    if x < 0.0 {
                        break;
                    }
                }
            }
            match acts[pick] {
                Act::Card(slot) => self.opp_plays(p, me, mine, opp, slot as usize),
                a => self.after_call(p, a, me, mine, opp),
            }
        }
    }

    fn constant(&mut self, mine: &Mine, mano_equity: f32, me: usize) -> Vec<f32> {
        let mut v = self.take(mine.chance.len());
        v.fill(if me == 0 { mano_equity } else { 1.0 - mano_equity });
        v
    }

    fn after_call(&mut self, p: &Public, a: Act, me: usize, mine: &Mine, opp: &Holding) -> Vec<f32> {
        let mut q = *p;
        if let (Envido::Pending(_), Act::Yes) = (p.envido, a) {
            return self.show_envido(p, me, mine, opp);
        }
        if let Some(w) = q.call(a) {
            return self.constant(mine, q.payoff(self.equity, w), me);
        }
        if q.match_over() {
            return self.constant(mine, q.payoff_match_over(), me);
        }
        self.walk(&q, me, mine, opp)
    }

    fn show_envido(&mut self, p: &Public, me: usize, mine: &Mine, opp: &Holding) -> Vec<f32> {
        let d = domain(p, me);
        let theirs = self.t.classes.envido[opp.class as usize];
        let mut out = self.take(mine.chance.len());
        let mut i = mine.range.start;
        while i < mine.range.end {
            // Hands that lead to the same public result are contiguous.
            let e = self.t.envido_at(d, i);
            let i_win = if me == 0 { e >= theirs } else { e > theirs };
            let bucket = if me == 1 && !i_win { usize::MAX } else { score_bucket(e) };
            let mut end = i + 1;
            while end < mine.range.end {
                let f = self.t.envido_at(d, end);
                let f_win = if me == 0 { f >= theirs } else { f > theirs };
                let f_bucket = if me == 1 && !f_win { usize::MAX } else { score_bucket(f) };
                if (f_win, f_bucket) != (i_win, bucket) {
                    break;
                }
                end += 1;
            }
            let mut q = *p;
            if me == 0 {
                q.show(e, theirs)
            } else {
                q.show(theirs, e)
            }
            if q.match_over() {
                let v = q.payoff_match_over();
                out[i..end].fill(if me == 0 { v } else { 1.0 - v });
            } else {
                let sub =
                    Mine { chance: self.copy(&mine.chance), reach: self.copy(&mine.reach), range: i..end };
                let v = self.walk(&q, me, &sub, opp);
                out[i..end].copy_from_slice(&v[i..end]);
                self.give(v);
                self.give(sub.chance);
                self.give(sub.reach);
            }
            i = end;
        }
        out
    }

    fn copy(&mut self, x: &[f32]) -> Vec<f32> {
        let mut v = self.pool.pop().unwrap_or_default();
        v.clear();
        v.extend_from_slice(x);
        v
    }

    fn opp_plays(&mut self, p: &Public, me: usize, mine: &Mine, opp: &Holding, slot: usize) -> Vec<f32> {
        let mut q = *p;
        let won = q.play(opp.cards[slot]);
        let next = opp.without(slot);
        if let Some(w) = won {
            return self.constant(mine, q.payoff(self.equity, w), me);
        }
        if let (Domain::Led(s), Domain::Pair) = (domain(p, me), domain(&q, me)) {
            // The first trick just ended: only my remaining pair matters now.
            let pairs = self.t.classes.pairs.len();
            let mut sub = Mine { chance: self.take(pairs), reach: self.take(pairs), range: 0..pairs };
            let with = &self.t.classes.with[s as usize];
            for i in mine.range.clone() {
                sub.chance[with[i].2 as usize] += mine.chance[i];
                sub.reach[with[i].2 as usize] += mine.reach[i];
            }
            let v = self.walk(&q, me, &sub, &next);
            let mut out = self.take(mine.chance.len());
            for i in mine.range.clone() {
                out[i] = v[with[i].2 as usize];
            }
            self.give(v);
            self.give(sub.chance);
            self.give(sub.reach);
            return out;
        }
        self.walk(&q, me, mine, &next)
    }

    fn walk_mine(
        &mut self,
        p: &Public,
        me: usize,
        mine: &Mine,
        opp: &Holding,
        acts: &Acts,
        (offset, base, len): (usize, usize, usize),
    ) -> Vec<f32> {
        let d = domain(p, me);
        let n = mine.chance.len();
        let k = acts.len();
        let r = mine.range.clone();
        let t = self.t;
        // Current strategy, `[action][index]`.
        let mut sigma = self.take(k * n);
        let mut total = self.take(n);
        let mut count = self.take(n);
        for (a, act) in acts.iter().enumerate() {
            let regret = &self.data[offset + a * len + r.start - base..][..r.len()];
            let s = &mut sigma[a * n + r.start..][..r.len()];
            let total = &mut total[r.clone()];
            let count = &mut count[r.clone()];
            let ok = if let Act::Card(slot) = act { t.slot_ok(d, *slot as usize) } else { None };
            for i in 0..s.len() {
                s[i] = regret[i].max(0.0);
                total[i] += s[i];
            }
            match ok {
                Some(ok) => count.iter_mut().zip(&ok[r.clone()]).for_each(|(c, o)| *c += o),
                None => count.iter_mut().for_each(|c| *c += 1.0),
            }
        }
        for (a, act) in acts.iter().enumerate() {
            let ok = if let Act::Card(slot) = act { t.slot_ok(d, *slot as usize) } else { None };
            let s = &mut sigma[a * n..(a + 1) * n];
            for i in r.clone() {
                let uniform = ok.map_or(1.0, |ok| ok[i]) / count[i];
                s[i] = if total[i] > 1e-12 { s[i] / total[i] } else { uniform };
            }
        }
        // Value of each action, `[action][index]`.
        let mut values = self.take(k * n);
        for (a, act) in acts.iter().enumerate() {
            if let Act::Card(_) = act {
                continue;
            }
            let mut reach = self.take(n);
            for i in r.clone() {
                reach[i] = mine.reach[i] * sigma[a * n + i];
            }
            let sub = Mine { chance: self.copy(&mine.chance), reach, range: r.clone() };
            let v = self.after_call(p, *act, me, &sub, opp);
            values[a * n..(a + 1) * n].copy_from_slice(&v);
            self.give(v);
            self.give(sub.chance);
            self.give(sub.reach);
        }
        self.my_cards(p, me, mine, opp, &sigma, &mut values);

        let out = &mut total;
        out.fill(0.0);
        for a in 0..k {
            for i in r.clone() {
                out[i] += sigma[a * n + i] * values[a * n + i];
            }
        }
        let (w, floor, avg_w) = (self.weight, self.floor, self.avg_weight);
        for (a, act) in acts.iter().enumerate() {
            let ok = if let Act::Card(slot) = act { t.slot_ok(d, *slot as usize) } else { None };
            let v = &values[a * n + r.start..][..r.len()];
            let s = &sigma[a * n + r.start..][..r.len()];
            let (base_v, chance, reach) = (&out[r.clone()], &mine.chance[r.clone()], &mine.reach[r.clone()]);
            let at = offset + a * len + r.start - base;
            let regret = &mut self.data[at..][..r.len()];
            match ok {
                Some(ok) => {
                    let ok = &ok[r.clone()];
                    for i in 0..regret.len() {
                        regret[i] = (regret[i] + w * chance[i] * (v[i] - base_v[i]) * ok[i]).max(floor);
                    }
                }
                None => {
                    for i in 0..regret.len() {
                        regret[i] = (regret[i] + w * chance[i] * (v[i] - base_v[i])).max(floor);
                    }
                }
            }
            let average = &mut self.data[at + acts.len() * len..][..r.len()];
            for i in 0..average.len() {
                average[i] += avg_w * reach[i] * s[i];
            }
        }
        self.give(sigma);
        self.give(count);
        self.give(values);
        total
    }

    /// Fills in the value of playing each of my cards.
    fn my_cards(
        &mut self,
        p: &Public,
        me: usize,
        mine: &Mine,
        opp: &Holding,
        sigma: &[f32],
        values: &mut [f32],
    ) {
        if p.envido != Envido::Open && matches!(p.envido, Envido::Pending(_)) || p.raised_by != NONE {
            return;
        }
        let t = self.t;
        let c = &t.classes;
        let n = mine.chance.len();
        let r = mine.range.clone();
        let d = domain(p, me);
        for s in 0..STRENGTHS as u8 {
            let mut q = *p;
            let won = q.play(s);
            if let Some(w) = won {
                let e = q.payoff(self.equity, w);
                let e = if me == 0 { e } else { 1.0 - e };
                match d {
                    Domain::Hand => unreachable!(),
                    Domain::Pair => {
                        for x in 0..STRENGTHS as u8 {
                            if let Some(i) = c.pair(s, x) {
                                values[(s > x) as usize * n + i] = e;
                            }
                        }
                    }
                    _ => values[s as usize] = e,
                }
                continue;
            }
            match d {
                Domain::Hand => {
                    let with = &c.with[s as usize];
                    let lo = with.partition_point(|x| (x.0 as usize) < r.start);
                    let hi = with.partition_point(|x| (x.0 as usize) < r.end);
                    if lo == hi {
                        continue;
                    }
                    if me == 0 {
                        let m = with.len();
                        let mut sub = Mine { chance: self.take(m), reach: self.take(m), range: lo..hi };
                        for i in lo..hi {
                            let (k, slot, _) = with[i];
                            sub.chance[i] = mine.chance[k as usize];
                            sub.reach[i] = mine.reach[k as usize] * sigma[slot as usize * n + k as usize];
                        }
                        let v = self.walk(&q, me, &sub, opp);
                        for i in lo..hi {
                            let (k, slot, _) = with[i];
                            values[slot as usize * n + k as usize] = v[i];
                        }
                        self.give(v);
                        self.give(sub.chance);
                        self.give(sub.reach);
                    } else {
                        let m = c.pairs.len();
                        let mut sub = Mine { chance: self.take(m), reach: self.take(m), range: 0..m };
                        for &(k, slot, pair) in &with[lo..hi] {
                            sub.chance[pair as usize] += mine.chance[k as usize];
                            sub.reach[pair as usize] +=
                                mine.reach[k as usize] * sigma[slot as usize * n + k as usize];
                        }
                        let v = self.walk(&q, me, &sub, opp);
                        for &(k, slot, pair) in &with[lo..hi] {
                            values[slot as usize * n + k as usize] = v[pair as usize];
                        }
                        self.give(v);
                        self.give(sub.chance);
                        self.give(sub.reach);
                    }
                }
                Domain::Pair => {
                    let mut sub = Mine {
                        chance: self.take(STRENGTHS),
                        reach: self.take(STRENGTHS),
                        range: 0..STRENGTHS,
                    };
                    let mut any = 0.0;
                    for x in 0..STRENGTHS as u8 {
                        if let Some(i) = c.pair(s, x) {
                            let slot = (s > x) as usize;
                            sub.chance[x as usize] = mine.chance[i];
                            sub.reach[x as usize] = mine.reach[i] * sigma[slot * n + i];
                            any += mine.chance[i];
                        }
                    }
                    if any > 0.0 {
                        let v = self.walk(&q, me, &sub, opp);
                        for x in 0..STRENGTHS as u8 {
                            if let Some(i) = c.pair(s, x) {
                                values[(s > x) as usize * n + i] = v[x as usize];
                            }
                        }
                        self.give(v);
                    }
                    self.give(sub.chance);
                    self.give(sub.reach);
                }
                Domain::Single => {
                    let i = s as usize;
                    if mine.chance[i] > 0.0 {
                        let mut sub = Mine { chance: self.take(1), reach: self.take(1), range: 0..1 };
                        sub.chance[0] = mine.chance[i];
                        sub.reach[0] = mine.reach[i] * sigma[i];
                        let v = self.walk(&q, me, &sub, opp);
                        values[i] = v[0];
                        self.give(v);
                        self.give(sub.chance);
                        self.give(sub.reach);
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    /// Average strategy of one hand at a public situation, over `p.actions()`.
    /// Uniform where the solver has never been.
    pub fn strategy(&self, p: &Public, h: &Holding, out: &mut [f32; 8]) {
        let acts = p.actions();
        let k = acts.len();
        let Some(n) = self.nodes.get(&public_key(p)) else {
            return normalize(&acts, h, out);
        };
        let len = n.len as usize;
        let i = self.t.index(domain(p, p.to_act()), h) - n.base as usize;
        for (a, o) in out[..k].iter_mut().enumerate() {
            *o = self.data[n.offset + (k + a) * len + i];
        }
        normalize(&acts, h, out);
    }
}

/// Regret matching for a single hand.
fn current(regret: &[f32], len: usize, i: usize, acts: &Acts, h: &Holding, out: &mut [f32; 8]) {
    for a in 0..acts.len() {
        out[a] = regret[a * len + i].max(0.0);
    }
    normalize(acts, h, out);
}

fn normalize(acts: &Acts, h: &Holding, out: &mut [f32; 8]) {
    let ok = |a: &Act| if let Act::Card(s) = a { h.distinct(*s as usize) } else { true };
    let total: f32 = out[..acts.len()].iter().sum();
    let count = acts.iter().filter(|a| ok(a)).count() as f32;
    for (o, a) in out.iter_mut().zip(acts.iter()) {
        *o = if total > 1e-12 {
            *o / total
        } else if ok(a) {
            1.0 / count
        } else {
            0.0
        };
    }
}

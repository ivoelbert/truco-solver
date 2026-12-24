//! Groups the 9,880 hands into 1,476 classes with the same three strengths and the
//! same envido score. Suits matter for nothing else, apart from which cards the
//! opponent can still hold.
use crate::cards::{all_hands, envido_score, full_deck, Hand};
use std::collections::BTreeMap;

pub const NONE: u8 = 15;
pub const STRENGTHS: usize = 14;
const NO_PAIR: u8 = 255;

pub struct Classes {
    /// Strengths in increasing order. Classes are sorted by envido score.
    pub cards: Vec<[u8; 3]>,
    pub envido: Vec<u8>,
    /// Probability of being dealt each class.
    pub prob: Vec<f32>,
    /// `given[o * n + k]`: probability of class `k` when the opponent holds `o`.
    pub given: Vec<f32>,
    /// Real hands and the class of each.
    pub hands: Vec<(Hand, u16)>,
    /// Unordered pairs of strengths that can be left after one card is played.
    pub pairs: Vec<[u8; 2]>,
    pair_id: [[u8; STRENGTHS]; STRENGTHS],
    /// Classes containing each strength: `(class, slot, remaining pair)`.
    pub with: Vec<Vec<(u16, u8, u8)>>,
}

impl Default for Classes {
    fn default() -> Self {
        Self::new()
    }
}

impl Classes {
    pub fn new() -> Self {
        let mut ids: BTreeMap<(u8, [u8; 3]), u16> = BTreeMap::new();
        let hands = all_hands(&full_deck());
        let key = |h: &Hand| {
            let mut s = h.map(|c| c.strength());
            s.sort();
            (envido_score(h), s)
        };
        for h in &hands {
            ids.insert(key(h), 0);
        }
        for (i, v) in ids.values_mut().enumerate() {
            *v = i as u16;
        }
        let n = ids.len();
        let hands: Vec<(Hand, u16)> = hands.iter().map(|h| (*h, ids[&key(h)])).collect();
        let masks: Vec<(u64, usize)> =
            hands.iter().map(|(h, k)| (h.iter().fold(0, |m, c| m | 1 << c.0), *k as usize)).collect();
        let mut size = vec![0u32; n];
        let mut joint = vec![0u32; n * n];
        for (a, i) in &masks {
            size[*i] += 1;
            for (b, j) in &masks {
                joint[i * n + j] += (a & b == 0) as u32;
            }
        }
        // Every hand leaves C(37, 3) = 7770 hands for the opponent.
        let given = (0..n * n).map(|x| joint[x] as f32 / (size[x / n] as f32 * 7770.0)).collect();
        let cards: Vec<[u8; 3]> = ids.keys().map(|k| k.1).collect();

        let mut pair_id = [[NO_PAIR; STRENGTHS]; STRENGTHS];
        let mut pairs: Vec<[u8; 2]> =
            cards.iter().flat_map(|c| [[c[1], c[2]], [c[0], c[2]], [c[0], c[1]]]).collect();
        pairs.sort();
        pairs.dedup();
        for (i, [a, b]) in pairs.iter().enumerate() {
            pair_id[*a as usize][*b as usize] = i as u8;
            pair_id[*b as usize][*a as usize] = i as u8;
        }
        let mut with = vec![vec![]; STRENGTHS];
        for (k, c) in cards.iter().enumerate() {
            for slot in 0..3 {
                if slot > 0 && c[slot] == c[slot - 1] {
                    continue;
                }
                let rest = [c[(slot == 0) as usize], c[2 - (slot == 2) as usize]];
                let pair = pair_id[rest[0] as usize][rest[1] as usize];
                with[c[slot] as usize].push((k as u16, slot as u8, pair));
            }
        }
        Classes {
            envido: ids.keys().map(|k| k.0).collect(),
            prob: size.iter().map(|&s| s as f32 / 9880.0).collect(),
            cards,
            given,
            hands,
            pairs,
            pair_id,
            with,
        }
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn pair(&self, a: u8, b: u8) -> Option<usize> {
        let p = self.pair_id[a as usize][b as usize];
        (p != NO_PAIR).then_some(p as usize)
    }

    pub fn class_of(&self, hand: &Hand) -> usize {
        let mut s = hand.map(|c| c.strength());
        s.sort();
        let e = envido_score(hand);
        (0..self.len()).find(|&k| self.envido[k] == e && self.cards[k] == s).unwrap()
    }
}

/// What a player still holds. Cards already played have been removed.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_cover_the_deck() {
        let c = Classes::new();
        assert_eq!(c.len(), 1476);
        assert!((c.prob.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        for o in [0, 700, 1475] {
            let total: f32 = c.given[o * c.len()..(o + 1) * c.len()].iter().sum();
            assert!((total - 1.0).abs() < 1e-5);
        }
        assert!(c.envido.windows(2).all(|w| w[0] <= w[1]));
        for (h, k) in c.hands.iter().step_by(97) {
            assert_eq!(c.class_of(h), *k as usize);
        }
        for (s, list) in c.with.iter().enumerate() {
            for &(k, slot, pair) in list {
                let mut all = c.pairs[pair as usize].to_vec();
                all.push(s as u8);
                all.sort();
                assert_eq!(all, c.cards[k as usize]);
                assert_eq!(c.cards[k as usize][slot as usize], s as u8);
            }
        }
    }
}

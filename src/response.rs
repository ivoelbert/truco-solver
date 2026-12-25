//! How much a perfect opponent could win against a strategy.
//!
//! This walks the real game: actual cards with suits, exact envido scores and full
//! memory, none of the grouping the solver uses. It also shares no walking code with
//! the solver, so it doubles as a check on it.
use crate::cards::{Card, Hand};
use crate::classes::Holding;
use crate::public::{Act, Envido, Equity, Public};

/// Something that says how a hand plays, as probabilities over `Public::actions`.
pub trait Strategy {
    fn strategy(&self, p: &Public, h: &Holding, out: &mut [f32; 8]);
}

/// One hand the opponent may hold.
#[derive(Clone, Copy)]
struct Other {
    weight: f32,
    holding: Holding,
    /// Real cards matching `holding.cards`, or just their strengths.
    cards: [Card; 3],
}

pub struct Responder<'a, S: Strategy> {
    pub classes: &'a crate::classes::Classes,
    pub equity: &'a Equity,
    pub strategy: &'a S,
    /// Track real cards with their suits. Much slower; otherwise the responder only
    /// sees strengths, like the solver.
    pub suits: bool,
    /// Only deviate before the first trick ends (a lower bound, for diagnosis).
    pub first_trick_only: bool,
}

/// Expected equity when responding perfectly, and when playing the strategy itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Values {
    pub best: f64,
    pub own: f64,
}

impl std::ops::AddAssign for Values {
    fn add_assign(&mut self, o: Values) {
        self.best += o.best;
        self.own += o.own;
    }
}

impl<S: Strategy> Responder<'_, S> {
    fn sorted(hand: &Hand) -> Hand {
        let mut h = *hand;
        h.sort_by_key(|c| c.strength());
        h
    }

    /// Values for `me` holding this hand at the start.
    pub fn hand(&self, score: [u8; 2], me: usize, hand: &Hand) -> Values {
        let c = self.classes;
        let mine = Holding::new(c, c.class_of(hand));
        if !self.suits {
            let given = &c.given[mine.class as usize * c.len()..][..c.len()];
            let others: Vec<Other> = (0..c.len())
                .filter(|&k| given[k] > 0.0)
                .map(|k| Other { weight: given[k], holding: Holding::new(c, k), cards: c.cards[k].map(Card) })
                .collect();
            return self.walk(&Public::new(score), me, &mine, &others);
        }
        let others: Vec<Other> = c
            .hands
            .iter()
            .filter(|(h, _)| crate::cards::disjoint(h, hand))
            .map(|(h, k)| Other {
                weight: 1.0 / 7770.0,
                holding: Holding::new(c, *k as usize),
                cards: Self::sorted(h),
            })
            .collect();
        self.walk(&Public::new(score), me, &mine, &others)
    }

    /// Values from the middle of a hand, given how likely each real hand of the opponent
    /// is and which cards each player has played.
    pub fn from(&self, p: &Public, me: usize, hand: &Hand, played: [&[Card]; 2], theirs: &[f32]) -> Values {
        let c = self.classes;
        let left = |hand: &Hand, played: &[Card]| {
            let mut cards = Self::sorted(hand);
            let mut holding = Holding::new(c, c.class_of(hand));
            for x in played {
                let slot = cards.iter().position(|y| y == x).expect("a card from this hand");
                cards[slot..].rotate_left(1);
                holding = holding.without(slot);
            }
            (cards, holding)
        };
        let gone = played[1 - me];
        let fits = |h: &Hand| crate::cards::disjoint(h, hand) && gone.iter().all(|x| h.contains(x));
        let others: Vec<Other> = c
            .hands
            .iter()
            .zip(theirs)
            .filter(|((h, _), &w)| w > 0.0 && fits(h))
            .map(|((h, _), &weight)| {
                let (cards, holding) = left(h, gone);
                Other { weight, holding, cards }
            })
            .collect();
        let total: f64 = others.iter().map(|o| o.weight as f64).sum();
        let v = self.walk(p, me, &left(hand, played[me]).1, &others);
        Values { best: v.best / total, own: v.own / total }
    }

    fn end(&self, me: usize, mano_equity: f32, others: &[Other]) -> Values {
        let w: f64 = others.iter().map(|o| o.weight as f64).sum();
        let v = w * if me == 0 { mano_equity } else { 1.0 - mano_equity } as f64;
        Values { best: v, own: v }
    }

    fn walk(&self, p: &Public, me: usize, mine: &Holding, others: &[Other]) -> Values {
        if others.is_empty() {
            return Values::default();
        }
        let acts = p.actions();
        let mut s = [0.0; 8];
        if p.to_act() == me {
            self.strategy.strategy(p, mine, &mut s);
            let mut out = Values { best: f64::NEG_INFINITY, own: 0.0 };
            for (a, act) in acts.iter().enumerate() {
                let v = match *act {
                    Act::Card(slot) => {
                        if !mine.distinct(slot as usize) {
                            continue;
                        }
                        let mut q = *p;
                        match q.play(mine.cards[slot as usize]) {
                            Some(w) => self.end(me, q.payoff(self.equity, w), others),
                            None => self.walk(&q, me, &mine.without(slot as usize), others),
                        }
                    }
                    act => self.call(p, act, me, mine, others),
                };
                out.best = out.best.max(v.best);
                out.own += s[a] as f64 * v.own;
            }
            if self.first_trick_only && p.trick > 0 {
                out.best = out.own;
            }
            return out;
        }
        let mut split: [Vec<Other>; 8] = Default::default();
        for o in others {
            self.strategy.strategy(p, &o.holding, &mut s);
            for a in 0..acts.len() {
                let weight = o.weight * s[a];
                if weight > 1e-9 {
                    split[a].push(Other { weight, ..*o });
                }
            }
        }
        let mut out = Values::default();
        // Hands by the real card they play.
        let mut by_card: Vec<Vec<Other>> = vec![vec![]; 40];
        for (a, act) in acts.iter().enumerate() {
            match *act {
                Act::Card(slot) => {
                    let slot = slot as usize;
                    for o in &split[a] {
                        // Equal strengths are equivalent to the strategy, so split them evenly.
                        let left = 3 - p.cards_played(p.to_act());
                        let same = (slot..left).filter(|&i| {
                            i == slot || self.suits && o.holding.cards[i] == o.holding.cards[slot]
                        });
                        let n = same.clone().count() as f32;
                        for i in same {
                            let mut cards = o.cards;
                            cards[i..].rotate_left(1);
                            let holding = o.holding.without(slot);
                            by_card[o.cards[i].0 as usize].push(Other {
                                weight: o.weight / n,
                                holding,
                                cards,
                            });
                        }
                    }
                }
                act => out += self.call(p, act, me, mine, &split[a]),
            }
        }
        for (card, group) in by_card.iter().enumerate().filter(|(_, g)| !g.is_empty()) {
            let mut q = *p;
            out += match q.play(if self.suits { Card(card as u8).strength() } else { card as u8 }) {
                Some(w) => self.end(me, q.payoff(self.equity, w), group),
                None => self.walk(&q, me, mine, group),
            };
        }
        out
    }

    fn call(&self, p: &Public, act: Act, me: usize, mine: &Holding, others: &[Other]) -> Values {
        if others.is_empty() {
            return Values::default();
        }
        if let (Envido::Pending(_), Act::Yes) = (p.envido, act) {
            let envido = |h: &Holding| self.classes.envido[h.class as usize];
            let e = envido(mine);
            // Group by exactly what is said out loud: one group for "son buenas".
            let mut groups: Vec<Vec<Other>> = vec![vec![]; 35];
            for o in others {
                let f = envido(&o.holding);
                groups[if me == 0 && f <= e { 34 } else { f as usize }].push(*o);
            }
            let mut out = Values::default();
            for g in groups.iter().filter(|g| !g.is_empty()) {
                let f = envido(&g[0].holding);
                let mut q = *p;
                if me == 0 {
                    q.show(e, f)
                } else {
                    q.show(f, e)
                }
                out += if q.match_over() {
                    self.end(me, q.payoff_match_over(), g)
                } else {
                    self.walk(&q, me, mine, g)
                };
            }
            return out;
        }
        let mut q = *p;
        match q.call(act) {
            Some(w) => self.end(me, q.payoff(self.equity, w), others),
            None if q.match_over() => self.end(me, q.payoff_match_over(), others),
            None => self.walk(&q, me, mine, others),
        }
    }

    /// Average gain of a perfect opponent, in match equity, over evenly spaced hands.
    /// Returns `(gain, standard error, value of the strategy for the mano)`.
    pub fn exploitability(&self, score: [u8; 2], hands: usize) -> (f64, f64, f64) {
        let all = &self.classes.hands;
        let mut gains = vec![];
        let mut own = [0.0; 2];
        for i in 0..hands {
            let mut gain = 0.0;
            for me in 0..2 {
                // A stride coprime with 9880 spreads the sample.
                let h = &all[(i * 6007 + 1234 + me * 4001) % all.len()].0;
                let v = self.hand(score, me, h);
                gain += v.best - v.own;
                own[me] += v.own / hands as f64;
            }
            gains.push(gain / 2.0);
        }
        let mean = gains.iter().sum::<f64>() / hands as f64;
        let var = gains.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / (hands as f64 - 1.0).max(1.0);
        (mean, (var / hands as f64).sqrt(), (own[0] + 1.0 - own[1]) / 2.0)
    }
}

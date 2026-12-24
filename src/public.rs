//! Everything both players can see, with cards reduced to strengths.
//!
//! Irse al mazo is left out: with the early fold costing 2, playing any card and then
//! refusing every bet is never worse. Calls that cannot change the match are also left
//! out, such as raising when the current stake already wins it.
use crate::classes::NONE;
use crate::envido::{Bets, Call};

pub const TARGET: u8 = 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Act {
    /// Play the n-th card in hand, by increasing strength.
    Card(u8),
    Raise,
    Yes,
    No,
    Env(Call),
}

/// Chance of winning the match for the player about to be mano, `[own][other]`.
#[derive(Clone, PartialEq, Debug)]
pub struct Equity(pub Vec<f32>);

impl Default for Equity {
    /// A rough starting guess; real values come from solving backwards.
    fn default() -> Self {
        let f = |i: usize| {
            let (a, b) = ((i / 30) as f32, (i % 30) as f32);
            let spread = ((60.0 - a - b) * 2.5).sqrt();
            1.0 / (1.0 + (-(a - b) * 1.7 / spread).exp())
        };
        Equity((0..900).map(f).collect())
    }
}

impl Equity {
    pub fn get(&self, mano: u8, pie: u8) -> f32 {
        self.0[mano as usize * 30 + pie as usize]
    }

    /// Match equity of this hand's mano once the hand ends at these scores.
    pub fn after(&self, mano: u8, pie: u8) -> f32 {
        if mano >= TARGET {
            1.0
        } else if pie >= TARGET {
            0.0
        } else {
            1.0 - self.get(pie, mano)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Envido {
    Open,
    /// Waiting for an answer to a call by this player.
    Pending(u8),
    /// Never called, or no longer possible.
    Unused,
    Refused {
        winner: u8,
    },
    /// The mano's score is public. The pie's is `NONE` after "son buenas".
    Accepted {
        winner: u8,
        mano: u8,
        pie: u8,
    },
}

pub const NO_SCORE: u8 = 255;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Public {
    /// Match score `[mano, pie]`, including envido points already won in this hand.
    pub score: [u8; 2],
    pub envido: Envido,
    pub bets: Bets,
    pub pot: u8,
    pub stake: u8,
    /// Who made the unanswered truco call, or `NONE`.
    pub raised_by: u8,
    /// Who may raise next, or `NONE` for either.
    pub right: u8,
    /// Strengths played, `[trick][player]`.
    pub played: [[u8; 2]; 3],
    pub trick: u8,
    pub leader: u8,
    /// Order of calls and cards in the first trick.
    pub log: u64,
    /// The same after the first trick, in the form `endgame::Spot` uses. Starts at 1.
    pub late: u32,
    /// Stake and right to raise when the first trick ended.
    pub first_bets: (u8, u8),
    /// The last thing that happened settled the envido.
    pub envido_was_last: bool,
}

impl Public {
    pub fn new(score: [u8; 2]) -> Self {
        Public {
            score,
            envido: Envido::Open,
            bets: Bets::default(),
            pot: 0,
            stake: 1,
            raised_by: NONE,
            right: NONE,
            played: [[NONE; 2]; 3],
            trick: 0,
            leader: 0,
            log: 0,
            late: 1,
            first_bets: (0, 0),
            envido_was_last: false,
        }
    }

    /// Identifies a situation in which the envido is not settled yet.
    pub fn early_key(&self) -> u64 {
        self.log << 4 | self.played[0][0] as u64
    }

    pub fn need(&self, p: usize) -> u8 {
        TARGET - self.score[p]
    }

    pub fn falta(&self) -> u8 {
        self.need(0).min(self.need(1))
    }

    pub fn to_act(&self) -> usize {
        if let Envido::Pending(c) = self.envido {
            1 - c as usize
        } else if self.raised_by != NONE {
            1 - self.raised_by as usize
        } else {
            let l = self.leader as usize;
            if self.played[self.trick as usize][l] == NONE {
                l
            } else {
                1 - l
            }
        }
    }

    /// How many cards a player has already played.
    pub fn cards_played(&self, p: usize) -> usize {
        self.trick as usize + (self.trick < 3 && self.played[self.trick as usize][p] != NONE) as usize
    }

    /// Calls, in a fixed order. `Card(i)` covers slots in the actor's hand; the caller
    /// skips repeated strengths.
    pub fn actions(&self) -> Acts {
        let me = self.to_act();
        let mut out = Acts::default();
        if let Envido::Pending(_) = self.envido {
            out.push(Act::Yes);
            out.push(Act::No);
            // Raising is pointless once the pot wins the match for either side.
            if self.bets.accepted_points(self.falta()) < self.need(0).max(self.need(1)) {
                self.bets.legal().for_each(|c| out.push(Act::Env(c)));
            }
            return out;
        }
        if self.raised_by != NONE {
            out.push(Act::Yes);
            out.push(Act::No);
            if self.stake < 3 && self.need(me) > self.stake + 1 {
                out.push(Act::Raise);
            }
        } else {
            (0..3 - self.cards_played(me) as u8).for_each(|i| out.push(Act::Card(i)));
            if self.stake < 4 && self.right != 1 - me as u8 && self.need(me) > self.stake {
                out.push(Act::Raise);
            }
        }
        if self.envido == Envido::Open && self.cards_played(me) == 0 {
            let all_same = self.need(0).max(self.need(1)) <= 1;
            Bets::default()
                .legal()
                .filter(|&c| !all_same || c == Call::Envido)
                .for_each(|c| out.push(Act::Env(c)));
        }
        out
    }

    /// Applies a call other than playing a card or accepting an envido.
    /// Returns the winner of the hand if it ends.
    pub fn call(&mut self, a: Act) -> Option<usize> {
        let me = self.to_act();
        self.record(a);
        match a {
            Act::Env(c) => {
                self.bets = self.bets.call(c);
                self.envido = Envido::Pending(me as u8);
            }
            Act::No => {
                if let Envido::Pending(c) = self.envido {
                    self.envido = Envido::Refused { winner: c };
                    self.settle(c as usize, self.bets.refused_points());
                } else {
                    return Some(1 - me);
                }
            }
            Act::Yes | Act::Raise => {
                if self.raised_by != NONE {
                    self.stake += 1;
                    if self.envido == Envido::Open {
                        self.envido = Envido::Unused;
                    }
                }
                if a == Act::Raise {
                    self.raised_by = me as u8;
                } else {
                    self.raised_by = NONE;
                    self.right = me as u8;
                }
            }
            Act::Card(_) => unreachable!(),
        }
        None
    }

    fn record(&mut self, a: Act) {
        self.envido_was_last = false;
        let code = match a {
            Act::No => 0,
            Act::Yes => 1,
            Act::Raise => 2,
            Act::Card(_) => 3,
            Act::Env(Call::Envido) => 4,
            Act::Env(Call::Real) => 5,
            Act::Env(Call::Falta) => 6,
        };
        if self.trick == 0 {
            self.log = self.log * 8 + code + 1;
        } else {
            self.late = self.late * 4 + code as u32;
        }
    }

    /// Settles an accepted envido between these scores.
    pub fn show(&mut self, mano: u8, pie: u8) {
        self.record(Act::Yes);
        let winner = (pie > mano) as u8;
        let shown = if winner == 1 { pie } else { NO_SCORE };
        self.envido = Envido::Accepted { winner, mano, pie: shown };
        self.settle(winner as usize, self.bets.accepted_points(self.falta()));
    }

    fn settle(&mut self, winner: usize, pot: u8) {
        self.envido_was_last = true;
        self.pot = pot;
        self.score[winner] = (self.score[winner] + pot).min(TARGET);
    }

    /// The envido points alone finished the match.
    pub fn match_over(&self) -> bool {
        self.score[0] >= TARGET || self.score[1] >= TARGET
    }

    /// Plays a card of this strength. Returns the winner if the hand ends.
    pub fn play(&mut self, strength: u8) -> Option<usize> {
        let me = self.to_act();
        let t = self.trick as usize;
        self.record(Act::Card(0));
        self.played[t][me] = strength;
        if self.played[t][1 - me] == NONE {
            return None;
        }
        if self.envido == Envido::Open {
            self.envido = Envido::Unused;
        }
        let winner = self.trick_winner(t);
        if t == 0 {
            self.first_bets = (self.stake, self.right);
        }
        self.trick += 1;
        self.leader = winner.unwrap_or(0) as u8;
        let results = [0, 1, 2].map(|t| self.trick_winner(t));
        crate::engine::hand_winner(&results[..self.trick as usize])
    }

    pub fn trick_winner(&self, t: usize) -> Option<usize> {
        let [m, p] = self.played[t];
        match m.cmp(&p) {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Mano's match equity if `winner` takes the hand now.
    pub fn payoff(&self, eq: &Equity, winner: usize) -> f32 {
        let mut s = self.score;
        s[winner] += self.stake;
        eq.after(s[0], s[1])
    }

    pub fn payoff_match_over(&self) -> f32 {
        (self.score[0] >= TARGET) as u8 as f32
    }
}

/// A short list of actions, kept off the heap.
#[derive(Clone, Copy, Debug)]
pub struct Acts {
    n: u8,
    a: [Act; 8],
}

impl Default for Acts {
    fn default() -> Self {
        Acts { n: 0, a: [Act::No; 8] }
    }
}

impl Acts {
    fn push(&mut self, a: Act) {
        self.a[self.n as usize] = a;
        self.n += 1;
    }
}

impl std::ops::Deref for Acts {
    type Target = [Act];
    fn deref(&self) -> &[Act] {
        &self.a[..self.n as usize]
    }
}

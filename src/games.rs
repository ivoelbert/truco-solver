//! Games that can be handed to the solver.
use crate::cards::{all_hands, disjoint, envido_score, full_deck, Card};
use crate::cfr::Game;
use crate::engine::{Action, Rules, State};
use crate::envido::{Bets, Call};

/// Real truco rules over any deck, usually a small one so it fits in memory.
/// The payoff is the point difference.
pub struct TrucoGame {
    pub rules: Rules,
    pub deck: Vec<Card>,
}

impl Game for TrucoGame {
    type State = State;
    type Action = Action;

    fn deals(&self) -> Vec<(State, f64)> {
        let hands = all_hands(&self.deck);
        let mut out = Vec::new();
        for a in &hands {
            for b in hands.iter().filter(|b| disjoint(a, b)) {
                out.push((State::new(self.rules.clone(), *a, *b), 1.0));
            }
        }
        let p = 1.0 / out.len() as f64;
        out.iter_mut().for_each(|d| d.1 = p);
        out
    }

    fn actions(&self, s: &State) -> Vec<Action> {
        s.legal_actions()
    }

    fn next(&self, s: &State, a: Action) -> State {
        let mut s = s.clone();
        s.apply(a);
        s
    }

    fn player(&self, s: &State) -> Option<usize> {
        (!s.is_over()).then(|| s.to_act())
    }

    fn utility(&self, s: &State) -> f64 {
        let [a, b] = s.points();
        a as f64 - b as f64
    }

    fn info_key(&self, s: &State) -> Vec<u8> {
        let p = s.to_act();
        let mut key = vec![p as u8];
        key.extend(s.hand(p).iter().map(|c| c.0));
        key.extend(s.public_events());
        key
    }
}

/// Envido on its own, over the full deck: no tricks and no truco. Players only
/// know their own envido score. Ignores what the cards are worth in the tricks.
pub struct EnvidoGame {
    pub rules: Rules,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EnvidoAction {
    Pass,
    Call(Call),
    Quiero,
    NoQuiero,
}

#[derive(Clone)]
pub struct EnvidoState {
    scores: [u8; 2],
    bets: Bets,
    to_act: usize,
    payoff: Option<f64>,
    history: Vec<u8>,
}

/// Probability of each pair of envido scores, `[mano][pie]`.
pub fn envido_joint() -> Vec<[f64; 34]> {
    let hands: Vec<(u64, usize)> = all_hands(&full_deck())
        .iter()
        .map(|h| {
            (
                h.iter().fold(0, |m, c| m | 1 << c.0),
                envido_score(h) as usize,
            )
        })
        .collect();
    let mut count = vec![[0u64; 34]; 34];
    for (ma, sa) in &hands {
        for (mb, sb) in &hands {
            count[*sa][*sb] += (ma & mb == 0) as u64;
        }
    }
    let total: u64 = count.iter().flatten().sum();
    count
        .iter()
        .map(|row| row.map(|c| c as f64 / total as f64))
        .collect()
}

impl EnvidoGame {
    /// Information set key for `player` holding `score` after `history`.
    pub fn key(player: usize, score: u8, history: &[EnvidoAction]) -> Vec<u8> {
        let mut key = vec![player as u8, score];
        key.extend(history.iter().map(|&a| Self::code(a)));
        key
    }

    fn code(a: EnvidoAction) -> u8 {
        match a {
            EnvidoAction::Pass => 0,
            EnvidoAction::Call(Call::Envido) => 1,
            EnvidoAction::Call(Call::Real) => 2,
            EnvidoAction::Call(Call::Falta) => 3,
            EnvidoAction::Quiero => 4,
            EnvidoAction::NoQuiero => 5,
        }
    }

    fn payoff(&self, winner: usize, points: u8) -> f64 {
        let capped = points.min(self.rules.target - self.rules.score[winner]) as f64;
        if winner == 0 {
            capped
        } else {
            -capped
        }
    }
}

impl Game for EnvidoGame {
    type State = EnvidoState;
    type Action = EnvidoAction;

    fn deals(&self) -> Vec<(EnvidoState, f64)> {
        let mut out = Vec::new();
        for (a, row) in envido_joint().iter().enumerate() {
            for (b, &p) in row.iter().enumerate().filter(|(_, &p)| p > 0.0) {
                let scores = [a as u8, b as u8];
                out.push((
                    EnvidoState {
                        scores,
                        bets: Bets::default(),
                        to_act: 0,
                        payoff: None,
                        history: vec![],
                    },
                    p,
                ));
            }
        }
        out
    }

    fn actions(&self, s: &EnvidoState) -> Vec<EnvidoAction> {
        let mut out = if s.bets.any() {
            vec![EnvidoAction::Quiero, EnvidoAction::NoQuiero]
        } else {
            vec![EnvidoAction::Pass]
        };
        out.extend(s.bets.legal().map(EnvidoAction::Call));
        out
    }

    fn next(&self, s: &EnvidoState, a: EnvidoAction) -> EnvidoState {
        let mut s = s.clone();
        let me = s.to_act;
        s.history.push(Self::code(a));
        s.to_act = 1 - me;
        match a {
            EnvidoAction::Pass => {
                if me == 1 {
                    s.payoff = Some(0.0);
                }
            }
            EnvidoAction::Call(c) => s.bets = s.bets.call(c),
            EnvidoAction::Quiero => {
                let winner = (s.scores[1] > s.scores[0]) as usize;
                s.payoff = Some(self.payoff(winner, s.bets.accepted_points(self.rules.falta())));
            }
            EnvidoAction::NoQuiero => s.payoff = Some(self.payoff(1 - me, s.bets.refused_points())),
        }
        s
    }

    fn player(&self, s: &EnvidoState) -> Option<usize> {
        s.payoff.is_none().then_some(s.to_act)
    }

    fn utility(&self, s: &EnvidoState) -> f64 {
        s.payoff.unwrap()
    }

    fn info_key(&self, s: &EnvidoState) -> Vec<u8> {
        let mut key = vec![s.to_act as u8, s.scores[s.to_act]];
        key.extend(&s.history);
        key
    }
}

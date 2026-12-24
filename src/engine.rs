//! Rules engine for one hand of 1v1 truco. Player 0 is always the mano.
//! See docs/RULES.md for the exact rules implemented.
use crate::cards::{envido_score, Card, Hand};
use crate::envido::{Bets, Call};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    Play(Card),
    Envido(Call),
    /// Truco, retruco or vale cuatro, depending on the current stake.
    Raise,
    Quiero,
    NoQuiero,
    /// Irse al mazo: give up the hand.
    Mazo,
}

#[derive(Clone, Debug)]
pub struct Rules {
    pub target: u8,
    /// Match score before the hand, `[mano, pie]`.
    pub score: [u8; 2],
    pub envido: bool,
    pub truco: bool,
    /// Price of folding while the opponent could still have called envido.
    pub early_mazo: u8,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            target: 30,
            score: [0, 0],
            envido: true,
            truco: true,
            early_mazo: 2,
        }
    }
}

impl Rules {
    /// What the leading player needs to finish the match.
    pub fn falta(&self) -> u8 {
        self.target - self.score[0].max(self.score[1])
    }
}

/// Publicly visible event codes, used to identify information sets.
/// Cards are 0..40, calls 40..47, declared envido scores 64 + score.
const EV_SON_BUENAS: u8 = 63;
const EV_SCORE: u8 = 64;

#[derive(Clone, Debug)]
pub struct State {
    rules: Rules,
    hands: [Hand; 2],
    /// Cards played by each player, in trick order.
    played: [Vec<Card>; 2],
    leader: usize,
    /// Winner of each finished trick, `None` for parda.
    tricks: Vec<Option<usize>>,
    bets: Bets,
    envido_caller: Option<usize>,
    envido_open: bool,
    /// Agreed stake of the hand: 1, 2, 3 or 4.
    stake: u8,
    raise_by: Option<usize>,
    /// Who may raise next; `None` means either player.
    raise_right: Option<usize>,
    points: [u8; 2],
    over: bool,
    events: Vec<u8>,
}

impl State {
    pub fn new(rules: Rules, mano: Hand, pie: Hand) -> Self {
        let envido_open = rules.envido;
        State {
            rules,
            hands: [mano, pie],
            played: [vec![], vec![]],
            leader: 0,
            tricks: vec![],
            bets: Bets::default(),
            envido_caller: None,
            envido_open,
            stake: 1,
            raise_by: None,
            raise_right: None,
            points: [0, 0],
            over: false,
            events: vec![],
        }
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Points won in this hand, `[mano, pie]`, capped at the match target.
    pub fn points(&self) -> [u8; 2] {
        self.points
    }

    pub fn stake(&self) -> u8 {
        self.stake
    }

    /// Everything both players have seen.
    pub fn public_events(&self) -> &[u8] {
        &self.events
    }

    pub fn hand(&self, player: usize) -> &Hand {
        &self.hands[player]
    }

    /// Whose turn it is to play a card, ignoring pending bets.
    fn turn(&self) -> usize {
        if self.played[0].len() == self.played[1].len() {
            self.leader
        } else {
            1 - self.leader
        }
    }

    pub fn to_act(&self) -> usize {
        match (self.envido_caller, self.raise_by) {
            (Some(c), _) | (None, Some(c)) => 1 - c,
            _ => self.turn(),
        }
    }

    fn can_open_envido(&self, player: usize) -> bool {
        self.envido_open && !self.bets.any() && self.played[player].is_empty()
    }

    pub fn legal_actions(&self) -> Vec<Action> {
        let mut out = Vec::new();
        if self.over {
            return out;
        }
        let me = self.to_act();
        if self.envido_caller.is_some() {
            out.extend([Action::Quiero, Action::NoQuiero]);
            out.extend(self.bets.legal().map(Action::Envido));
            return out;
        }
        if self.raise_by.is_some() {
            out.extend([Action::Quiero, Action::NoQuiero]);
            if self.stake < 3 {
                out.push(Action::Raise);
            }
        } else {
            for c in self.hands[me] {
                if !self.played[me].contains(&c) {
                    out.push(Action::Play(c));
                }
            }
            if self.rules.truco && self.stake < 4 && self.raise_right != Some(1 - me) {
                out.push(Action::Raise);
            }
            out.push(Action::Mazo);
        }
        if self.can_open_envido(me) {
            out.extend(self.bets.legal().map(Action::Envido));
        }
        out
    }

    pub fn apply(&mut self, action: Action) {
        debug_assert!(self.legal_actions().contains(&action), "illegal {action:?}");
        let me = self.to_act();
        self.events.push(match action {
            Action::Play(c) => c.0,
            Action::Envido(Call::Envido) => 40,
            Action::Envido(Call::Real) => 41,
            Action::Envido(Call::Falta) => 42,
            Action::Raise => 43,
            Action::Quiero => 44,
            Action::NoQuiero => 45,
            Action::Mazo => 46,
        });
        match action {
            Action::Envido(call) => {
                self.bets = self.bets.call(call);
                self.envido_caller = Some(me);
            }
            Action::Quiero if self.envido_caller.is_some() => {
                self.envido_caller = None;
                let scores = [envido_score(&self.hands[0]), envido_score(&self.hands[1])];
                // The mano declares first and wins ties.
                self.events.push(EV_SCORE + scores[0]);
                let winner = if scores[1] > scores[0] {
                    self.events.push(EV_SCORE + scores[1]);
                    1
                } else {
                    self.events.push(EV_SON_BUENAS);
                    0
                };
                self.award(winner, self.bets.accepted_points(self.rules.falta()));
            }
            Action::NoQuiero if self.envido_caller.is_some() => {
                self.envido_caller = None;
                self.award(1 - me, self.bets.refused_points());
            }
            Action::Raise => {
                // Raising a pending raise accepts it first.
                if self.raise_by.is_some() {
                    self.accept_raise();
                }
                self.raise_by = Some(me);
            }
            Action::Quiero => {
                self.accept_raise();
                self.raise_by = None;
                self.raise_right = Some(me);
            }
            Action::NoQuiero => self.finish(1 - me),
            Action::Mazo => {
                if self.can_open_envido(1 - me) {
                    self.stake = self.stake.max(self.rules.early_mazo);
                }
                self.finish(1 - me);
            }
            Action::Play(c) => self.play(me, c),
        }
    }

    fn accept_raise(&mut self) {
        self.stake += 1;
        self.envido_open = false;
    }

    fn play(&mut self, me: usize, card: Card) {
        self.played[me].push(card);
        let t = self.tricks.len();
        if self.played[1 - me].len() <= t {
            return;
        }
        self.envido_open = false;
        let s = [self.played[0][t].strength(), self.played[1][t].strength()];
        let winner = match s[0].cmp(&s[1]) {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        };
        self.tricks.push(winner);
        // After a parda the mano leads.
        self.leader = winner.unwrap_or(0);
        if let Some(w) = hand_winner(&self.tricks) {
            self.finish(w);
        }
    }

    fn award(&mut self, player: usize, points: u8) {
        let room = self.rules.target - self.rules.score[player] - self.points[player];
        self.points[player] += points.min(room);
        if points >= room {
            self.over = true;
        }
    }

    fn finish(&mut self, winner: usize) {
        self.award(winner, self.stake);
        self.over = true;
    }
}

/// Winner of the hand given the finished tricks, or `None` if undecided.
pub fn hand_winner(tricks: &[Option<usize>]) -> Option<usize> {
    match *tricks {
        [None, Some(w)] => Some(w),
        [Some(w), None] => Some(w),
        [Some(a), Some(b)] if a == b => Some(a),
        [Some(first), _, None] => Some(first),
        [_, _, Some(w)] => Some(w),
        [None, None, None] => Some(0),
        _ => None,
    }
}

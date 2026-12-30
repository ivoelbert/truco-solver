//! Answers "what should I do here?" for a hand in progress.
//!
//! Decisions before the envido is settled come from a file solved in advance. What
//! follows is solved on the spot, from the hands each player can still have: first the
//! rest of trick one if needed, then tricks two and three exactly.
use crate::cards::{disjoint, envido_score, Card, Hand};
use crate::classes::{Classes, Holding, NONE, STRENGTHS};
use crate::endgame::real::{RealEndgame, Seen};
use crate::endgame::{F, L};
use crate::envido::Call;
use crate::first_trick::{canonical, cost_from_byte, endgame_of, spot, Settings, Shared, Solver};
use crate::public::{Act, Envido, Equity, Public};
use crate::response::{split_equal, Table};
use crate::sweep;
use std::collections::HashMap;
use std::sync::Arc;

/// Something that happened in the hand, in order. Whose turn it was is implied.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Play(Card),
    Envido,
    Real,
    Falta,
    Truco,
    Quiero,
    NoQuiero,
    /// Scores declared after an accepted envido; `None` for "son buenas".
    Declare(u8, Option<u8>),
}

impl std::str::FromStr for Event {
    type Err = String;
    /// `3b`, `envido`, `real`, `falta`, `truco`, `quiero`, `no`, `27/buenas`, `27/30`.
    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "envido" => Event::Envido,
            "real" => Event::Real,
            "falta" => Event::Falta,
            "truco" | "retruco" | "vale4" => Event::Truco,
            "quiero" => Event::Quiero,
            "no" => Event::NoQuiero,
            _ => match s.split_once('/') {
                Some((m, p)) => {
                    let score = |x: &str| match x.parse() {
                        Ok(n @ (0..=7 | 20..=33)) => Ok(n),
                        _ => Err(format!("'{x}' is not an envido score")),
                    };
                    Event::Declare(score(m)?, if p == "buenas" { None } else { Some(score(p)?) })
                }
                None => Event::Play(s.parse()?),
            },
        })
    }
}

#[derive(Clone, Debug)]
pub struct Question {
    /// `[mano, pie]` before the hand.
    pub score: [u8; 2],
    /// 0 if I am the mano, 1 if I am the pie.
    pub me: usize,
    pub hand: Hand,
    pub events: Vec<Event>,
}

/// Decisions solved in advance for one score.
pub struct Book {
    nodes: HashMap<u64, (u8, [u16; 2], Vec<u8>)>,
    led: HashMap<u64, u8>,
    /// What hands are worth where the stored part ends, by player.
    doors: HashMap<[u8; 12], [Option<Door>; 2]>,
    step: f32,
    pub gap: f32,
}

/// What hands are worth, with hands as in `first_trick::Worth` but in the order of
/// `sweep::similar`.
struct Door {
    hands: (u8, u16, u16),
    steps: Vec<u16>,
}

impl Book {
    pub fn parse(b: &[u8]) -> Option<Book> {
        let mut at = 0;
        let mut take = |n: usize| {
            at += n;
            b.get(at - n..at)
        };
        if take(4)? != b"TRU2" {
            return None;
        }
        take(4)?;
        let gap = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let outcomes = u16::from_le_bytes(take(2)?.try_into().ok()?);
        take(9 * outcomes as usize)?;
        let count = u16::from_le_bytes(take(2)?.try_into().ok()?);
        let (mut nodes, mut led) = (HashMap::new(), HashMap::new());
        for _ in 0..count {
            let key = u64::from_le_bytes(take(8)?.try_into().ok()?);
            let head = take(2)?;
            let (actions, lead) = (head[0], head[1]);
            let r = take(4)?;
            let range = [u16::from_le_bytes([r[0], r[1]]), u16::from_le_bytes([r[2], r[3]])];
            let size = (2 * actions as usize - 1) * (range[1] - range[0]) as usize;
            nodes.insert(key, (actions, range, take(size)?.to_vec()));
            led.insert(key, lead);
        }
        let mut doors = HashMap::new();
        let step = f32::from_le_bytes(take(4)?.try_into().ok()?);
        for _ in 0..u16::from_le_bytes(take(2)?.try_into().ok()?) {
            let key = take(12)?.try_into().ok()?;
            let mut door = [None, None];
            for d in &mut door {
                if take(1)? == [0] {
                    continue;
                }
                let head = take(5)?;
                let [lo, hi] = [1, 3].map(|i| u16::from_le_bytes([head[i], head[i + 1]]));
                let mut steps = Vec::with_capacity(hi.checked_sub(lo)? as usize);
                let mut last = 0i32;
                for _ in lo..hi {
                    last = match take(1)?[0] as i8 {
                        i8::MIN => u16::from_le_bytes(take(2)?.try_into().ok()?) as i32,
                        d => last + d as i32,
                    };
                    steps.push(last as u16);
                }
                *d = Some(Door { hands: (head[0], lo, hi), steps });
            }
            doors.insert(key, door);
        }
        Some(Book { nodes, led, doors, step, gap })
    }

    fn knows(&self, p: &Public) -> bool {
        self.nodes.get(&p.early_key()).is_some_and(|n| n.0 as usize == p.actions().len())
    }

    /// A player's chance to win the match with each hand, where the stored part ends. The
    /// hands are those of `first_trick::Worth`.
    fn door(&self, c: &Classes, p: &Public, player: usize) -> Option<((u8, u16, u16), Vec<f32>)> {
        let door = self.doors.get(&sweep::door_key(&canonical(p)))?[player].as_ref()?;
        let mut values = vec![0.0; door.steps.len()];
        for (i, &x) in sweep::similar(c, door.hands).into_iter().zip(&door.steps) {
            values[i] = x as f32 * self.step;
        }
        Some((door.hands, values))
    }

    /// Fills in the strategy and returns whether it is known. With `cost`, fills in what
    /// each action loses against the best one instead.
    fn read(&self, c: &Classes, p: &Public, h: &Holding, cost: bool, out: &mut [f32; 8]) -> bool {
        out.fill(0.0);
        let key = p.early_key();
        let Some((actions, [lo, hi], bytes)) = self.nodes.get(&key) else { return false };
        let i = match self.led[&key] {
            NONE => h.class,
            led => c.with[led as usize].partition_point(|&(k, ..)| k < h.class) as u16,
        };
        if i < *lo || i >= *hi || *actions as usize != p.actions().len() {
            return false;
        }
        let (i, len, k) = ((i - lo) as usize, (hi - lo) as usize, *actions as usize);
        if cost {
            for a in 0..k {
                out[a] = cost_from_byte(bytes[(k - 1 + a) * len + i]);
            }
            return true;
        }
        let mut rest = 1.0;
        for a in 0..k - 1 {
            out[a] = bytes[a * len + i] as f32 / 63.0;
            rest -= out[a];
        }
        // Whatever rounding leaves over is not a real option.
        out[k - 1] = if rest < 0.02 { 0.0 } else { rest };
        let total: f32 = out.iter().sum();
        out.iter_mut().for_each(|o| *o /= total);
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Move {
    /// Any of these cards; they are worth the same.
    Card(Vec<Card>),
    Envido,
    Real,
    Falta,
    Truco,
    Quiero,
    NoQuiero,
}

impl std::fmt::Display for Move {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Move::Card(c) => {
                let c: Vec<String> = c.iter().map(|c| c.to_string()).collect();
                return write!(f, "play {}", c.join(" or "));
            }
            Move::Envido => "envido",
            Move::Real => "real envido",
            Move::Falta => "falta envido",
            Move::Truco => "truco",
            Move::Quiero => "quiero",
            Move::NoQuiero => "no quiero",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// How often to make each move, and the match equity it gives up against the best.
    Moves(Vec<(Move, f32, f32)>),
    /// The opponent acts next.
    TheirTurn,
    Over,
    /// Not covered by the solution.
    Unknown,
}

/// A question being worked on.
pub struct Session<'a> {
    shared: &'a Shared,
    equity: Arc<Equity>,
    book: &'a Book,
    question: Question,
    /// Chance of every real hand for each player, from what has been seen.
    weights: [Vec<f32>; 2],
    now: Public,
    /// Next event to replay.
    next: usize,
    held: Holding,
    /// Real cards left in my hand, by strength.
    cards: Vec<Card>,
    stage: Stage<'a>,
    effort: f32,
    /// Only for measuring: solve for both players, and keep track of who can really hold
    /// what when both follow the advice, without the doubt that goes into `weights`.
    observing: Option<[Vec<f32>; 2]>,
    /// Solve what comes next even while the opponent is thinking.
    ahead: bool,
    /// Expect the opponent's hands to be the likely ones, instead of being safe against any.
    trusting: bool,
    answer: Option<Answer>,
}

enum Stage<'a> {
    Replay,
    /// The rest of the first trick, solved from a point where the envido was settled or,
    /// for lines missing from the book, still open.
    Middle(Box<Solver<'a>>, bool),
    /// Tricks two and three, solved with the real cards.
    Late(Box<RealEndgame>),
}

const MIDDLE: u32 = 200;
const MIDDLE_OPEN: u32 = 60;
const LATE: u32 = 150;
/// Enough for a first impression.
const EARLY: u32 = 16;

impl<'a> Session<'a> {
    /// `effort` scales how long to solve for; 1 is the normal amount.
    pub fn new(
        shared: &'a Shared,
        equity: Arc<Equity>,
        book: &'a Book,
        question: Question,
        effort: f32,
    ) -> Result<Self, String> {
        let c = &shared.classes;
        let hand = question.hand;
        if hand[0] == hand[1] || hand[0] == hand[2] || hand[1] == hand[2] {
            return Err("You need three different cards.".into());
        }
        if question.score.iter().any(|&s| s > 29) {
            return Err("Scores go from 0 to 29.".into());
        }
        let session = Session {
            shared,
            equity,
            book,
            weights: [vec![1.0; c.hands.len()], vec![1.0; c.hands.len()]],
            now: Public::new(question.score),
            next: 0,
            held: Holding::new(c, c.class_of(&hand)),
            cards: by_strength(&hand),
            stage: Stage::Replay,
            effort,
            observing: None,
            ahead: false,
            trusting: false,
            answer: None,
            question,
        };
        if session.question.view()?.declare {
            return Err("After an accepted envido, add the scores that were declared.".into());
        }
        Ok(session)
    }
}

/// What the table looks like after some events.
#[derive(Clone, Debug)]
pub struct View {
    pub public: Public,
    /// Winner of the hand and of the match, once known.
    pub winner: Option<usize>,
    pub match_winner: Option<usize>,
    /// An envido was accepted and the scores are still to be declared.
    pub declare: bool,
    /// Calls the player to act may make, by the rules.
    pub calls: Vec<Event>,
}

impl Question {
    /// Goes through the events, checking that each was possible.
    pub fn view(&self) -> Result<View, String> {
        let q = self;
        let mut p = Public::new(q.score);
        let mut winner = None;
        let done = |p: &Public, winner: Option<usize>, declare: bool| {
            let mut s = p.score;
            if let Some(w) = winner {
                s[w] = (s[w] + p.stake).min(30);
            }
            let match_winner = (0..2).find(|&w| s[w] >= 30);
            let options =
                [Event::Envido, Event::Real, Event::Falta, Event::Truco, Event::Quiero, Event::NoQuiero];
            let calls = if declare || winner.is_some() || match_winner.is_some() {
                vec![]
            } else {
                options.into_iter().filter(|&e| possible(p, e)).collect()
            };
            View { public: Public { score: s, ..*p }, winner, match_winner, declare, calls }
        };
        let mut seen: Vec<Card> = vec![];
        let mut over = false;
        let mut events = q.events.iter().peekable();
        while let Some(e) = events.next() {
            if over {
                return Err("The hand is already over.".into());
            }
            let me = p.to_act();
            let who = if me == q.me { "you" } else { "your opponent" };
            let pending = matches!(p.envido, Envido::Pending(_));
            match *e {
                Event::Play(card) => {
                    if pending || p.raised_by != NONE {
                        return Err(format!("The call needs an answer before {who} can play a card."));
                    }
                    if seen.contains(&card) {
                        return Err(format!("{card} has already been played."));
                    }
                    if q.hand.contains(&card) != (me == q.me) {
                        return Err(if me == q.me {
                            format!("It is your turn, and {card} is not in your hand.")
                        } else {
                            format!("Your opponent cannot play {card}: you hold it.")
                        });
                    }
                    seen.push(card);
                    winner = p.play(card.strength());
                    over = winner.is_some();
                }
                Event::Declare(..) => return Err("Scores are only declared after an accepted envido.".into()),
                Event::Quiero if pending => {
                    let Some(Event::Declare(m, pie)) = events.next() else {
                        return Ok(done(&p, None, true));
                    };
                    let mine = envido_score(&q.hand);
                    let said = if q.me == 0 { Some(*m) } else { *pie };
                    if said.is_some_and(|s| s != mine) {
                        return Err(format!("Your envido is {mine}, not {}.", said.unwrap()));
                    }
                    if pie.is_some_and(|x| x <= *m) {
                        return Err("The pie only declares a score that beats the mano's.".into());
                    }
                    if q.me == 1 && pie.is_none() && mine > *m {
                        return Err(format!("Your {mine} beats {m}, so you would have declared it."));
                    }
                    p.show(*m, pie.unwrap_or(0));
                    over = p.match_over();
                }
                e => {
                    let allowed = possible(&p, e);
                    if !allowed {
                        return Err(format!("{} is not possible for {who} at that point.", name(e, &p)));
                    }
                    winner = p.call(as_act(e));
                    over = winner.is_some() || p.match_over();
                }
            }
        }
        Ok(done(&p, winner, false))
    }
}

impl Question {
    /// Whether someone raises after the first trick although the stake already lets them
    /// win the match. Perfect players never do, so normally the tree leaves it out.
    fn pointless_raise(&self) -> bool {
        let mut p = Public::new(self.score);
        let mut events = self.events.iter();
        while let Some(&e) = events.next() {
            match e {
                Event::Play(card) => {
                    p.play(card.strength());
                }
                Event::Quiero if matches!(p.envido, Envido::Pending(_)) => {
                    if let Some(&Event::Declare(m, pie)) = events.next() {
                        p.show(m, pie.unwrap_or(0));
                    }
                }
                e => {
                    let accepted = p.stake + (p.raised_by != NONE) as u8;
                    if e == Event::Truco && p.trick > 0 && p.need(p.to_act()) <= accepted {
                        return true;
                    }
                    p.call(as_act(e));
                }
            }
        }
        false
    }
}

impl<'a> Session<'a> {
    /// Works for a while. Returns progress from 0 to 1; at 1 the answer is ready.
    pub fn work(&mut self) -> f32 {
        if self.answer.is_some() {
            return 1.0;
        }
        match &mut self.stage {
            Stage::Replay => {
                if let Some(a) = self.replay() {
                    self.answer = Some(a);
                    return 1.0;
                }
                0.01
            }
            Stage::Middle(s, settled) => {
                let target = if *settled { MIDDLE } else { MIDDLE_OPEN };
                let target = (target as f32 * self.effort) as u32;
                if s.iterations < target {
                    s.run(2);
                    return 0.7 * (s.iterations as f32 / target as f32).min(1.0);
                }
                if let Some(a) = self.replay() {
                    self.answer = Some(a);
                    return 1.0;
                }
                0.7
            }
            Stage::Late(l) => {
                let target = (LATE as f32 * self.effort) as u32;
                if l.iterations < target {
                    l.run(5);
                    return 0.7 + 0.29 * (l.iterations as f32 / target as f32).min(1.0);
                }
                self.answer = self.replay();
                1.0
            }
        }
    }

    /// Carries on with what happened next, keeping what has been solved so far.
    pub fn follow(&mut self, events: &[Event]) {
        self.question.events.extend(events);
        self.answer = None;
    }

    /// Solves what comes next even when it is the opponent's turn.
    pub fn think_ahead(&mut self) {
        self.ahead = true;
    }

    /// Solves for the hands that the opponent is likely to have, for judging moves. Safe
    /// solving gives good strategies, but for a hand that a perfect player would not have
    /// here, the strategy and the costs of the moves can disagree.
    pub fn trust(&mut self) {
        self.trusting = true;
    }

    /// Moves on to a question that continues this one, if it does.
    pub fn go_on(&mut self, q: &Question) -> bool {
        let old = &self.question;
        let same = (old.score, old.me, old.hand) == (q.score, q.me, q.hand)
            && q.events.starts_with(&old.events)
            && old.pointless_raise() == q.pointless_raise();
        if same {
            self.question = q.clone();
            self.answer = None;
        }
        same
    }

    /// The answer so far, while the one asked about is still being solved.
    pub fn preview(&mut self) -> Option<Answer> {
        let iterations = match &self.stage {
            Stage::Replay => 0,
            Stage::Middle(s, _) => s.iterations,
            Stage::Late(l) => l.iterations,
        };
        let asked = self.next == self.question.events.len() && self.now.to_act() == self.question.me;
        (asked && iterations >= EARLY).then(|| self.advise())
    }

    /// Follows a hand for measuring instead of advising. Every decision can then be looked
    /// up with [`Strategy`](crate::response::Strategy).
    pub fn observe(&mut self) {
        self.observing = Some(self.weights.clone());
    }

    /// The table as it is now, and how likely each real hand is for a player.
    pub fn situation(&self, player: usize) -> (&Public, &[f32]) {
        (&self.now, &self.observing.as_ref().unwrap_or(&self.weights)[player])
    }

    pub fn answer(&self) -> Option<&Answer> {
        self.answer.as_ref()
    }

    /// Whether anything had to be solved for this question.
    pub fn solved_live(&self) -> bool {
        !matches!(self.stage, Stage::Replay)
    }

    /// Applies events until the end, or until something must be solved first.
    fn replay(&mut self) -> Option<Answer> {
        loop {
            let p = self.now;
            if p.match_over() {
                return Some(Answer::Over);
            }
            let settled = settled(&p);
            let last = self.next == self.question.events.len();
            let mine = p.to_act() == self.question.me;
            // Solve ahead only if some decision depends on it.
            let needed = !last || mine || self.ahead || self.observing.is_some();
            if needed && p.trick > 0 && !matches!(self.stage, Stage::Late(_)) {
                let late = self.late();
                self.stage = Stage::Late(Box::new(late));
                return None;
            }
            let solved = match self.stage {
                Stage::Middle(ref s, from) => from == settled && s.knows(&p),
                _ => !settled && self.book.knows(&p),
            };
            if needed && p.trick == 0 && !solved {
                self.stage = Stage::Middle(Box::new(self.middle()), settled);
                return None;
            }
            if last {
                return Some(if mine && self.observing.is_none() {
                    self.advise()
                } else {
                    Answer::TheirTurn
                });
            }
            let e = self.question.events[self.next];
            self.next += 1;
            self.condition(&p, e);
            let over = match e {
                Event::Play(card) => {
                    if mine {
                        let slot = self.cards.iter().position(|&c| c == card).unwrap();
                        self.cards.remove(slot);
                        // The first of equal cards stands for all of them.
                        let same = (0..3).find(|&i| self.held.cards[i] == card.strength()).unwrap();
                        self.held = self.held.without(same);
                    }
                    self.now.play(card.strength()).is_some()
                }
                Event::Quiero if matches!(p.envido, Envido::Pending(_)) => {
                    let Event::Declare(m, pie) = self.question.events[self.next] else { unreachable!() };
                    self.next += 1;
                    self.now.show(m, pie.unwrap_or(0));
                    let hands = &self.shared.classes.hands;
                    for [mano, other] in [&mut self.weights].into_iter().chain(&mut self.observing) {
                        for (i, (h, _)) in hands.iter().enumerate() {
                            let s = envido_score(h);
                            if s != m {
                                mano[i] = 0.0;
                            }
                            if pie.map_or(s > m, |x| s != x) {
                                other[i] = 0.0;
                            }
                        }
                    }
                    false
                }
                e => self.now.call(as_act(e)).is_some(),
            };
            if over {
                return Some(Answer::Over);
            }
        }
    }

    /// Strategy of any hand at a situation, over real cards and then calls; false if it
    /// was never solved. `cards` are the ones left, by strength.
    fn strategy(&self, p: &Public, h: &Holding, cards: &[Card], table: &Table, out: &mut [f32; 8]) -> bool {
        match &self.stage {
            Stage::Late(l) if p.trick > 0 => return l.strategy(&spot(p), &seen(p, table), cards, out),
            Stage::Middle(s, from) if p.trick == 0 && *from == settled(p) => s.strategy(p, h, out),
            _ => {
                if !self.book.read(&self.shared.classes, p, h, false, out) {
                    return false;
                }
            }
        }
        split_equal(p, h, out);
        true
    }

    /// Updates what the player to act can hold, given what they did.
    fn condition(&mut self, p: &Public, e: Event) {
        let me = p.to_act();
        let shared = self.shared;
        let c = &shared.classes;
        let acts = p.actions();
        let table = self.table(self.next - 1);
        let played = |q: usize| table.iter().filter_map(move |t| t[q]);
        let mut chance = vec![0.0f32; c.hands.len()];
        let mut known = true;
        let mut cache: HashMap<u16, Option<[f32; 8]>> = HashMap::new();
        for (i, (h, k)) in c.hands.iter().enumerate() {
            if self.weights[me][i] == 0.0 {
                continue;
            }
            let possible = match e {
                Event::Play(card) => h.contains(&card) && !played(me).any(|x| x == card),
                _ => true,
            };
            if !possible || p.trick > 0 && played(1 - me).any(|x| h.contains(&x)) {
                self.weights[me][i] = 0.0;
                continue;
            }
            if !known {
                continue;
            }
            let mut held = Holding::new(c, *k as usize);
            let mut cards = by_strength(h);
            for x in played(me) {
                let slot = cards.iter().position(|&y| y == x).unwrap();
                cards.remove(slot);
                held = held.without(slot);
            }
            let find = || {
                let mut out = [0.0; 8];
                self.strategy(p, &held, &cards, &table, &mut out).then_some(out)
            };
            // Suits play no part in the first trick.
            let s = if p.trick == 0 { *cache.entry(*k).or_insert_with(find) } else { find() };
            let Some(s) = s else {
                known = false;
                continue;
            };
            chance[i] = match e {
                Event::Play(card) => s[cards.iter().position(|&x| x == card).unwrap()],
                e => acts.iter().position(|&a| a == as_act(e)).map_or(0.0, |a| s[a]),
            };
        }
        if !known {
            return;
        }
        if let Some(exact) = &mut self.observing {
            exact[me].iter_mut().zip(&chance).for_each(|(w, c)| *w *= c);
        }
        // Nobody plays perfectly, so never rule a hand out completely. If the move is one
        // that a perfect player never makes, it says nothing about the hand. More doubt
        // than this would cost something against players who are close to perfect.
        let w = &mut self.weights[me];
        let total: f32 = w.iter().sum();
        let usual = w.iter().zip(&chance).map(|(w, c)| w * c).sum::<f32>() / total;
        let floor = 0.003 * usual + 1e-5;
        w.iter_mut().zip(&chance).for_each(|(w, c)| *w *= c + floor);
        let top = w.iter().copied().fold(0.0, f32::max);
        w.iter_mut().for_each(|w| *w /= top);
    }

    /// The real cards on the table after this many events.
    fn table(&self, events: usize) -> Table {
        let mut p = Public::new(self.question.score);
        let mut out = Table::default();
        let mut events = self.question.events[..events].iter();
        while let Some(&e) = events.next() {
            match e {
                Event::Play(card) => {
                    out[p.trick as usize][p.to_act()] = Some(card);
                    p.play(card.strength());
                }
                Event::Quiero if matches!(p.envido, Envido::Pending(_)) => {
                    if let Some(&Event::Declare(m, pie)) = events.next() {
                        p.show(m, pie.unwrap_or(0));
                    }
                }
                e => {
                    p.call(as_act(e));
                }
            }
        }
        out
    }

    fn center(&self) -> f32 {
        let p = &self.now;
        (p.payoff(&self.equity, 0) + p.payoff(&self.equity, 1)) / 2.0
    }

    /// The hands to expect from each player. Without knowing what the opponent's hands were
    /// `worth`, be ready for unlikely ones too.
    fn ranges(&self, worth: bool) -> [Vec<f32>; 2] {
        let mut out = self.weights.clone();
        if !worth {
            let w = &mut out[1 - self.question.me];
            let some = w.iter().filter(|w| **w > 0.0).count() as f32;
            let extra = 0.1 * w.iter().sum::<f32>() / some;
            w.iter_mut().filter(|w| **w > 0.0).for_each(|w| *w += extra);
        }
        out
    }

    fn middle(&self) -> Solver<'a> {
        let c = &self.shared.classes;
        let opponent = 1 - self.question.me;
        let door = self.book.door(c, &self.now, opponent).filter(|_| !self.trusting);
        let weights = self.ranges(door.is_some());
        let by_class = [0, 1].map(|q| {
            let mut w = vec![0.0; c.len()];
            c.hands.iter().zip(&weights[q]).for_each(|((_, k), x)| w[*k as usize] += x);
            w
        });
        let weights = [&by_class[0][..], &by_class[1][..]];
        let mut out =
            Solver::from_middle(self.shared, self.equity.clone(), &self.now, weights, Settings::live());
        if let Some(((led, lo, _), values)) = door {
            out.protect(opponent, |k| {
                let i = if led == NONE {
                    k as usize
                } else {
                    c.with[led as usize].partition_point(|&(x, ..)| x < k)
                };
                values[i - lo as usize]
            });
        }
        out
    }

    fn late(&mut self) -> RealEndgame {
        let opponent = 1 - self.question.me;
        // What the opponent's cards were worth when the first trick ended.
        let worth = match &mut self.stage {
            Stage::Middle(s, _) => s.endgame_worth(&self.now, opponent),
            _ => self.book.door(&self.shared.classes, &self.now, opponent).map(|(_, values)| values),
        };
        let worth = worth.filter(|_| !self.trusting);
        let c = &self.shared.classes;
        let p = &self.now;
        let leader = p.leader as usize;
        let first = self.table(self.next)[0].map(|x| x.expect("the first trick is over"));
        let weights = self.ranges(worth.is_some());
        let hands = [L, F].map(|side| {
            let player = if side == L { leader } else { 1 - leader };
            let (own, other) = (first[player], first[1 - player]);
            let known = c.hands.iter().zip(&weights[player]);
            known
                .filter(|((h, _), &w)| w > 0.0 && h.contains(&own) && !h.contains(&other))
                .map(|((h, _), &w)| {
                    let mut rest = h.iter().copied().filter(|&x| x != own);
                    ([0; 2].map(|_| rest.next().unwrap()), w)
                })
                .collect()
        });
        let (mut shape, pay) = endgame_of(p, &self.equity, self.center());
        if self.question.pointless_raise() {
            shape.max_raise = [3, 3];
        }
        let mut out = RealEndgame::new(shape, pay, hands);
        if let Some(worth) = worth {
            let center = if opponent == 0 { self.center() } else { 1.0 - self.center() };
            out.protect((opponent != leader) as usize, |pair| {
                worth[c.pair(pair[0].strength(), pair[1].strength()).unwrap()] - center
            });
        }
        out
    }

    /// Match equity each action gives up against the best one.
    fn costs(&mut self) -> [f32; 8] {
        let p = self.now;
        let c = &self.shared.classes;
        let mut out = [0.0; 8];
        let table = self.table(self.next);
        let values = match &mut self.stage {
            Stage::Late(l) if p.trick > 0 => {
                l.action_values(&spot(&p), &seen(&p, &table), &self.cards).unwrap_or_default()
            }
            Stage::Middle(s, from) if *from == settled(&p) => {
                s.action_values(&p, &self.held).unwrap_or_default()
            }
            _ => {
                self.book.read(c, &p, &self.held, true, &mut out);
                return out;
            }
        };
        let ok = |a: usize| self.choice(p.actions()[a]);
        let known = values.iter().take(p.actions().len());
        let best = known.enumerate().filter(|(a, _)| ok(*a)).map(|(_, v)| *v).fold(f32::MIN, f32::max);
        values.iter().zip(&mut out).for_each(|(v, o)| *o = best - v);
        out
    }

    /// Whether an action is a real choice. Suits play no part in the first trick, so equal
    /// cards are the same choice there.
    fn choice(&self, a: Act) -> bool {
        !matches!(a, Act::Card(s) if self.now.trick == 0 && !self.held.distinct(s as usize))
    }

    fn advise(&mut self) -> Answer {
        let p = &self.now.clone();
        let mut s = [0.0; 8];
        if !self.strategy(p, &self.held, &self.cards, &self.table(self.next), &mut s) {
            return Answer::Unknown;
        }
        let acts = p.actions();
        let costs = self.costs();
        // Drop raises that are only there because somebody made a pointless one. They
        // are no better than the best move, so give their share to that.
        let total: f32 = s[..acts.len()].iter().sum();
        let ok = |a: &usize| self.choice(acts[*a]);
        let best = (0..acts.len()).filter(ok).min_by(|&a, &b| costs[a].total_cmp(&costs[b])).unwrap();
        s[best] += (1.0 - total).max(0.0);
        let mut out: Vec<(Move, f32, f32)> = vec![];
        for ((a, mut x), cost) in acts.iter().zip(s).zip(costs) {
            let m = match *a {
                Act::Card(slot) => {
                    if !self.choice(*a) {
                        continue;
                    }
                    let card = self.cards[slot as usize];
                    let same =
                        |c: &Card| if p.trick == 0 { c.strength() == card.strength() } else { *c == card };
                    let cards: Vec<Card> = self.cards.iter().copied().filter(same).collect();
                    x *= cards.len() as f32;
                    Move::Card(cards)
                }
                Act::Raise => Move::Truco,
                Act::Yes => Move::Quiero,
                Act::No => Move::NoQuiero,
                Act::Env(Call::Envido) => Move::Envido,
                Act::Env(Call::Real) => Move::Real,
                Act::Env(Call::Falta) => Move::Falta,
            };
            out.push((m, x, cost));
        }
        Answer::Moves(out)
    }

    /// Chance that the opponent still holds each strength, and their average envido.
    pub fn opponent(&self) -> ([f32; STRENGTHS], f32) {
        let c = &self.shared.classes;
        let other = 1 - self.question.me;
        let gone: Vec<Card> = self
            .question
            .events
            .iter()
            .filter_map(|e| if let Event::Play(c) = e { Some(*c) } else { None })
            .collect();
        let (mut out, mut total, mut envido) = ([0.0; STRENGTHS], 0.0, 0.0);
        for ((h, _), &w) in c.hands.iter().zip(&self.weights[other]) {
            if w == 0.0 || !disjoint(h, &self.question.hand) {
                continue;
            }
            total += w;
            envido += w * envido_score(h) as f32;
            let mut mask = 0u32;
            h.iter().filter(|c| !gone.contains(c)).for_each(|c| mask |= 1 << c.strength());
            (0..STRENGTHS).filter(|s| mask >> s & 1 == 1).for_each(|s| out[s] += w);
        }
        (out.map(|x| x / total), envido / total)
    }
}

impl crate::response::Strategy for Session<'_> {
    fn strategy(&self, _: &Public, _: &Holding, _: &mut [f32; 8]) {
        unreachable!("the advice depends on suits");
    }

    fn with_suits(&self, p: &Public, h: &Holding, cards: &[Card], table: &Table, out: &mut [f32; 8]) {
        Session::strategy(self, p, h, cards, table, out);
    }
}

/// Cards by increasing strength.
fn by_strength(h: &Hand) -> Vec<Card> {
    let mut out = h.to_vec();
    out.sort_by_key(|c| c.strength());
    out
}

/// What the endgame solver needs to know about the table.
pub fn seen(p: &Public, table: &Table) -> Seen {
    let l = p.trick_winner(0).unwrap_or(0);
    Seen { second: [table[1][l], table[1][1 - l]], third: table[2][p.leader as usize] }
}

/// Whether the rules let the player to act make this call.
fn possible(p: &Public, e: Event) -> bool {
    let me = p.to_act();
    let pending = matches!(p.envido, Envido::Pending(_));
    match as_act(e) {
        Act::Yes | Act::No => pending || p.raised_by != NONE,
        Act::Raise if pending => false,
        Act::Raise if p.raised_by != NONE => p.stake < 3,
        Act::Raise => p.stake < 4 && p.right != 1 - me as u8,
        Act::Env(c) if pending => p.bets.can(c),
        Act::Env(_) => p.envido == Envido::Open && p.cards_played(me) == 0,
        Act::Card(_) => unreachable!(),
    }
}

fn as_act(e: Event) -> Act {
    match e {
        Event::Envido => Act::Env(Call::Envido),
        Event::Real => Act::Env(Call::Real),
        Event::Falta => Act::Env(Call::Falta),
        Event::Truco => Act::Raise,
        Event::Quiero => Act::Yes,
        Event::NoQuiero => Act::No,
        Event::Play(_) | Event::Declare(..) => unreachable!(),
    }
}

fn name(e: Event, p: &Public) -> &'static str {
    match e {
        Event::Envido => "Envido",
        Event::Real => "Real envido",
        Event::Falta => "Falta envido",
        Event::Truco => ["Truco", "Truco", "Retruco", "Vale cuatro"]
            [((p.stake + (p.raised_by != NONE) as u8) as usize).min(3)],
        Event::Quiero => "Quiero",
        Event::NoQuiero => "No quiero",
        _ => "That",
    }
}

fn settled(p: &Public) -> bool {
    !matches!(p.envido, Envido::Open | Envido::Pending(_))
}

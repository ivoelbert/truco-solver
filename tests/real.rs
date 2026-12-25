//! Tricks two and three with real cards, against the independent checker.
use truco_solver::advisor::seen;
use truco_solver::cards::{Card, Hand};
use truco_solver::classes::{Classes, Holding};
use truco_solver::endgame::real::RealEndgame;
use truco_solver::endgame::{F, L};
use truco_solver::first_trick::{endgame_of, spot};
use truco_solver::public::{Equity, Public};
use truco_solver::response::{Responder, Strategy, Table};

struct Late(RealEndgame);

impl Strategy for Late {
    fn strategy(&self, _: &Public, _: &Holding, _: &mut [f32; 8]) {
        unreachable!()
    }

    fn with_suits(&self, p: &Public, _: &Holding, cards: &[Card], table: &Table, out: &mut [f32; 8]) {
        self.0.strategy(&spot(p), &seen(p, table), cards, out);
    }
}

/// Plays `first` as the first trick and checks the rest of the hand from both seats.
fn check(first: [&str; 2], hands: [[&str; 3]; 2], limit: f64) {
    let classes = Classes::new();
    let equity = Equity::default();
    let first = first.map(|c| c.parse::<Card>().unwrap());
    let mut p = Public::new([14, 17]);
    first.iter().for_each(|c| assert!(p.play(c.strength()).is_none()));
    // The mano only gets here with hands of some suits, so that suits matter.
    let weight = |q: usize, h: &Hand| {
        let fits = h.contains(&first[q]) && !h.contains(&first[1 - q]);
        (fits && (q == 1 || h.iter().any(|c| c.suit() == 0))) as u8 as f32
    };
    let weights = [0, 1].map(|q| classes.hands.iter().map(|(h, _)| weight(q, h)).collect::<Vec<_>>());
    let leader = p.leader as usize;
    let pairs = [L, F].map(|side| {
        let q = if side == L { leader } else { 1 - leader };
        let known = classes.hands.iter().zip(&weights[q]).filter(|x| *x.1 > 0.0);
        known
            .map(|((h, _), &w)| {
                let rest: Vec<Card> = h.iter().copied().filter(|c| *c != first[q]).collect();
                ([rest[0], rest[1]], w)
            })
            .collect()
    });
    let (shape, pay) = endgame_of(&p, &equity, 0.5, false);
    let mut solved = Late(RealEndgame::new(shape, pay, pairs));
    solved.0.run(200);
    let own = solved.0.quality().1;
    let r = Responder {
        classes: &classes,
        equity: &equity,
        strategy: &solved,
        suits: true,
        first_trick_only: false,
    };
    let point = (p.payoff(&equity, 0) - p.payoff(&equity, 1)) as f64 / 2.0;
    for me in 0..2 {
        let hand = hands[me].map(|c| c.parse().unwrap());
        let v = r.from(&p, me, &hand, [&first[..1], &first[1..]], &weights[1 - me]);
        let gain = (v.best - v.own) / point;
        println!("{first:?} seat {me}: worth {:.4}, gain {gain:.4} points, solver says {own}", v.own);
        assert!(gain < limit, "a perfect opponent gains {gain} points");
    }
}

#[test]
fn hard_to_beat_with_real_cards() {
    check(["6e", "3b"], [["6e", "1e", "2c"], ["3b", "7o", "4c"]], 0.03);
    check(["3e", "3b"], [["3e", "7b", "12c"], ["3b", "2o", "2c"]], 0.03);
    check(["12o", "5e"], [["12o", "3e", "3c"], ["5e", "1b", "10o"]], 0.03);
}

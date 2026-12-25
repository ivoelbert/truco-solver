//! Checks the advice for tricks two and three, which is solved on the spot, on real cards.
//!
//!     cargo run --release --example live -- data 12-15 200
//!
//! Plays the first trick of random hands by the advice. Then one player goes on following
//! it, while the other knows exactly how and answers as well as possible.
use std::sync::Arc;
use truco_solver::advisor::{Answer, Book, Event, Move, Question, Session};
use truco_solver::cards::{disjoint, envido_score, Card};
use truco_solver::first_trick::Shared;
use truco_solver::public::Public;
use truco_solver::response::Responder;
use truco_solver::sweep;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&args[0]);
    let (m, p) = args[1].split_once('-').unwrap();
    let score = [m.parse().unwrap(), p.parse().unwrap()];
    let wanted: usize = args[2].parse().unwrap();
    let effort: f32 = args.get(3).map_or(1.0, |x| x.parse().unwrap());
    let mut rng: u64 = args.get(4).map_or(1, |x| x.parse().unwrap());
    let mut random = move || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (rng >> 33) as usize
    };
    let shared = Shared::new();
    let hands = &shared.classes.hands;
    let equity = Arc::new(sweep::load_equity(dir).unwrap());
    let book = Book::parse(&std::fs::read(sweep::file(dir, score)).unwrap()).unwrap();
    let start = Public::new(score);
    let point = ((start.payoff(&equity, 0) - start.payoff(&equity, 1)) / 2.0) as f64;
    let (mut gains, mut dealt) = (vec![], 0);
    while dealt < wanted {
        let deal = [0; 2].map(|_: i32| hands[random() % hands.len()].0);
        if !disjoint(&deal[0], &deal[1]) {
            continue;
        }
        dealt += 1;
        let session = |me: usize| {
            let q = Question { score, me, hand: deal[me], events: vec![] };
            Session::new(&shared, equity.clone(), &book, q, effort).unwrap()
        };
        // Each player's own advice, and a neutral record of who can hold what.
        let mut seats = [session(0), session(1)];
        let mut truth = session(0);
        truth.trust_completely();
        let mut events: Vec<Event> = vec![];
        let over = loop {
            let v = Question { score, me: 0, hand: deal[0], events: events.clone() }.view().unwrap();
            if v.winner.or(v.match_winner).is_some() {
                break true;
            }
            if v.public.trick > 0 {
                break false;
            }
            let s = &mut seats[v.public.to_act()];
            while s.work() < 1.0 {}
            let Some(Answer::Moves(moves)) = s.answer() else { panic!("{events:?}") };
            let mut x = (random() % 1_000_000) as f32 / 1e6;
            let pick = moves.iter().find(|m| {
                x -= m.1;
                x < 0.0
            });
            let mut next = vec![match &pick.unwrap_or(&moves[0]).0 {
                Move::Card(c) => Event::Play(c[random() % c.len()]),
                Move::Envido => Event::Envido,
                Move::Real => Event::Real,
                Move::Falta => Event::Falta,
                Move::Truco => Event::Truco,
                Move::Quiero => Event::Quiero,
                Move::NoQuiero => Event::NoQuiero,
            }];
            events.extend(&next);
            if (Question { score, me: 0, hand: deal[0], events: events.clone() }).view().unwrap().declare {
                let [m, p] = deal.map(|h| envido_score(&h));
                next.push(Event::Declare(m, (p > m).then_some(p)));
                events.push(next[1]);
            }
            seats.iter_mut().chain([&mut truth]).for_each(|s| s.follow(&next));
        };
        if over {
            gains.push(0.0);
            continue;
        }
        let me = dealt % 2;
        for s in seats.iter_mut().chain([&mut truth]) {
            while s.work() < 1.0 {}
        }
        let adviser = &mut seats[1 - me];
        adviser.solve_endgame();
        let cards: Vec<Card> =
            events.iter().filter_map(|e| if let Event::Play(c) = e { Some(*c) } else { None }).collect();
        let (now, theirs) = truth.situation(1 - me);
        let r = Responder {
            classes: &shared.classes,
            equity: &equity,
            strategy: &*adviser,
            suits: true,
            first_trick_only: false,
        };
        let v = r.from(now, me, &deal[me], [&cards[..1], &cards[1..]], theirs);
        gains.push((v.best - v.own) / point);
        if dealt % 10 == 0 {
            eprintln!("{dealt}: {:.4}", gains.iter().sum::<f64>() / gains.len() as f64);
        }
    }
    let n = gains.len() as f64;
    let mean = gains.iter().sum::<f64>() / n;
    let error = (gains.iter().map(|g| (g - mean).powi(2)).sum::<f64>()).sqrt() / n;
    let worst = gains.iter().fold(0.0f64, |a, &b| a.max(b));
    println!("{}: a perfect opponent gains {mean:.4} ± {error:.4} points per hand after the first trick; most in one hand {worst:.2}", args[1]);
}

//! Checks the advice for tricks two and three, which is solved on the spot, on real cards.
//!
//!     cargo run --release --example live -- data 12-15 200
//!
//! Plays the first trick of random hands by the advice. Then one player goes on following
//! it, while the other knows exactly how and answers as well as possible.
use std::sync::Arc;
use truco_solver::advisor::{Answer, Book, Event, Question, Session};
use truco_solver::cards::{disjoint, envido_score, Card};
use truco_solver::classes::Holding;
use truco_solver::envido::Call;
use truco_solver::first_trick::Shared;
use truco_solver::public::{Act, Envido, Public};
use truco_solver::response::{Responder, Strategy};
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
        // Each player follows their own advice.
        let mut tables = [0, 1].map(|me| {
            let q = Question { score, me, hand: deal[me], events: vec![] };
            let mut table = Session::new(&shared, equity.clone(), &book, q, effort).unwrap();
            table.observe();
            table
        });
        let mut played: [Vec<Card>; 2] = Default::default();
        let now = loop {
            for table in &mut tables {
                while table.work() < 1.0 {}
            }
            let now = *tables[0].situation(0).0;
            if now.trick > 0 || tables[0].answer() == Some(&Answer::Over) {
                break now;
            }
            let who = now.to_act();
            let mut held = Holding::new(&shared.classes, shared.classes.class_of(&deal[who]));
            let mut cards = deal[who].to_vec();
            cards.sort_by_key(|c| c.strength());
            for x in &played[who] {
                let slot = cards.iter().position(|y| y == x).unwrap();
                cards.remove(slot);
                held = held.without(slot);
            }
            let mut s = [0.0; 8];
            tables[who].with_suits(&now, &held, &cards, &Default::default(), &mut s);
            let acts = now.actions();
            let mut x = s.iter().sum::<f32>() * (random() % 1_000_000) as f32 / 1e6;
            let mut options = (0..acts.len()).filter(|&a| s[a] > 0.0);
            let first = options.clone().next();
            let pick = options.find(|&a| {
                x -= s[a];
                x < 0.0
            });
            let mut next = vec![match acts[pick.or(first).unwrap()] {
                Act::Card(slot) => {
                    played[who].push(cards[slot as usize]);
                    Event::Play(cards[slot as usize])
                }
                Act::Env(Call::Envido) => Event::Envido,
                Act::Env(Call::Real) => Event::Real,
                Act::Env(Call::Falta) => Event::Falta,
                Act::Raise => Event::Truco,
                Act::Yes => Event::Quiero,
                Act::No => Event::NoQuiero,
            }];
            if next[0] == Event::Quiero && matches!(now.envido, Envido::Pending(_)) {
                let [m, p] = deal.map(|h| envido_score(&h));
                next.push(Event::Declare(m, (p > m).then_some(p)));
            }
            tables.iter_mut().for_each(|t| t.follow(&next));
        };
        let mut gain = 0.0;
        if now.trick > 0 {
            // Either player could be the perfect one.
            for (me, hand) in deal.iter().enumerate() {
                let adviser = &tables[1 - me];
                let r = Responder {
                    classes: &shared.classes,
                    equity: &equity,
                    strategy: adviser,
                    suits: true,
                    first_trick_only: false,
                };
                let theirs = adviser.situation(1 - me).1;
                let v = r.from(&now, me, hand, [&played[0], &played[1]], theirs);
                gain += (v.best - v.own) / point / 2.0;
            }
        }
        gains.push(gain);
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

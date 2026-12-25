//! Asks the advisor about random lines of play at every solved score.
//!
//!     cargo run --release --example fuzz -- data 500
use std::sync::Arc;
use truco_solver::advisor::{Answer, Book, Event, Question, Session};
use truco_solver::cards::{envido_score, full_deck, Card};
use truco_solver::first_trick::Shared;
use truco_solver::sweep;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::Path::new(&args[0]);
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(dir).unwrap());
    let mut rng = args.get(2).map_or(1u64, |s| s.parse().unwrap());
    let mut random = |n: usize| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (rng >> 33) as usize % n
    };
    let (mut hands, mut asked, mut odd, mut slowest) = (0, 0, 0, 0.0f64);
    let wanted: usize = args[1].parse().unwrap();
    while hands < wanted {
        let score = [random(30) as u8, random(30) as u8];
        let Ok(bytes) = std::fs::read(sweep::file(dir, score)) else { continue };
        let book = Book::parse(&bytes).expect("a readable file");
        hands += 1;
        let mut deck = full_deck();
        for i in 0..6 {
            deck.swap(i, i + random(40 - i));
        }
        let dealt = [0, 3].map(|i| [deck[i], deck[i + 1], deck[i + 2]]);
        let me = random(2);
        let mut q = Question { score, me, hand: dealt[me], events: vec![] };
        loop {
            let v = q.view().unwrap();
            if v.winner.or(v.match_winner).is_some() {
                break;
            }
            if v.declare {
                let [m, p] = dealt.map(|h| envido_score(&h));
                q.events.push(Event::Declare(m, (p > m).then_some(p)));
                continue;
            }
            let turn = v.public.to_act();
            if turn == me {
                asked += 1;
                if std::env::var("SHOW").is_ok() {
                    eprintln!("{q:?}");
                }
                let start = std::time::Instant::now();
                let mut s = Session::new(&shared, equity.clone(), &book, q.clone(), 0.05).unwrap();
                while s.work() < 1.0 {}
                let took = start.elapsed().as_secs_f64();
                if took > slowest.max(3.0) {
                    println!("{took:.0} s: {q:?}");
                }
                slowest = slowest.max(took);
                let fine = match s.answer().unwrap() {
                    Answer::Moves(m) => {
                        (m.iter().map(|m| m.1).sum::<f32>() - 1.0).abs() < 1e-3
                            && m.iter().all(|m| m.1 >= 0.0 && m.2 >= 0.0)
                    }
                    _ => false,
                };
                if !fine {
                    odd += 1;
                    println!("{q:?}: {:?}", s.answer());
                }
            }
            let played = |c: &Card| q.events.contains(&Event::Play(*c));
            let mut options = v.calls.clone();
            if !v.calls.contains(&Event::Quiero) {
                options.extend(dealt[turn].iter().filter(|c| !played(c)).map(|c| Event::Play(*c)));
            }
            q.events.push(options[random(options.len())]);
        }
    }
    println!("{hands} hands, {asked} questions, {odd} bad answers, slowest {slowest:.1} s");
}

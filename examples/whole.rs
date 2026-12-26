//! What a perfect opponent gains over a whole hand when it is solved the way the advisor
//! does it: in advance until the envido is settled, and on the spot from there on.
//!
//!     cargo run --release --example whole -- data 28-28 60 200 600
//!
//! Solves the score for 60 seconds, then every situation where the envido was settled with
//! 200 iterations each, stopping after 600 seconds. Early in a match that is not enough for
//! all of them, and the rest keep the first solution.
use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
use truco_solver::sweep;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, score, seconds, iterations, limit] = &args[..] else { panic!("see the top of this file") };
    let (m, p) = score.split_once('-').unwrap();
    let score = [m.parse().unwrap(), p.parse().unwrap()];
    let seconds: f64 = seconds.parse().unwrap();
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(dir.as_ref()).unwrap());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let settings = Settings { threads, ..Settings::default() };
    let mut s = Solver::new(&shared, equity, score, settings, Memory::default());
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < seconds {
        s.run(5);
    }
    let whole = s.whole_gap(iterations.parse().unwrap(), limit.parse().unwrap());
    let point = s.point() as f64;
    println!(
        "{}: a perfect opponent gains {:.4} points per hand; {:.4} without solving on the spot ({} of {} situations)",
        args[1],
        whole.after / point,
        whole.before / point,
        whole.solved,
        whole.of
    );
}

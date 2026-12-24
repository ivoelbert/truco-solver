use std::time::Instant;
use truco_solver::{blueprint::*, public::*, response::*};
fn main() {
    let a: Vec<u64> = std::env::args().skip(1).map(|x| x.parse().unwrap()).collect();
    let (score, rounds, passes, hands) = ([a[0] as u8, a[1] as u8], a[2], a[3], a[4] as usize);
    let env = |k: &str, d: f64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let t = Tables::new();
    let eq = Equity::default();
    let mut b = Blueprint::new(&t, &eq);
    b.alpha = env("ALPHA", 1.0);
    b.gamma = env("GAMMA", 1.0);
    b.floor = env("FLOOR", f64::NEG_INFINITY) as f32;
    let suits = env("SUITS", 0.0) > 0.0;
    let mut spent = 0.0;
    let mut p = passes;
    for _ in 0..rounds {
        let s = Instant::now();
        b.run(score, p - b.iterations);
        spent += s.elapsed().as_secs_f64();
        let run = |first_trick_only| {
            Responder { classes: &t.classes, equity: &eq, strategy: &b, suits, first_trick_only }
                .exploitability(score, hands)
        };
        let (g, e, v) = run(false);
        let (g1, _, _) = run(true);
        println!(
            "{:>7} passes {spent:6.1}s {:>7} nodes {:>5} MB value {:.4} (avg {v:.4}) exploit {g:.5} ±{e:.5} first trick {g1:.5}",
            b.iterations, b.node_count(), b.megabytes(), b.value());
        p *= 2;
    }
}

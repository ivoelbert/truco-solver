use std::time::Instant;
use truco_solver::{first_trick::*, public::*};
/// chain ITER0 ITERS score score ...: each score starts from the one before.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (first, each): (u32, u32) = (a[0].parse().unwrap(), a[1].parse().unwrap());
    let env = |k: &str, d: f64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let sh = Shared::new();
    let eq = std::sync::Arc::new(Equity::default());
    let mut old: Option<Solver> = None;
    for s in &a[2..] {
        let (x, y) = s.split_once('-').unwrap();
        let score = [x.parse().unwrap(), y.parse().unwrap()];
        let set = Settings {
            refresh: env("REFRESH", 3e-4) as f32,
            branch: env("BRANCH", 1e-4) as f32,
            own_megabytes: env("OWNMB", 900.0) as usize,
            ..Settings::default()
        };
        let t = Instant::now();
        let warm = old.is_some();
        let mut b = match old.take() {
            Some(o) => Solver::after(o, eq.clone(), score, set, each, env("TRUST", 1.0) as f32),
            None => Solver::new(&sh, eq.clone(), score, set, Memory::default()),
        };
        println!("{s}: ready {:.1?}", t.elapsed());
        for _ in 0..3 {
            b.run(if warm { each } else { first });
            let spent = t.elapsed();
            let (gap, v, early) = b.gap();
            println!(
                "  {:>4} it {spent:6.1?} value {:.4?} gap {gap:.5} early {early:.5} (avg {v:.4}) {} refreshes",
                b.iterations,
                b.value(),
                b.refreshes
            );
        }
        old = Some(b);
    }
}

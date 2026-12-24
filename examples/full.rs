use std::time::Instant;
use truco_solver::{first_trick::*, public::*, response::*};
fn main() {
    let a: Vec<f64> = std::env::args().skip(1).map(|x| x.parse().unwrap()).collect();
    let env = |k: &str, d: f64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let score = [a[0] as u8, a[1] as u8];
    let sh = Shared::new();
    let eq = std::sync::Arc::new(Equity::default());
    let set = || Settings {
        refresh: env("REFRESH", 1e-3) as f32,
        branch: env("BRANCH", 2e-4) as f32,
        curiosity: env("CUR", 1e-5) as f32,
        merge: env("MERGE", 1.0) > 0.0,
        own_above: env("OWN", 3e-5) as f32,
        slip: env("SLIP", 0.002) as f32,
        own_megabytes: env("OWNMB", 900.0) as usize,
    };
    let s = Instant::now();
    let mut b = Solver::new(&sh, eq.clone(), score, set(), Memory::default());
    println!("built {:.1?}: {}", s.elapsed(), b.describe());
    let (mut spent, mut n) = (0.0, a[3] as u32);
    let polish = env("POLISH", 0.0) as u32;
    for round in 0..a[2] as u32 {
        let s = Instant::now();
        b.run(n - b.iterations);
        spent += s.elapsed().as_secs_f64();
        let s = Instant::now();
        let (gap, v, early) = b.gap();
        println!(
            "{n:>5} it {spent:6.1}s value {:.4?} gap {gap:.5} early {early:.5} (avg {v:.4}) [{:.1?}] {}",
            b.value(),
            s.elapsed(),
            b.describe()
        );
        if polish > 0 && round + 1 == a[2] as u32 {
            let s = Instant::now();
            b.polish(polish);
            let run = |first_trick_only| {
                Responder {
                    classes: &sh.classes,
                    equity: &eq,
                    strategy: &b,
                    suits: env("SUITS", 0.0) > 0.0,
                    first_trick_only,
                }
                .exploitability(score, a[4] as usize)
            };
            let (g, e, v) = run(false);
            println!(
                "      polished {:.1?}: exploit {g:.5} ±{e:.5}, first trick {:.5} (avg {v:.4})",
                s.elapsed(),
                run(true).0
            );
        }
        n *= 2;
    }
    println!("      {:?}", b.concentration());
}

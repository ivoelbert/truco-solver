use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Resolve, Settings, Shared, Solver};
use truco_solver::public::{Act, Public};
use truco_solver::{envido::Call, sweep};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[1].split_once('-').unwrap();
    let score: [u8; 2] = [m.parse().unwrap(), p.parse().unwrap()];
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(a[0].as_ref()).unwrap());
    let e = |m: u8, p: u8| equity.0[m as usize * 30 + p as usize] as f64;
    let point = (e(score[0] + 1, score[1]) - e(score[0], score[1] + 1)) / 2.0;
    let mut now = Public::new(score);
    now.call(Act::Env(Call::Envido));
    now.call(Act::No);
    let w = &shared.classes.prob;
    let settings = Settings { refresh: 1e-4, branch: 3e-5, own_above: 1e-4, own_megabytes: 1500, threads: 2, ..Settings::default() };
    let mut s = Solver::from_middle(&shared, equity.clone(), &now, [w, w], settings);
    for its in a[2].split(',').map(|x| x.parse::<u32>().unwrap()) {
        let t = Instant::now();
        s.run(its - s.iterations);
        println!("{} its {its} {:.0?}: gap {:.4} points; {}", a[1], t.elapsed(), s.gap().0 / point, s.describe());
        for how in [Resolve::Plain(0.003), Resolve::Safe] {
            let t = Instant::now();
            println!("   {how:?}: {:.4} points ({:.0?})", s.resolved_gap(how, 150) / point, t.elapsed());
        }
    }
}

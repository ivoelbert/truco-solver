use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Settings, Shared, Solver};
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
    if a[2] == "no" { now.call(Act::No); } else { now.show(a[2].parse().unwrap(), 0); }
    let w = &shared.classes.prob;
    for line in std::fs::read_to_string(&a[3]).unwrap().lines() {
        let v: Vec<f32> = line.split_whitespace().map(|x| x.parse().unwrap()).collect();
        let settings = Settings { refresh: v[0], branch: v[1], own_above: v[2], own_megabytes: v[3] as usize, curiosity: v[4], ..Settings::default() };
        let mut s = Solver::from_middle(&shared, equity.clone(), &now, [w, w], settings);
        let mut spent = 0.0;
        let mut out = String::new();
        for t in [2.0, 4.0, 8.0, 16.0] {
            while spent < t { let n = Instant::now(); s.run(2); spent += n.elapsed().as_secs_f64(); }
            out += &format!(" {t}s {:.4} ({} its)", s.gap().0 / point, s.iterations);
        }
        println!("{} {} {line}:{out}", a[1], a[2]);
    }
}

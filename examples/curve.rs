use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
use truco_solver::sweep;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[1].split_once('-').unwrap();
    let score: [u8; 2] = [m.parse().unwrap(), p.parse().unwrap()];
    let times: Vec<f64> = a[2].split(',').map(|x| x.parse().unwrap()).collect();
    let knob = |n: &str, d: f32| std::env::var(n).map_or(d, |x| x.parse().unwrap());
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(a[0].as_ref()).unwrap());
    let e = |m: u8, p: u8| equity.0[m as usize * 30 + p as usize] as f64;
    let point = (e(score[0] + 1, score[1]) - e(score[0], score[1] + 1)) / 2.0;
    let d = Settings::default();
    let settings = Settings {
        own_megabytes: knob("OWN", d.own_megabytes as f32) as usize,
        refresh: knob("REFRESH", d.refresh),
        branch: knob("BRANCH", d.branch),
        curiosity: knob("CURIOSITY", d.curiosity),
        threads: knob("THREADS", 1.0) as usize,
        ..d
    };
    let mut s = Solver::new(&shared, equity.clone(), score, settings, Memory::default());
    let mut spent = 0.0;
    for t in times {
        while spent < t {
            let now = Instant::now();
            s.run(5);
            spent += now.elapsed().as_secs_f64();
        }
        let g = s.gap();
        println!("{} its {} {spent:.0} s: gap {:.4} early {:.4} points; {}", a[1], s.iterations, g.0 / point, g.2 / point, s.describe());
    }
}

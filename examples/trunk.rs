use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
use truco_solver::sweep;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[1].split_once('-').unwrap();
    let v: Vec<f32> = a[2].split(',').map(|x| x.parse().unwrap()).collect();
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(a[0].as_ref()).unwrap());
    let settings = Settings { threads: 2, refresh: v[0], branch: v[1], own_above: v[2], own_megabytes: v[3] as usize, curiosity: v[4], ..Settings::default() };
    let mut s = Solver::new(&shared, equity, [m.parse().unwrap(), p.parse().unwrap()], settings, Memory::default());
    let point = s.point() as f64;
    let mut spent = 0.0;
    for t in a[3].split(',').map(|x| x.parse::<f64>().unwrap()) {
        while spent < t { let n = Instant::now(); s.run(5); spent += n.elapsed().as_secs_f64(); }
        let g = s.gap();
        let rss = std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmRSS")).unwrap().to_string();
        println!("{} {} {t}s: gap {:.4} early {:.4} ({} its, {} refreshes) {rss}", a[1], a[2], g.0 / point, g.2 / point, s.iterations, s.refreshes);
    }
}

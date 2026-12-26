use std::sync::Arc;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
fn main() {
    let shared = Shared::new();
    let equity = Arc::new(truco_solver::sweep::load_equity("/workspace/s7".as_ref()).unwrap());
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[0].split_once('-').unwrap();
    let mut s = Solver::new(&shared, equity, [m.parse().unwrap(), p.parse().unwrap()], Settings { threads: 2, ..Settings::default() }, Memory::default());
    let t = std::time::Instant::now();
    s.run(a[1].parse().unwrap());
    println!("{:.1?}", t.elapsed());
    let g = s.gap();
    let w: f64 = s.worths().iter().map(|w| w.values.iter().flatten().map(|x| *x as f64).sum::<f64>()).sum();
    println!("{g:?} {w} {}", std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap());
}

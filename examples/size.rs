use std::sync::Arc;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[1].split_once('-').unwrap();
    let shared = Shared::new();
    let equity = Arc::new(truco_solver::sweep::load_equity(a[0].as_ref()).unwrap());
    let mut s = Solver::new(&shared, equity, [m.parse().unwrap(), p.parse().unwrap()], Settings { threads: 2, ..Settings::default() }, Memory::default());
    println!("built {}", s.stats());
    let n: u32 = a[2].parse().unwrap();
    for _ in 0..n {
        let t = std::time::Instant::now();
        s.run(1);
        println!("{:.1?} {} {}", t.elapsed(), s.stats(), std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmRSS")).unwrap());
    }
}

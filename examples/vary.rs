use std::sync::Arc;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
// dir score seconds limit "ITS=200,KIND=1" ...
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let shared = Shared::new();
    let equity = Arc::new(truco_solver::sweep::load_equity(a[0].as_ref()).unwrap());
    let (m, p) = a[1].split_once('-').unwrap();
    let mut s = Solver::new(&shared, equity, [m.parse().unwrap(), p.parse().unwrap()], Settings { threads: 2, ..Settings::default() }, Memory::default());
    let t = std::time::Instant::now();
    let point = s.point() as f64;
    for stop in a[2].split(',') {
        while t.elapsed().as_secs_f64() < stop.parse().unwrap() { s.run(5); }
        let g = s.gap();
        println!("{} {stop}s trunk gap {:.4} early {:.4} ({} its) {}", a[1], g.0 / point, g.2 / point, s.iterations, s.stats());
    }
    for v in &a[4..] {
        let set: Vec<(&str, &str)> = v.split(',').map(|x| x.split_once('=').unwrap()).collect();
        let mut its = 200;
        for (k, x) in &set { if *k == "ITS" { its = x.parse().unwrap() } else { unsafe { std::env::set_var(k, x) } } }
        let t = std::time::Instant::now();
        let w = s.whole_gap(its, a[3].parse().unwrap());
        println!("{v}: {:.4} (stored {:.4}) {} of {}, {:.0?}", w.after / point, w.before / point, w.solved, w.of, t.elapsed());
        for (k, _) in &set { if *k != "KIND" { unsafe { std::env::remove_var(k) } } }
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    println!("{}", status.lines().filter(|l| l.starts_with("VmHWM") || l.starts_with("VmSwap")).collect::<Vec<_>>().join(" "));
}

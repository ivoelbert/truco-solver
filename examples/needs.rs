use std::sync::Arc;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
fn main() {
    let shared = Shared::new();
    let equity = Arc::new(truco_solver::sweep::load_equity("/workspace/s7".as_ref()).unwrap());
    for a in std::env::args().skip(1) {
        let (m, p) = a.split_once('-').unwrap();
        let s = Solver::new(&shared, equity.clone(), [m.parse().unwrap(), p.parse().unwrap()], Settings::default(), Memory::default());
        println!("{a} {}", s.needs());
    }
}

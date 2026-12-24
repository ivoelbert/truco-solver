use std::time::Instant;
use truco_solver::{classes::*, endgame::*};
fn main() {
    let c = Classes::new();
    let pay = [[0.0, 1.0, 2.0, 3.0, 4.0], [0.0, -1.0, -2.0, -3.0, -4.0]];
    for parda in [false, true] {
        for (stake, right) in [(1, NONE), (2, 0)] {
            let g = Graph::new(&c, Shape { parda, stake, right, max_raise: [3, 3], merge: false });
            // Lopsided ranges, as after some betting.
            let r = [0, 1]
                .map(|p| (0..PAIRS).map(|i| ((i * 37 + p * 11) % 17) as f32 / 800.0).collect::<Vec<_>>());
            let mut e = Endgame::new(&g, pay, r);
            print!("parda {parda} stake {stake} right {right:>2}:");
            let mut n = 0;
            let mut spent = 0.0;
            for to in [25, 50, 100, 200, 400] {
                let s = Instant::now();
                e.run(to - n);
                spent += s.elapsed().as_secs_f64();
                n = to;
                print!("  {to}: {:.5}", e.quality().1);
            }
            println!("  {:.0}us", spent / n as f64 * 1e6);
        }
    }
}

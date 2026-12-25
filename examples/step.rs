use truco_solver::classes::Classes;
use truco_solver::endgame::*;
fn main() {
    let c = Classes::new();
    for parda in [false, true] {
        let shape = Shape { parda, stake: 1, right: 15, max_raise: [3, 3] };
        let g = std::sync::Arc::new(Graph::new(&c, shape));
        let pay = [[0.0, 0.01, 0.02, 0.03, 0.04], [0.0, -0.01, -0.02, -0.03, -0.04]];
        let reach = [0, 1]
            .map(|p| (0..PAIRS).map(|i| if (i * 7 + p * 13) % 5 < 2 { 0.02f32 } else { 0.0001 }).collect());
        let floats = g.floats;
        let mut e = Endgame::new(g, pay, reach);
        e.slip = 0.002;
        e.run(100);
        let t = std::time::Instant::now();
        e.run(3000);
        let us = t.elapsed().as_secs_f64() * 1e6 / 3000.0;
        let (v, q) = e.quality();
        println!(
            "parda {parda}: {floats} floats, {us:.1} us, {:.2} ns per float; {v:.7} {q:.7}",
            us * 1e3 / floats as f64
        );
    }
}

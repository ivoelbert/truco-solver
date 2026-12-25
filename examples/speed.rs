use truco_solver::cards::{full_deck, Card};
use truco_solver::endgame::{real::RealEndgame, Shape};
fn main() {
    for parda in [false, true] {
        let gone: Vec<Card> = ["6e", if parda { "6b" } else { "5b" }].map(|c| c.parse().unwrap()).into();
        let deck: Vec<Card> = full_deck().into_iter().filter(|c| !gone.contains(c)).collect();
        let n = deck.len();
        // Uneven ranges, as in real play.
        let hands = |seed: usize| -> Vec<([Card; 2], f32)> {
            (0..n)
                .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
                .map(|(i, j)| ([deck[i], deck[j]], if (i * 7 + j * 13 + seed) % 5 < 2 { 1.0 } else { 0.004 }))
                .collect()
        };
        let pay = [[0.0, 0.01, 0.02, 0.03, 0.04], [0.0, -0.01, -0.02, -0.03, -0.04]];
        let shape = Shape { parda, stake: 1, right: 15, max_raise: [3, 3] };
        let mut e = RealEndgame::new(shape, pay, [hands(0), hands(3)]);
        let mut spent = 0.0;
        for upto in [25, 50, 100, 200, 300] {
            let t = std::time::Instant::now();
            e.run(upto - e.iterations);
            spent += t.elapsed().as_secs_f64();
            let (v, g) = e.quality();
            println!("parda {parda} {upto}: {spent:.2} s, value {v:.6}, gain {:.5} points", g / 0.01);
        }
    }
}

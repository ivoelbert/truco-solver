use std::sync::Arc;
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
use truco_solver::public::Equity;

/// What the solver believes a strategy is worth must match playing it with real cards.
/// Far-apart scores with big accepted envidos are where the two are easiest to get wrong.
#[test]
fn solved_value_matches_real_deals() {
    let shared = Shared::new();
    let equity = Arc::new(Equity::default());
    let score = [22, 24];
    let settings = Settings { slip: 0.0, ..Settings::default() };
    let mut s = Solver::new(&shared, equity.clone(), score, settings, Memory::default());
    s.run(4);
    let solved = s.gap().1;
    let played = s.simulate(400_000, 3).equity(score, &equity) as f64;
    assert!((solved - played).abs() < 0.004, "{solved} against {played}");
}

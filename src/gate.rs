//! Solving part of a game again without giving anything away.
//!
//! A new solution for the middle of a hand is only good against the hands it expects. A
//! player who gets there with something else could do better than under the old solution,
//! which is a reason to come. So while the new one is worked out, each hand of the
//! opponent may choose between playing on and taking what it was worth before. What
//! survives that is about as hard to beat as the old solution, or harder.

/// Share of the opponent's hands that play on no matter what, so that the solution is also
/// good against what is really expected.
const STAY: f32 = 0.5;
/// Of those with a choice, the share that is spread over all hands, likely or not.
const SPREAD: f32 = 0.25;

pub struct Gate {
    /// What each hand was worth before.
    old: Vec<f32>,
    /// How much each hand counts: the part that plays on, and the part with a choice.
    reach: Vec<[f32; 2]>,
    /// Regrets for playing on and for not.
    regret: Vec<[f32; 2]>,
}

impl Gate {
    /// `range` is how likely the opponent's hands are, 0 for impossible ones. `old` must be
    /// in the same units as the values given to `learn`.
    pub fn new(range: &[f32], old: Vec<f32>) -> Gate {
        let total: f32 = range.iter().sum();
        let each = SPREAD * total / range.iter().filter(|r| **r > 0.0).count().max(1) as f32;
        let choice = |r: f32| if r > 0.0 { r * (1.0 - SPREAD) + each } else { 0.0 };
        let reach = range.iter().map(|&r| [STAY * r, (1.0 - STAY) * choice(r)]).collect();
        Gate { old, reach, regret: vec![[0.0; 2]; range.len()] }
    }

    /// How likely each hand is to be there and to play on.
    pub fn reach(&self) -> impl Iterator<Item = f32> + '_ {
        // Never quite 0, so that the solver keeps learning how to play every hand.
        self.reach.iter().zip(&self.regret).map(|([stay, choice], r)| stay + choice * on(r).max(1e-3))
    }

    /// Takes in what playing on turned out to be worth.
    pub fn learn(&mut self, values: impl Iterator<Item = f32>) {
        for ((r, old), new) in self.regret.iter_mut().zip(&self.old).zip(values) {
            let p = on(r);
            let value = p * new + (1.0 - p) * old;
            *r = [(r[0] + new - value).max(0.0), (r[1] + old - value).max(0.0)];
        }
    }
}

fn on(r: &[f32; 2]) -> f32 {
    if r[0] + r[1] > 0.0 {
        r[0] / (r[0] + r[1])
    } else {
        1.0
    }
}

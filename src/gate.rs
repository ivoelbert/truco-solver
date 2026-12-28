//! Solving part of a game again without giving anything away.
//!
//! A new solution for the middle of a hand is only good against the hands it expects. A
//! player who gets there with something else could do better than under the old solution,
//! which is a reason to come. So while the new one is worked out, each hand of the
//! opponent may choose between playing on and taking what it was worth before. What
//! survives that is about as hard to beat as the old solution, or harder.

/// The share of the opponent's hands that is spread over all of them, likely or not.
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
    /// `range` is how likely the opponent's hands are after what has been played, and `dealt`
    /// how likely before that, 0 for impossible ones. `old` must be in the same units as the
    /// values given to `learn`. `stay` is the share of the opponent's hands that play on no
    /// matter what: more makes the solution better against what is really expected, and less
    /// makes it safer.
    pub fn new(stay: f32, range: &[f32], dealt: impl Iterator<Item = f32> + Clone, old: Vec<f32>) -> Gate {
        // A hand that should never be here could still turn up.
        let spread = SPREAD * range.iter().sum::<f32>() / dealt.clone().sum::<f32>().max(1e-20);
        let choice = |(&r, d): (&f32, f32)| r * (1.0 - SPREAD) + d * spread;
        let reach = range.iter().zip(dealt).map(|x| [stay * x.0, (1.0 - stay) * choice(x)]).collect();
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

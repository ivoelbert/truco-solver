//! CFR+ and exact best responses for games small enough to hold in memory.
//!
//! The whole game, over every deal, is laid out in breadth-first order. Players
//! with perfect recall see the same number of events at every node of an
//! information set, so a single backward sweep gives an exact best response.
use std::collections::HashMap;
use std::ops::Range;

/// A two-player zero-sum game with chance only at the start.
pub trait Game {
    type State: Clone;
    type Action: Copy;
    /// Deals with their probabilities, summing to 1.
    fn deals(&self) -> Vec<(Self::State, f64)>;
    fn actions(&self, s: &Self::State) -> Vec<Self::Action>;
    fn next(&self, s: &Self::State, a: Self::Action) -> Self::State;
    /// Player to act, or `None` at the end of the game.
    fn player(&self, s: &Self::State) -> Option<usize>;
    /// Final payoff for player 0.
    fn utility(&self, s: &Self::State) -> f64;
    /// What the acting player knows. Must not collide between players.
    fn info_key(&self, s: &Self::State) -> Vec<u8>;
}

const TERMINAL: u8 = 2;

struct Node {
    player: u8,
    actions: u8,
    /// Offset of the information set in the per-action arrays.
    offset: u32,
    first_child: u32,
    utility: f64,
}

pub struct Solver {
    nodes: Vec<Node>,
    levels: Vec<Range<usize>>,
    /// Probability of the deal each node belongs to.
    chance: Vec<f64>,
    /// Information set key to `(offset, number of actions)`.
    infosets: HashMap<Vec<u8>, (u32, u8)>,
    slots: Vec<(u32, u8)>,
    regret: Vec<f64>,
    strategy: Vec<f64>,
    average: Vec<f64>,
    reach: [Vec<f64>; 2],
    value: Vec<f64>,
    iterations: u64,
}

impl Solver {
    /// Expands the full game tree, or fails if it would pass `max_nodes`.
    pub fn build<G: Game>(game: &G, max_nodes: usize) -> Result<Self, String> {
        let (mut frontier, mut chance): (Vec<_>, Vec<f64>) = game.deals().into_iter().unzip();
        let mut nodes: Vec<Node> = Vec::new();
        let mut levels = Vec::new();
        let mut infosets = HashMap::new();
        let mut slots = Vec::new();
        let mut size = 0u32;
        while !frontier.is_empty() {
            let start = nodes.len();
            let mut next_child = start + frontier.len();
            let mut next = Vec::new();
            for (i, s) in frontier.iter().enumerate() {
                let Some(player) = game.player(s) else {
                    let utility = game.utility(s);
                    nodes.push(Node {
                        player: TERMINAL,
                        actions: 0,
                        offset: 0,
                        first_child: 0,
                        utility,
                    });
                    continue;
                };
                let actions = game.actions(s);
                let n = actions.len() as u8;
                let &mut (offset, known) = infosets.entry(game.info_key(s)).or_insert_with(|| {
                    let o = size;
                    size += n as u32;
                    slots.push((o, n));
                    (o, n)
                });
                assert_eq!(known, n, "same information set, different actions");
                nodes.push(Node {
                    player: player as u8,
                    actions: n,
                    offset,
                    first_child: next_child as u32,
                    utility: 0.0,
                });
                next_child += actions.len();
                chance.extend(std::iter::repeat_n(chance[start + i], actions.len()));
                next.extend(actions.into_iter().map(|a| game.next(s, a)));
            }
            if next_child > max_nodes {
                return Err(format!("the game tree has more than {max_nodes} nodes"));
            }
            levels.push(start..nodes.len());
            frontier = next;
        }
        let mut solver = Solver {
            reach: [vec![0.0; nodes.len()], vec![0.0; nodes.len()]],
            value: vec![0.0; nodes.len()],
            nodes,
            levels,
            chance,
            infosets,
            slots,
            regret: vec![0.0; size as usize],
            strategy: vec![0.0; size as usize],
            average: vec![0.0; size as usize],
            iterations: 0,
        };
        normalize(&solver.slots, &solver.regret, &mut solver.strategy);
        Ok(solver)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn infoset_count(&self) -> usize {
        self.slots.len()
    }

    /// Runs CFR+ with alternating updates and linear averaging.
    pub fn run(&mut self, iterations: u64) {
        for _ in 0..iterations {
            self.iterations += 1;
            for player in 0..2 {
                self.update(player);
            }
        }
    }

    fn update(&mut self, me: usize) {
        let strategy = std::mem::take(&mut self.strategy);
        self.sweep_reach(&strategy);
        self.sweep_value(&strategy);
        self.strategy = strategy;
        let sign = if me == 0 { 1.0 } else { -1.0 };
        let weight = self.iterations as f64;
        for (i, n) in self.nodes.iter().enumerate() {
            if n.player as usize != me {
                continue;
            }
            let opponent = self.chance[i] * self.reach[1 - me][i];
            let own = self.reach[me][i];
            for a in 0..n.actions as usize {
                let slot = n.offset as usize + a;
                let gain = self.value[n.first_child as usize + a] - self.value[i];
                self.regret[slot] += opponent * sign * gain;
                // Own reach is the same across an information set (perfect recall),
                // so visiting it once per node only rescales the average.
                self.average[slot] += weight * own * self.strategy[slot];
            }
        }
        for r in &mut self.regret {
            *r = r.max(0.0);
        }
        normalize(&self.slots, &self.regret, &mut self.strategy);
    }

    /// Fills in how likely each player is to play towards each node.
    fn sweep_reach(&mut self, strategy: &[f64]) {
        let roots = self.levels[0].clone();
        for reach in &mut self.reach {
            reach[roots.clone()].fill(1.0);
        }
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            for a in 0..n.actions as usize {
                let child = n.first_child as usize + a;
                for (p, reach) in self.reach.iter_mut().enumerate() {
                    let play = if p == n.player as usize {
                        strategy[n.offset as usize + a]
                    } else {
                        1.0
                    };
                    reach[child] = reach[i] * play;
                }
            }
        }
    }

    /// Fills in the expected payoff of player 0 at each node.
    fn sweep_value(&mut self, strategy: &[f64]) {
        for i in (0..self.nodes.len()).rev() {
            let n = &self.nodes[i];
            self.value[i] = if n.player == TERMINAL {
                n.utility
            } else {
                (0..n.actions as usize)
                    .map(|a| {
                        strategy[n.offset as usize + a] * self.value[n.first_child as usize + a]
                    })
                    .sum()
            };
        }
    }

    fn root_value(&self) -> f64 {
        self.levels[0]
            .clone()
            .map(|i| self.chance[i] * self.value[i])
            .sum()
    }

    pub fn average_strategy(&self) -> Vec<f64> {
        let mut out = vec![0.0; self.average.len()];
        normalize(&self.slots, &self.average, &mut out);
        out
    }

    /// Player 0's expected payoff when both follow the average strategy.
    pub fn game_value(&mut self) -> f64 {
        let avg = self.average_strategy();
        self.sweep_value(&avg);
        self.root_value()
    }

    /// The most `me` can win on average against the opponent's average strategy.
    pub fn best_response(&mut self, me: usize) -> f64 {
        let avg = self.average_strategy();
        self.sweep_reach(&avg);
        let sign = if me == 0 { 1.0 } else { -1.0 };
        let mut gains = vec![0.0; avg.len()];
        let mut policy = avg;
        for level in self.levels.iter().rev() {
            // Children are done, so total up each of my actions, then commit.
            for i in level.clone() {
                let n = &self.nodes[i];
                if n.player as usize == me {
                    let w = self.chance[i] * self.reach[1 - me][i] * sign;
                    for a in 0..n.actions as usize {
                        gains[n.offset as usize + a] += w * self.value[n.first_child as usize + a];
                    }
                }
            }
            for i in level.clone() {
                let n = &self.nodes[i];
                if n.player == TERMINAL {
                    self.value[i] = n.utility;
                    continue;
                }
                let slots = n.offset as usize..n.offset as usize + n.actions as usize;
                if n.player as usize == me {
                    let g = &gains[slots.clone()];
                    let best = (0..g.len()).max_by(|&a, &b| g[a].total_cmp(&g[b])).unwrap();
                    for (a, p) in policy[slots.clone()].iter_mut().enumerate() {
                        *p = (a == best) as u8 as f64;
                    }
                }
                self.value[i] = policy[slots]
                    .iter()
                    .enumerate()
                    .map(|(a, p)| p * self.value[n.first_child as usize + a])
                    .sum();
            }
        }
        sign * self.root_value()
    }

    /// Average gain of a perfect opponent over equilibrium play, in payoff units.
    /// Zero means an exact Nash equilibrium.
    pub fn exploitability(&mut self) -> f64 {
        (self.best_response(0) + self.best_response(1)) / 2.0
    }

    /// Average strategy at one information set.
    pub fn strategy_at(&self, key: &[u8]) -> Option<Vec<f64>> {
        let &(offset, n) = self.infosets.get(key)?;
        let raw = &self.average[offset as usize..offset as usize + n as usize];
        let total: f64 = raw.iter().sum();
        Some(
            raw.iter()
                .map(|x| {
                    if total > 0.0 {
                        x / total
                    } else {
                        1.0 / n as f64
                    }
                })
                .collect(),
        )
    }
}

/// Scales each information set to sum to 1, or uniform if it is all zeros.
fn normalize(slots: &[(u32, u8)], from: &[f64], to: &mut [f64]) {
    for &(offset, n) in slots {
        let range = offset as usize..offset as usize + n as usize;
        let total: f64 = from[range.clone()].iter().sum();
        for i in range {
            to[i] = if total > 0.0 {
                from[i] / total
            } else {
                1.0 / n as f64
            };
        }
    }
}

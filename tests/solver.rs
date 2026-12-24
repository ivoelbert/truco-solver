use truco_solver::cards::parse_cards;
use truco_solver::cfr::{Game, Solver};
use truco_solver::engine::Rules;
use truco_solver::games::{envido_joint, EnvidoGame, TrucoGame};

/// Kuhn poker, whose value is known to be exactly -1/18 for the first player.
struct Kuhn;

impl Game for Kuhn {
    type State = ([u8; 2], Vec<u8>);
    type Action = u8;

    fn deals(&self) -> Vec<(Self::State, f64)> {
        let mut out = vec![];
        for a in 0..3 {
            for b in (0..3).filter(|&b| b != a) {
                out.push((([a, b], vec![]), 1.0 / 6.0));
            }
        }
        out
    }
    fn actions(&self, _: &Self::State) -> Vec<u8> {
        vec![0, 1]
    }
    fn next(&self, s: &Self::State, a: u8) -> Self::State {
        let mut s = s.clone();
        s.1.push(a);
        s
    }
    fn player(&self, s: &Self::State) -> Option<usize> {
        match s.1[..] {
            [] | [0, 1] => Some(0),
            [_] => Some(1),
            _ => None,
        }
    }
    fn utility(&self, s: &Self::State) -> f64 {
        let win = if s.0[0] > s.0[1] { 1.0 } else { -1.0 };
        match s.1[..] {
            [0, 0] => win,
            [1, 0] => 1.0,
            [0, 1, 0] => -1.0,
            _ => 2.0 * win,
        }
    }
    fn info_key(&self, s: &Self::State) -> Vec<u8> {
        let p = self.player(s).unwrap();
        [&[p as u8, s.0[p]], &s.1[..]].concat()
    }
}

#[test]
fn kuhn_poker_has_the_known_value() {
    let mut s = Solver::build(&Kuhn, 1000).unwrap();
    assert!(
        s.exploitability() > 0.1,
        "uniform play should be exploitable"
    );
    s.run(20_000);
    assert!(s.exploitability() < 1e-3, "{}", s.exploitability());
    assert!(
        (s.game_value() + 1.0 / 18.0).abs() < 1e-3,
        "{}",
        s.game_value()
    );
}

#[test]
fn envido_deals_are_a_distribution() {
    let joint = envido_joint();
    let total: f64 = joint.iter().flatten().sum();
    assert!((total - 1.0).abs() < 1e-12);
    for a in 0..34 {
        for b in 0..34 {
            assert!((joint[a][b] - joint[b][a]).abs() < 1e-15);
        }
    }
}

#[test]
fn envido_converges() {
    let mut s = Solver::build(
        &EnvidoGame {
            rules: Rules::default(),
        },
        1_000_000,
    )
    .unwrap();
    s.run(2000);
    assert!(s.exploitability() < 0.01, "{}", s.exploitability());
}

/// Seven cards leave each player four possible opposing hands. With six there
/// would be only one, and no hidden information at all.
fn converges(rules: Rules, deck: &str, iters: u64) {
    let deck = parse_cards(deck).unwrap();
    let mut s = Solver::build(&TrucoGame { rules, deck }, 10_000_000).unwrap();
    let before = s.exploitability();
    s.run(iters);
    let after = s.exploitability();
    assert!(
        after >= -1e-9,
        "a best response cannot lose to equilibrium: {after}"
    );
    assert!(after < 0.02 && after < before / 10.0, "{before} -> {after}");
}

#[test]
fn mini_truco_converges() {
    let rules = Rules {
        envido: false,
        ..Rules::default()
    };
    converges(rules, "1e 7o 3e 3b 2o 12o 4e", 300);
}

/// Envido and truco solved together, on the last hand of the match.
#[test]
fn full_rules_converge_at_29_all() {
    let rules = Rules {
        score: [29, 29],
        ..Rules::default()
    };
    converges(rules, "1e 7o 3e 3b 2o 12o 4e", 40);
}

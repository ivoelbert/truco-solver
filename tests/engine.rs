//! Plays out hands through the public API.
use truco_solver::cards::{all_hands, disjoint, full_deck, parse_cards, Card, Hand};
use truco_solver::engine::{hand_winner, Action, Action::*, Rules, State};
use truco_solver::envido::Call::{Envido as E, Falta, Real};

fn hand(s: &str) -> Hand {
    parse_cards(s).unwrap().try_into().unwrap()
}

fn card(s: &str) -> Action {
    Play(s.parse::<Card>().unwrap())
}

fn start_with(rules: Rules, mano: &str, pie: &str) -> State {
    State::new(rules, hand(mano), hand(pie))
}

fn start(mano: &str, pie: &str) -> State {
    start_with(Rules::default(), mano, pie)
}

fn play(mut s: State, actions: &[Action]) -> State {
    for &a in actions {
        assert!(
            s.legal_actions().contains(&a),
            "{a:?} not legal in {:?}",
            s.legal_actions()
        );
        s.apply(a);
    }
    s
}

fn result(s: State, actions: &[Action]) -> [u8; 2] {
    let s = play(s, actions);
    assert!(s.is_over());
    s.points()
}

#[test]
fn parda_table() {
    let (a, b, tie) = (Some(0), Some(1), None);
    assert_eq!(hand_winner(&[tie, b]), b);
    assert_eq!(hand_winner(&[tie, tie, b]), b);
    assert_eq!(hand_winner(&[tie, tie, tie]), Some(0));
    assert_eq!(hand_winner(&[b, tie]), b);
    assert_eq!(hand_winner(&[b, a, tie]), b);
    assert_eq!(hand_winner(&[a, b, b]), b);
    assert_eq!(hand_winner(&[b, b]), b);
    assert_eq!(hand_winner(&[a, b]), None);
    assert_eq!(hand_winner(&[tie, tie]), None);
}

#[test]
fn trick_winner_leads_and_mano_leads_after_parda() {
    let s = play(start("4e 5e 3e", "6b 7b 3b"), &[card("4e"), card("6b")]);
    assert_eq!(s.to_act(), 1);
    let s = play(start("4e 5e 3e", "6b 7b 3b"), &[card("3e"), card("3b")]);
    assert_eq!(s.to_act(), 0);
}

#[test]
fn plain_hand_is_worth_one() {
    let s = start("1e 1b 4e", "4b 5b 6b");
    assert_eq!(
        result(s, &[card("1e"), card("4b"), card("1b"), card("5b")]),
        [1, 0]
    );
}

#[test]
fn truco_stakes() {
    let s = || start("1e 1b 4e", "4b 5b 6b");
    assert_eq!(result(s(), &[Raise, NoQuiero]), [1, 0]);
    assert_eq!(result(s(), &[Raise, Raise, NoQuiero]), [0, 2]);
    assert_eq!(result(s(), &[Raise, Raise, Raise, NoQuiero]), [3, 0]);
    let win = [card("1e"), card("4b"), card("1b"), card("5b")];
    for (calls, points) in [
        (vec![Raise, Quiero], 2),
        (vec![Raise, Raise, Quiero], 3),
        (vec![Raise, Raise, Raise, Quiero], 4),
    ] {
        assert_eq!(result(s(), &[calls, win.to_vec()].concat()), [points, 0]);
    }
}

#[test]
fn only_the_player_who_accepted_may_raise_again() {
    let s = play(start("1e 1b 4e", "4b 5b 6b"), &[Raise, Quiero]);
    assert!(!s.legal_actions().contains(&Raise));
    let s = play(s, &[card("4e")]);
    assert!(s.legal_actions().contains(&Raise));
    // Vale cuatro is the ceiling.
    let s = play(s, &[Raise, Raise]);
    assert!(!s.legal_actions().contains(&Raise));
}

#[test]
fn envido_ties_go_to_the_mano() {
    let s = play(start("7e 6e 4b", "7o 6o 4c"), &[Envido(E), Quiero]);
    assert_eq!(s.points(), [2, 0]);
    let s = play(
        start("7e 5e 4b", "7o 6o 4c"),
        &[Envido(E), Envido(Real), Quiero],
    );
    assert_eq!(s.points(), [0, 5]);
    assert!(!s.is_over());
}

#[test]
fn envido_goes_first_when_truco_is_called() {
    let s = play(start("1e 1b 4e", "4b 5b 6b"), &[Raise, Envido(E), Quiero]);
    assert_eq!(s.points(), [0, 2]);
    // The truco is still waiting for an answer.
    assert_eq!(s.to_act(), 1);
    assert_eq!(result(s, &[NoQuiero]), [1, 2]);
}

#[test]
fn envido_window_closes() {
    let is_envido = |a: &Action| matches!(a, Envido(_));
    let s = play(start("1e 1b 4e", "4b 5b 6b"), &[card("4e")]);
    assert!(s.legal_actions().iter().any(is_envido));
    // Calling truco after the mano has played leaves the mano without envido.
    assert!(!play(s.clone(), &[Raise])
        .legal_actions()
        .iter()
        .any(is_envido));
    let after = play(s, &[card("4b")]);
    assert!(!after.legal_actions().iter().any(is_envido));
    let accepted = play(start("1e 1b 4e", "4b 5b 6b"), &[Raise, Quiero, card("4e")]);
    assert!(!accepted.legal_actions().iter().any(is_envido));
}

#[test]
fn falta_is_what_the_leader_needs() {
    let rules = Rules {
        score: [22, 10],
        ..Rules::default()
    };
    let s = play(
        start_with(rules, "7e 5e 4b", "7o 6o 4c"),
        &[Envido(Falta), Quiero],
    );
    assert_eq!(s.points(), [0, 8]);
    assert!(!s.is_over());
}

#[test]
fn reaching_the_target_ends_the_hand() {
    let rules = Rules {
        score: [29, 29],
        ..Rules::default()
    };
    let s = start_with(rules, "7e 6e 4b", "1e 1b 7o");
    assert_eq!(result(s, &[Raise, Envido(E), NoQuiero]), [0, 1]);
}

#[test]
fn mazo_price() {
    let s = || start("4e 5b 6o", "1e 1b 4b");
    assert_eq!(result(s(), &[Mazo]), [0, 2]);
    // The mano gave up envido by playing a card.
    assert_eq!(result(s(), &[card("4e"), Mazo]), [1, 0]);
    assert_eq!(result(s(), &[Envido(E), NoQuiero, Mazo]), [1, 1]);
    assert_eq!(result(s(), &[Raise, Quiero, Mazo]), [0, 2]);
    let one = Rules {
        early_mazo: 1,
        ..Rules::default()
    };
    assert_eq!(
        result(start_with(one, "4e 5b 6o", "1e 1b 4b"), &[Mazo]),
        [0, 1]
    );
}

/// Random play-outs from many scores: always terminates, always pays someone,
/// never overshoots the target.
#[test]
fn random_hands_are_sound() {
    let hands = all_hands(&full_deck());
    let mut seed = 88172645463325252u64;
    let mut rand = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for _ in 0..200_000 {
        let (a, b) = (hands[rand(hands.len())], hands[rand(hands.len())]);
        if !disjoint(&a, &b) {
            continue;
        }
        let score = [rand(30) as u8, rand(30) as u8];
        let mut s = State::new(
            Rules {
                score,
                ..Rules::default()
            },
            a,
            b,
        );
        let mut steps = 0;
        while !s.is_over() {
            let actions = s.legal_actions();
            s.apply(actions[rand(actions.len())]);
            steps += 1;
            assert!(steps < 40);
        }
        let p = s.points();
        assert!(p[0] + p[1] >= 1);
        assert!(score[0] + p[0] <= 30 && score[1] + p[1] <= 30);
        assert!((1..=4).contains(&s.stake()));
    }
}

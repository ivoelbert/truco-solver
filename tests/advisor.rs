use std::sync::{Arc, OnceLock};
use truco_solver::advisor::{Answer, Book, Event, Move, Question, Session, View};
use truco_solver::cards::{full_deck, parse_cards, Card, Hand};
use truco_solver::first_trick::{Memory, Settings, Shared, Solver};
use truco_solver::public::Equity;
use truco_solver::sweep::encode;

fn question(score: [u8; 2], me: usize, hand: &str, events: &str) -> Question {
    Question {
        score,
        me,
        hand: parse_cards(hand).unwrap().try_into().unwrap(),
        events: events.split_whitespace().map(|e| e.parse().unwrap()).collect(),
    }
}

fn view(me: usize, hand: &str, events: &str) -> Result<View, String> {
    question([0, 0], me, hand, events).view()
}

/// A rough solution of 28-28, enough to exercise everything around it.
fn book() -> &'static [u8] {
    static BOOK: OnceLock<Vec<u8>> = OnceLock::new();
    BOOK.get_or_init(|| {
        let shared = Shared::new();
        let equity = Arc::new(Equity::default());
        let mut s = Solver::new(&shared, equity, [28, 28], Settings::default(), Memory::default());
        s.run(12);
        let (_, value, early) = s.gap();
        let outcomes = s.simulate(1000, 1);
        encode(&mut s, value as f32, early as f32, &outcomes)
    })
}

fn ask(shared: &Shared, book: &Book, q: Question, effort: f32) -> Answer {
    let mut s = Session::new(shared, Arc::new(Equity::default()), book, q, effort).unwrap();
    while s.work() < 1.0 {}
    s.answer().unwrap().clone()
}

#[test]
fn follows_the_rules() {
    // The mano leads, and the winner of a trick leads the next one.
    let v = view(0, "1e 4e 5b", "4e 7b").unwrap();
    assert_eq!((v.public.to_act(), v.public.trick), (1, 1));
    // Envido comes first, even after a truco call.
    let v = view(1, "1e 4e 5b", "truco").unwrap();
    assert!(v.calls.contains(&Event::Envido) && v.calls.contains(&Event::Truco));
    let v = view(1, "1e 4e 5b", "truco envido no").unwrap();
    assert!(v.calls.contains(&Event::Quiero) && !v.calls.contains(&Event::Envido));
    assert_eq!(v.public.score, [0, 1]);
    // An accepted envido waits for the scores.
    assert!(view(0, "7e 6e 1b", "envido quiero").unwrap().declare);
    let v = view(0, "7e 6e 1b", "envido quiero 33/buenas").unwrap();
    assert_eq!((v.public.score, v.declare), ([2, 0], false));
    // Falta envido is worth what the leading player needs.
    let v = question([12, 20], 0, "7e 6e 1b", "falta quiero 33/buenas").view().unwrap();
    assert_eq!(v.public.score, [22, 20]);
    // One trick each goes to a third; after a tie, the next trick decides.
    let v = view(0, "1e 4e 5b", "4e 5o 7b 1e").unwrap();
    assert_eq!(v.winner, None);
    let v = view(0, "1e 4e 5b", "4e 4o 1e 7c").unwrap();
    assert_eq!((v.winner, v.public.score), (Some(0), [1, 0]));
    let v = view(0, "1e 4e 5b", "truco no").unwrap();
    assert_eq!((v.winner, v.public.score), (Some(0), [1, 0]));
}

#[test]
fn explains_mistakes() {
    for (me, hand, events) in [
        (0, "1e 4e 5b", "7b"),
        (1, "1e 4e 5b", "4e"),
        (0, "1e 4e 5b", "4e 7b 7b"),
        (0, "1e 4e 5b", "quiero"),
        (0, "1e 4e 5b", "truco 7b"),
        (0, "1e 4e 5b", "4e truco quiero envido"),
        (0, "1e 4e 5b", "envido quiero 33/buenas"),
        (0, "1e 4e 5b", "envido quiero 25/20"),
        (1, "7e 6e 5b", "envido quiero 20/buenas"),
        (0, "1e 4e 5b", "truco no 4e"),
        (0, "1e 4e 5b", "truco quiero truco"),
    ] {
        assert!(view(me, hand, events).is_err(), "{events}");
    }
}

#[test]
fn obvious_moves() {
    let shared = Shared::new();
    let book = Book::parse(book()).unwrap();
    let best = |q| match ask(&shared, &book, q, 1.0) {
        Answer::Moves(m) => {
            let top = m.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().clone();
            assert!(top.1 > 0.99 && top.2 < 1e-3, "{m:?}");
            top.0
        }
        other => panic!("{other:?}"),
    };
    let q = question([28, 28], 1, "1e 4e 5b", "4c 4e 6c 1e");
    assert_eq!(ask(&shared, &book, q, 1.0), Answer::Over);
    // One trick won and the ace of swords still in hand.
    let q = question([28, 28], 1, "1e 4e 3b", "4c 3b 4e truco");
    assert_eq!(best(q), Move::Quiero);
}

#[test]
fn answers_any_line_of_play() {
    let shared = Shared::new();
    let book = Book::parse(book()).unwrap();
    let mut rng = 7u64;
    let mut random = |n: usize| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (rng >> 33) as usize % n
    };
    let mut asked = 0;
    for hand in 0..60 {
        let mut deck = full_deck();
        for i in 0..6 {
            deck.swap(i, i + random(40 - i));
        }
        let hands: [Hand; 2] = [0, 3].map(|i| [deck[i], deck[i + 1], deck[i + 2]]);
        let mut q = Question { score: [28, 28], me: hand % 2, hand: hands[hand % 2], events: vec![] };
        loop {
            let v = q.view().unwrap();
            if v.winner.or(v.match_winner).is_some() {
                break;
            }
            if v.declare {
                let [m, p] = hands.map(|h| truco_solver::cards::envido_score(&h));
                q.events.push(Event::Declare(m, (p > m).then_some(p)));
                continue;
            }
            let turn = v.public.to_act();
            if turn == q.me {
                asked += 1;
                match ask(&shared, &book, q.clone(), 0.05) {
                    Answer::Moves(moves) => {
                        let total: f32 = moves.iter().map(|m| m.1).sum();
                        assert!((total - 1.0).abs() < 1e-3, "{q:?} {moves:?}");
                        assert!(moves.iter().all(|m| m.2 >= 0.0 && m.1 >= 0.0), "{q:?} {moves:?}");
                        assert!(moves.iter().any(|m| m.2 == 0.0), "{q:?} {moves:?}");
                    }
                    other => panic!("{other:?} for {q:?}"),
                }
            }
            let gone = |c: &&Card| !q.events.contains(&Event::Play(**c));
            let left: Vec<Card> = hands[turn].iter().filter(gone).copied().collect();
            let mut options = v.calls.clone();
            if !v.calls.contains(&Event::Quiero) {
                options.extend(left.into_iter().map(Event::Play));
            }
            q.events.push(options[random(options.len())]);
        }
    }
    assert!(asked > 60);
}

/// Safe solving may advise a move that it says is costly, for hands nobody expects.
#[test]
fn judges_moves_by_its_own_advice() {
    let shared = Shared::new();
    let book = Book::parse(book()).unwrap();
    for (hand, events) in [
        ("4e 5b 6c", "envido no"),
        ("10e 11b 12b", "envido no"),
        ("1e 1b 7e", "truco envido no quiero"),
        ("4c 5c 6o", "truco quiero 6o 3c 10b"),
    ] {
        let q = question([28, 28], 0, hand, events);
        let mut s = Session::new(&shared, Arc::new(Equity::default()), &book, q, 1.0).unwrap();
        s.trust();
        while s.work() < 1.0 {}
        let Some(Answer::Moves(moves)) = s.answer() else { panic!("{events}") };
        let given_up: f32 = moves.iter().map(|m| m.1 * m.2).sum();
        assert!(given_up < 0.01, "{hand} {events}: {moves:?}");
    }
}

/// Even when the hand is all but lost, there is no point in giving it up.
#[test]
fn stays_in_the_hand() {
    let shared = Shared::new();
    let book = Book::parse(book()).unwrap();
    for (hand, events, stay) in [
        // The first trick is lost, and only one card wins the second.
        ("4o 5b 12b", "1c envido no 4o 11b", "12b"),
        ("6o 1e 7c", "2c 6o 3c truco quiero", "1e"),
        // After a tie, anything lower than the lead loses.
        ("4o 5b 12b", "4c 4o 11b", "12b"),
        ("4o 6b 11c", "4c 4o 11b", "11c"),
    ] {
        for judge in [false, true] {
            let q = question([28, 28], 1, hand, events);
            let mut s = Session::new(&shared, Arc::new(Equity::default()), &book, q, 1.0).unwrap();
            if judge {
                s.trust();
            }
            while s.work() < 1.0 {}
            let Some(Answer::Moves(moves)) = s.answer() else { panic!("{events}") };
            for (m, p, _) in moves {
                if let Move::Card(c) = m {
                    assert!(*p == 0.0 || c[0].to_string() == stay, "{hand} {events}: {moves:?}");
                }
            }
        }
    }
}

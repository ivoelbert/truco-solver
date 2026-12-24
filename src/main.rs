use std::time::Instant;
use truco_solver::cards::{all_hands, disjoint, full_deck, parse_cards};
use truco_solver::cfr::{Game, Solver};
use truco_solver::engine::{Rules, State};
use truco_solver::envido::Call;
use truco_solver::games::{EnvidoAction, EnvidoGame, TrucoGame};

const USAGE: &str = "usage:
  truco-solver envido [--score M-P] [--iters N]
      Envido on its own, full deck. Prints the opening strategy.
  truco-solver mini [--deck \"1e 3b ...\"] [--score M-P] [--iters N] [--no-envido] [--no-truco]
      Full rules over a small deck, at 29-29 unless told otherwise.
  truco-solver sweep DIR [--seconds S] [--minutes M] [--only SCORES]
      Solves the full deck at every score, about S seconds each, into DIR. Resumes if stopped.
      With --only \"20-18 20-15\", just those, so that several machines can share the work.
  truco-solver equity DIR
      Works out every score's chance of winning the match from the solved ones in DIR.
  truco-solver ask DIR SCORE mano|pie \"HAND\" [EVENT ...]
      What to do, e.g. ask data 12-20 pie \"7e 6e 1b\" 3c envido no truco
      Events, in order: cards, envido, real, falta, truco, quiero, no; after an accepted
      envido the declared scores, mano first: 27/buenas or 27/30.
  truco-solver size [--deals N]
      Estimates the size of the full game from random deals.";

/// Seven cards covering a top card, ties, middling and weak cards.
const MINI_DECK: &str = "1e 7o 3e 3b 2o 12o 4e";
const MAX_NODES: usize = 25_000_000;

type Res<T> = Result<T, String>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(2);
    }
}

fn run(args: &[String]) -> Res<()> {
    let (command, rest) = args.split_first().ok_or(USAGE)?;
    if command == "ask" {
        return ask(rest);
    }
    if command == "sweep" {
        return sweep(rest);
    }
    if command == "equity" {
        let [dir] = rest else { return Err(USAGE.into()) };
        return truco_solver::sweep::update_equity(dir.as_ref());
    }
    let mut rules = Rules::default();
    if command == "mini" {
        // The last hand of a match, where the tree is small enough to solve.
        rules.score = [29, 29];
    }
    let mut iters = 1000;
    let mut deals = 200;
    let mut deck = MINI_DECK.to_string();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--iters" => iters = number(value()?)?,
            "--deals" => deals = number(value()?)?,
            "--deck" => deck = value()?.clone(),
            "--score" => rules.score = parse_score(value()?, rules.target)?,
            "--no-envido" => rules.envido = false,
            "--no-truco" => rules.truco = false,
            _ => return Err(format!("unknown option {flag}\n{USAGE}")),
        }
    }
    match command.as_str() {
        "envido" => envido(rules, iters)?,
        "mini" => {
            let mut deck = parse_cards(&deck)?;
            deck.sort();
            deck.dedup();
            if deck.len() < 6 {
                return Err("the deck needs at least 6 different cards".into());
            }
            solve(&TrucoGame { rules, deck }, iters)?;
        }
        "size" => size(rules, deals),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn ask(args: &[String]) -> Res<()> {
    use truco_solver::advisor::{Answer, Book, Question, Session};
    use truco_solver::sweep;
    let [dir, score, me, hand, events @ ..] = args else { return Err(USAGE.into()) };
    let score = parse_score(score, 30)?;
    let hand = parse_cards(hand)?.try_into().map_err(|_| "a hand has three cards")?;
    let me = ["mano", "pie"].iter().position(|x| x == me).ok_or(USAGE)?;
    let events = events.iter().map(|e| e.parse()).collect::<Res<_>>()?;
    let dir = std::path::Path::new(dir);
    let equity = std::sync::Arc::new(sweep::load_equity(dir)?);
    let nearest = sweep::nearest_solved(score);
    let bytes = std::fs::read(sweep::file(dir, nearest)).map_err(|e| format!("{nearest:?}: {e}"))?;
    let book = Book::parse(&bytes).ok_or("damaged file")?;
    let shared = truco_solver::first_trick::Shared::new();
    let start = Instant::now();
    let mut s = Session::new(&shared, equity, &book, Question { score, me, hand, events }, 1.0)?;
    while s.work() < 1.0 {}
    match s.answer().unwrap() {
        Answer::Moves(moves) => moves
            .iter()
            .for_each(|(m, p, cost)| println!("{:>5.1}%  costs {:>5.2}%  {m}", p * 100.0, cost * 100.0)),
        other => println!("{other:?}"),
    }
    let (cards, envido) = s.opponent();
    println!("opponent: average envido {envido:.1}, holds by strength {:.2?}", cards);
    println!("({:.1?})", start.elapsed());
    Ok(())
}

fn sweep(args: &[String]) -> Res<()> {
    let (dir, rest) = args.split_first().ok_or(USAGE)?;
    let (mut seconds, mut minutes) = (90, 1_000_000);
    let mut only = vec![];
    for pair in rest.chunks(2) {
        match pair {
            [flag, value] if flag == "--seconds" => seconds = number(value)?,
            [flag, value] if flag == "--minutes" => minutes = number(value)?,
            [flag, value] if flag == "--only" => {
                only = value.split_whitespace().map(|s| parse_score(s, 30)).collect::<Res<_>>()?;
            }
            _ => return Err(USAGE.into()),
        }
    }
    let options = truco_solver::sweep::Options {
        dir: dir.into(),
        seconds: seconds as f64,
        limit: std::time::Duration::from_secs(60 * minutes),
        threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
    };
    let done = if only.is_empty() {
        truco_solver::sweep::run(&options).map_err(|e| e.to_string())?
    } else {
        truco_solver::sweep::run_some(&options, &only)?
    };
    println!("{}", if done { "all scores solved" } else { "stopped; run again to resume" });
    Ok(())
}

fn number(s: &str) -> Res<u64> {
    s.parse().map_err(|_| format!("'{s}' is not a number"))
}

fn parse_score(s: &str, target: u8) -> Res<[u8; 2]> {
    let parsed = s.split_once('-').and_then(|(a, b)| Some([a.parse().ok()?, b.parse().ok()?]));
    parsed
        .filter(|s: &[u8; 2]| s.iter().all(|&x| x < target))
        .ok_or(format!("'{s}' is not a score like 12-20, each below {target}"))
}

fn solve<G: Game>(game: &G, iters: u64) -> Res<Solver> {
    let start = Instant::now();
    let mut solver = Solver::build(game, MAX_NODES)?;
    println!(
        "{} nodes, {} information sets, built in {:.1?}",
        solver.node_count(),
        solver.infoset_count(),
        start.elapsed()
    );
    let start = Instant::now();
    let mut done = 0;
    for step in 1..=5 {
        let next = iters * step / 5;
        solver.run(next - done);
        done = next;
        println!(
            "iteration {done:>6}: mano wins {:+.5} points, exploitability {:.6}  ({:.1?})",
            solver.game_value(),
            solver.exploitability(),
            start.elapsed()
        );
    }
    Ok(solver)
}

fn envido(rules: Rules, iters: u64) -> Res<()> {
    let solver = solve(&EnvidoGame { rules }, iters)?;
    let row = |player, score, history: &[EnvidoAction]| {
        let s = solver.strategy_at(&EnvidoGame::key(player, score, history)).unwrap();
        s.iter().map(|p| format!("{:>7.1}", 100.0 * p)).collect::<String>()
    };
    let scores = || (0..8).chain(20..34);
    println!("\nOpening, % of the time\n        mano{:24}  pie, after a pass", "");
    let head = "   pass envido   real  falta";
    println!("score{head}   {head}");
    for s in scores() {
        println!("{s:>5}{}   {}", row(0, s, &[]), row(1, s, &[EnvidoAction::Pass]));
    }
    println!("\nPie facing an envido, % of the time");
    println!("score quiero     no envido   real  falta");
    for s in scores() {
        println!("{s:>5}{}", row(1, s, &[EnvidoAction::Call(Call::Envido)]));
    }
    Ok(())
}

fn size(rules: Rules, deals: u64) {
    fn count(s: &State, out: &mut (u64, u64)) {
        if s.is_over() {
            out.1 += 1;
            return;
        }
        out.0 += 1;
        for a in s.legal_actions() {
            let mut next = s.clone();
            next.apply(a);
            count(&next, out);
        }
    }
    let hands = all_hands(&full_deck());
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut pick = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        hands[(seed % hands.len() as u64) as usize]
    };
    let mut total = (0, 0);
    let mut done = 0;
    let start = Instant::now();
    while done < deals {
        let (a, b) = (pick(), pick());
        if disjoint(&a, &b) {
            count(&State::new(rules.clone(), a, b), &mut total);
            done += 1;
        }
    }
    let per_deal = |n: u64| n as f64 / deals as f64;
    println!("average over {deals} deals ({:.1?}):", start.elapsed());
    println!("  decisions per deal: {:.0}", per_deal(total.0));
    println!("  endings per deal:   {:.0}", per_deal(total.1));
    println!("  decisions over all 76,767,600 deals: {:.2e}", per_deal(total.0) * 76_767_600.0);
}

//! What the web page calls. Text goes in and JSON comes out through shared memory.
#![allow(static_mut_refs)]
use crate::advisor::{Answer, Book, Event, Move, Question, Session};
use crate::cards::parse_cards;
use crate::first_trick::Shared;
use crate::public::{Equity, Public};
use std::sync::Arc;

struct App {
    /// Made for the first question, since looking at the table does without.
    shared: Option<&'static Shared>,
    equity: Arc<Equity>,
    book: Option<&'static Book>,
    session: Option<Session<'static>>,
    out: String,
}

// The page runs everything on one worker thread.
static mut APP: Option<App> = None;

fn app() -> &'static mut App {
    unsafe {
        APP.get_or_insert_with(|| App {
            shared: None,
            equity: Arc::new(Equity::default()),
            book: None,
            session: None,
            out: String::new(),
        })
    }
}

#[no_mangle]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    Box::leak(vec![0u8; len].into_boxed_slice()).as_mut_ptr()
}

fn claim(at: *mut u8, len: usize) -> Vec<u8> {
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len)) }.into_vec()
}

#[no_mangle]
pub extern "C" fn set_equity(at: *mut u8, len: usize) {
    let b = claim(at, len);
    let values = b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()));
    app().equity = Arc::new(Equity(values.collect()));
}

/// Returns 1 if the file was fine.
#[no_mangle]
pub extern "C" fn set_book(at: *mut u8, len: usize) -> u32 {
    let a = app();
    a.session = None;
    if let Some(old) = a.book.take() {
        // Nothing else holds on to it now that the session is gone.
        drop(unsafe { Box::from_raw(old as *const Book as *mut Book) });
    }
    a.book = Book::parse(&claim(at, len)).map(|b| &*Box::leak(Box::new(b)));
    a.book.is_some() as u32
}

/// `mano score|pie score|0 or 1 for my seat|cards|events`
fn parse(text: &str) -> Result<Question, String> {
    let parts: Vec<&str> = text.split('|').collect();
    let [mano, pie, me, hand, events] = parts[..] else { return Err("bad request".into()) };
    let number = |s: &str| s.parse::<u8>().ok().filter(|&n| n < 30).ok_or("Scores go from 0 to 29.");
    Ok(Question {
        score: [number(mano)?, number(pie)?],
        me: (me == "1") as usize,
        hand: parse_cards(hand)?.try_into().map_err(|_| "Pick three cards.")?,
        events: events.split_whitespace().map(|e| e.parse()).collect::<Result<_, _>>()?,
    })
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn error(e: String) -> String {
    format!("{{\"error\":{}}}", quote(&e))
}

/// Describes the table without solving anything.
#[no_mangle]
pub extern "C" fn look(at: *mut u8, len: usize) {
    let text = String::from_utf8(claim(at, len)).unwrap_or_default();
    app().out = match parse(&text).and_then(|q| Ok((q.me, q.view()?))) {
        Err(e) => error(e),
        Ok((me, v)) => {
            let p: &Public = &v.public;
            let calls: Vec<&str> = v
                .calls
                .iter()
                .map(|c| match c {
                    Event::Envido => "\"envido\"",
                    Event::Real => "\"real\"",
                    Event::Falta => "\"falta\"",
                    Event::Truco => "\"truco\"",
                    Event::Quiero => "\"quiero\"",
                    _ => "\"no\"",
                })
                .collect();
            let seat = |w: Option<usize>| w.map_or("null".into(), |w| format!("{}", (w == me) as u8));
            let tricks: Vec<String> = (0..p.trick as usize)
                .map(|t| p.trick_winner(t).map_or("\"tie\"".into(), |w| format!("{}", (w == me) as u8)))
                .collect();
            let over = v.winner.is_some() || v.match_winner.is_some();
            let answering = v.calls.contains(&Event::Quiero);
            format!(
                "{{\"mine\":{},\"over\":{over},\"winner\":{},\"match\":{},\"declare\":{},\"answering\":{answering},\
                 \"calls\":[{}],\"stake\":{},\"raised\":{},\"score\":[{},{}],\"tricks\":[{}]}}",
                !over && !v.declare && p.to_act() == me,
                seat(v.winner),
                seat(v.match_winner),
                v.declare,
                calls.join(","),
                p.stake,
                p.raised_by < 2,
                p.score[me],
                p.score[1 - me],
                tricks.join(",")
            )
        }
    };
}

/// Starts working on a question. Returns 1 if it makes sense; otherwise see `result`.
/// With `judge`, solves for a fair comparison of the moves instead of for safe play; one
/// page should not mix the two.
#[no_mangle]
pub extern "C" fn ask(at: *mut u8, len: usize, effort: f32, judge: u32) -> u32 {
    let text = String::from_utf8(claim(at, len)).unwrap_or_default();
    let a = app();
    let question = parse(&text);
    if let (Some(s), Ok(q)) = (&mut a.session, &question) {
        if q.view().is_ok_and(|v| !v.declare) && s.go_on(q) {
            return 1;
        }
    }
    a.session = None;
    let Some(book) = a.book else {
        a.out = error("The strategy for this score has not loaded.".into());
        return 0;
    };
    let shared = *a.shared.get_or_insert_with(|| Box::leak(Box::new(Shared::new())));
    match question.and_then(|q| Session::new(shared, a.equity.clone(), book, q, effort)) {
        Ok(mut s) => {
            s.think_ahead();
            if judge == 1 {
                s.trust();
            }
            a.session = Some(s);
            1
        }
        Err(e) => {
            a.out = error(e);
            0
        }
    }
}

/// Works a little longer. Returns progress; at 1 the result is ready.
#[no_mangle]
pub extern "C" fn work() -> f32 {
    let a = app();
    let Some(s) = &mut a.session else { return 1.0 };
    let progress = s.work();
    if let Some(answer) = s.answer().cloned() {
        a.out = describe(s, &answer);
    }
    progress
}

/// Puts an early answer in `result` and returns 1, if there is one.
#[no_mangle]
pub extern "C" fn preview() -> u32 {
    let a = app();
    let Some(s) = &mut a.session else { return 0 };
    let Some(answer) = s.preview() else { return 0 };
    a.out = describe(s, &answer);
    1
}

fn describe(s: &Session, answer: &Answer) -> String {
    let one = |m: &Move, p: f32, cost: f32| {
        let (kind, cards) = match m {
            Move::Card(c) => ("card", c.iter().map(|c| quote(&c.to_string())).collect::<Vec<_>>().join(",")),
            Move::Envido => ("envido", String::new()),
            Move::Real => ("real", String::new()),
            Move::Falta => ("falta", String::new()),
            Move::Truco => ("truco", String::new()),
            Move::Quiero => ("quiero", String::new()),
            Move::NoQuiero => ("no", String::new()),
        };
        format!("{{\"move\":\"{kind}\",\"cards\":[{cards}],\"p\":{p:.4},\"cost\":{cost:.5}}}")
    };
    let (kind, moves) = match answer {
        Answer::Moves(m) => ("moves", m.iter().map(|(m, p, c)| one(m, *p, *c)).collect::<Vec<_>>().join(",")),
        Answer::TheirTurn => ("theirs", String::new()),
        Answer::Over => ("over", String::new()),
        Answer::Unknown => ("unknown", String::new()),
    };
    let (holds, envido) = s.opponent();
    let holds: Vec<String> = holds.iter().map(|h| format!("{h:.4}")).collect();
    format!(
        "{{\"kind\":\"{kind}\",\"moves\":[{moves}],\"live\":{},\"holds\":[{}],\"envido\":{envido:.2}}}",
        s.solved_live(),
        holds.join(",")
    )
}

#[no_mangle]
pub extern "C" fn result() -> *const u8 {
    app().out.as_ptr()
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    app().out.len()
}

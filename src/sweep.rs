//! Solves every match score, backwards from 29-29.
//!
//! A hand always moves the score forward, so each score only depends on later ones.
use crate::classes::{Classes, NONE};
use crate::first_trick::{Memory, Outcomes, Settings, Shared, Solver, Worth, ENDGAME};
use crate::public::{Envido, Equity, Public, TARGET};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Match equities, estimated if they have not been worked out yet.
pub fn load_equity(dir: &Path) -> Result<Equity, String> {
    let Ok(b) = std::fs::read(dir.join("equity.bin")) else { return Ok(estimate(dir)) };
    Ok(Equity(b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()))
}

/// Match equities from the outcomes at each solved score, starting from the end of the
/// match. The closest solved score stands in for a missing one.
fn estimate(dir: &Path) -> Equity {
    let mut out = Equity::default();
    let outcomes: HashMap<_, _> =
        backwards().flatten().filter_map(|s| Some((s, load(&file(dir, s))?))).collect();
    if !outcomes.is_empty() {
        for s in backwards().flatten() {
            let near = outcomes.get(&s).unwrap_or_else(|| nearest(&outcomes, s));
            out.0[s[0] as usize * 30 + s[1] as usize] = near.equity(s, &out);
        }
    }
    out
}

/// Writes the equities that follow from the scores solved so far.
pub fn update_equity(dir: &Path) -> Result<(), String> {
    save_equity(dir, &estimate(dir)).map_err(|e| e.to_string())
}

fn save_equity(dir: &Path, equity: &Equity) -> std::io::Result<()> {
    save(&dir.join("equity.bin"), &equity.0.iter().flat_map(|e| e.to_le_bytes()).collect::<Vec<u8>>())
}

/// All scores, last first, in groups that do not depend on each other.
fn backwards() -> impl Iterator<Item = Vec<[u8; 2]>> {
    let group = |sum| (0..TARGET).filter(|&m| sum >= m && sum - m < TARGET).map(|m| [m, sum - m]).collect();
    (0..=2 * (TARGET - 1)).rev().map(group)
}

pub struct Options {
    pub dir: PathBuf,
    /// Time per score, up to half as much again early in the match.
    pub seconds: f64,
    /// Start no new score after this long.
    pub limit: Duration,
    pub threads: usize,
}

pub fn file(dir: &Path, [m, p]: [u8; 2]) -> PathBuf {
    dir.join(format!("{m}-{p}.bin"))
}

/// Solves whatever is missing from the directory. Returns whether everything is done.
pub fn run(o: &Options) -> std::io::Result<bool> {
    std::fs::create_dir_all(&o.dir)?;
    let start = Instant::now();
    let shared = Shared::new();
    let mut equity = Equity(vec![f32::NAN; 900]);
    let mut last = None;
    for score in backwards().flatten() {
        let value = match load(&file(&o.dir, score)) {
            Some(outcomes) => outcomes.equity(score, &equity),
            None if start.elapsed() > o.limit => return Ok(false),
            None => {
                let (s, value) = solve(o, &shared, last.take(), score, Arc::new(equity.clone()));
                last = Some(s);
                value
            }
        };
        equity.0[score[0] as usize * 30 + score[1] as usize] = value;
    }
    save_equity(&o.dir, &equity)?;
    Ok(true)
}

/// Solves one score and saves it. Returns the mano's match equity.
fn solve<'a>(
    o: &Options,
    shared: &'a Shared,
    last: Option<Solver<'a>>,
    score: [u8; 2],
    equity: Arc<Equity>,
) -> (Solver<'a>, f32) {
    let t = Instant::now();
    let close = score.contains(&29);
    let settings = Settings { threads: o.threads, ..Settings::default() };
    // Without a neighbour to start from, there is much more to learn.
    let warm = last.is_some();
    let mut s = match last {
        Some(old) => Solver::after(old, equity.clone(), score, settings, 60, 0.3),
        None => Solver::new(shared, equity.clone(), score, settings, Memory::default()),
    };
    // Early in the match there are more ways to bet, so it takes longer.
    let early = score.iter().filter(|&&s| s <= 20).count();
    let budget =
        o.seconds * if close { 1.0 } else { [1.35, 1.35, 1.5][early] } * if warm { 1.0 } else { 3.0 };
    while s.iterations < 2000 && t.elapsed().as_secs_f64() < budget {
        s.run(10);
    }
    let (gap, solved, early) = s.gap();
    // Real deals, unlike the solver's own figure, which treats suits roughly.
    let outcomes = s.simulate(1_000_000, 1);
    let value = outcomes.equity(score, &equity);
    println!(
        "{:>2}-{:<2} equity {value:.4} (solver {solved:.4}) gap {gap:.5} early {early:.5} {} iterations {:.0?}",
                score[0],
                score[1],
                s.iterations,
                t.elapsed()
            );
    let bytes = encode(&mut s, value, early as f32, &outcomes);
    save(&file(&o.dir, score), &bytes).expect("save");
    (s, value)
}

/// Match equities from `equity.bin`, with newer ones from `values/`: files that hold lines
/// like `12-15 0.362`, which other machines may add at any time.
fn shared_equity(dir: &Path) -> Result<Equity, String> {
    let mut out = load_equity(dir)?;
    for entry in std::fs::read_dir(dir.join("values")).into_iter().flatten().flatten() {
        for line in std::fs::read_to_string(entry.path()).unwrap_or_default().lines() {
            let value = line.split_once(' ').and_then(|(score, value)| {
                let (m, p) = score.split_once('-')?;
                let (m, p): (usize, usize) = (m.parse().ok()?, p.parse().ok()?);
                Some((m * 30 + p, value.trim().parse().ok()?))
            });
            if let Some((i, value)) = value.filter(|&(i, v)| i < 900 && (0.0..=1.0).contains(&v)) {
                out.0[i] = value;
            }
        }
    }
    Ok(out)
}

/// Solves only these scores, in this order, with match equities estimated from what is in
/// the directory. This lets several machines share the work, with [`update_equity`] once
/// everyone's results are together. Neighbouring scores in a row go faster.
pub fn run_some(o: &Options, scores: &[[u8; 2]]) -> Result<bool, String> {
    std::fs::create_dir_all(&o.dir).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let shared = Shared::new();
    let mut last = None;
    for &score in scores.iter().filter(|&&s| !file(&o.dir, s).exists()) {
        if start.elapsed() > o.limit {
            return Ok(false);
        }
        let equity = Arc::new(shared_equity(&o.dir)?);
        last = Some(solve(o, &shared, last.take(), score, equity).0);
    }
    Ok(true)
}

/// Outcomes at the closest score solved so far, if possible with the same score for
/// anyone who is close to winning.
fn nearest(outcomes: &HashMap<[u8; 2], Outcomes>, s: [u8; 2]) -> &Outcomes {
    let near = |o: &[u8; 2]| (0..2).all(|i| if s[i] > 20 { o[i] == s[i] } else { o[i] <= 20 });
    let distance = |o: &[u8; 2]| {
        let [a, b] = [0, 1].map(|i| (o[i] as i32 - s[i] as i32).pow(2));
        // Break ties the same way every time.
        (!near(o), a + b, o[0])
    };
    outcomes.iter().min_by_key(|(o, _)| distance(o)).unwrap().1
}

const MAGIC: &[u8; 4] = b"TRU2";

/// The solution in the form `advisor::Book` reads. Little-endian: magic, equity, gap,
/// outcomes, then the stored decisions. Needs a call to `Solver::gap` first.
pub fn encode(s: &mut Solver, value: f32, early: f32, outcomes: &Outcomes) -> Vec<u8> {
    let mut out: Vec<u8> = MAGIC.to_vec();
    out.extend(value.to_le_bytes());
    out.extend(early.to_le_bytes());
    out.extend((outcomes.0.len() as u16).to_le_bytes());
    for (o, n) in &outcomes.0 {
        let (winner, stake) = o.hand.unwrap_or((2, 0));
        out.extend([o.envido.unwrap_or(2), o.pot, o.falta as u8, winner, stake]);
        out.extend(n.to_le_bytes());
    }
    let nodes = s.export(f32::INFINITY);
    out.extend((nodes.len() as u16).to_le_bytes());
    for (p, actions, [led, lo, hi], strategy) in nodes {
        debug_assert!(matches!(p.envido, Envido::Open | Envido::Pending(_)));
        out.extend(p.early_key().to_le_bytes());
        out.extend([actions, led as u8]);
        out.extend(lo.to_le_bytes());
        out.extend(hi.to_le_bytes());
        out.extend(strategy);
    }
    // What hands are worth where the stored part ends.
    let c = &s.shared.classes;
    let step = s.point() / 40.0;
    out.extend(step.to_le_bytes());
    let known = |w: &Worth, p: usize| w.chance[p] > RARELY && !w.values[p].is_empty();
    let doors: Vec<_> = s.worths().iter().filter(|w| known(w, 0) || known(w, 1)).collect();
    out.extend((doors.len() as u16).to_le_bytes());
    for w in doors {
        out.extend(door_key(&w.public));
        for p in 0..2 {
            let (led, lo, hi) = w.hands[p];
            out.push(known(w, p) as u8);
            if !known(w, p) {
                continue;
            }
            out.push(led);
            out.extend(lo.to_le_bytes());
            out.extend(hi.to_le_bytes());
            // Similar hands are worth about the same, so differences pack well.
            let mut last = 0;
            for i in similar(c, w.hands[p]) {
                let v = (w.values[p][i] / step).round() as i32;
                let d = v - last;
                last = v;
                match i8::try_from(d) {
                    Ok(d) if d != i8::MIN => out.push(d as u8),
                    _ => {
                        out.push(i8::MIN as u8);
                        out.extend((v as u16).to_le_bytes());
                    }
                }
            }
        }
    }
    out
}

/// Situations that the other player allows less often than this are left out, as they
/// give nobody much to gain.
const RARELY: f32 = 1e-3;

/// Positions in a list of hands, as in [`Worth::hands`], with similar ones side by side.
pub fn similar(c: &Classes, (led, lo, hi): (u8, u16, u16)) -> Vec<usize> {
    let mut out: Vec<usize> = (0..(hi - lo) as usize).collect();
    if led != ENDGAME {
        out.sort_by_key(|&i| {
            let i = lo as usize + i;
            let k = if led == NONE { i } else { c.with[led as usize][i].0 as usize };
            let [low, middle, high] = c.cards[k];
            (high, middle, low, k)
        });
    }
    out
}

/// Finds a door of the stored part, by everything both players know there.
pub fn door_key(p: &Public) -> [u8; 12] {
    let (mano, pie) = if let Envido::Accepted { mano, pie, .. } = p.envido { (mano, pie) } else { (0, 0) };
    let mut out = [0; 12];
    out[..8].copy_from_slice(&p.log.to_le_bytes());
    out[8..].copy_from_slice(&[p.played[0][0], p.played[0][1], mano, pie]);
    out
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::File::create(&part)?.write_all(bytes)?;
    std::fs::rename(part, path)
}

/// Outcomes from a saved score.
fn load(path: &Path) -> Option<Outcomes> {
    let b = std::fs::read(path).ok()?;
    if b.get(..4)? != MAGIC {
        return None;
    }
    let n = u16::from_le_bytes(b.get(12..14)?.try_into().ok()?) as usize;
    let outcomes = b.get(14..14 + 9 * n)?.chunks_exact(9).map(|c| {
        let o = crate::first_trick::Outcome {
            envido: (c[0] < 2).then_some(c[0]),
            pot: c[1],
            falta: c[2] == 1,
            hand: (c[3] < 2).then_some((c[3], c[4])),
        };
        (o, u32::from_le_bytes(c[5..9].try_into().unwrap()))
    });
    Some(Outcomes(outcomes.collect()))
}

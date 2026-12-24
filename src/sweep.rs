//! Solves every match score that needs it, backwards from 29-29.
//!
//! A hand always moves the score forward, so each score only depends on later ones.
//! Close to the end every score is solved. Further out strategy changes slowly, so only
//! a grid is solved; the scores between get their match equity by simulating the
//! nearest solved strategy.
use crate::first_trick::{Memory, Outcomes, Settings, Shared, Solver};
use crate::public::{Envido, Equity, TARGET};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

/// Scores solved when both players are below 21.
const GRID: [u8; 8] = [0, 3, 6, 9, 12, 15, 18, 20];

pub fn is_solved(score: [u8; 2]) -> bool {
    score.iter().any(|&s| s > 20) || score.iter().all(|s| GRID.contains(s))
}

pub struct Options {
    pub dir: PathBuf,
    /// Time per score, doubled when both players are close to winning.
    pub seconds: f64,
    /// Start no new score after this long.
    pub limit: Duration,
    pub threads: usize,
}

struct Done {
    equity: Equity,
    outcomes: HashMap<[u8; 2], Outcomes>,
    queue: VecDeque<[u8; 2]>,
    stopped: bool,
}

pub fn file(dir: &Path, [m, p]: [u8; 2]) -> PathBuf {
    dir.join(format!("{m}-{p}.bin"))
}

/// Solves whatever is missing from the directory. Returns whether everything is done.
pub fn run(o: &Options) -> std::io::Result<bool> {
    std::fs::create_dir_all(&o.dir)?;
    let start = Instant::now();
    let done = Mutex::new(Done {
        equity: Equity(vec![f32::NAN; 900]),
        outcomes: HashMap::new(),
        queue: VecDeque::new(),
        stopped: false,
    });
    let barrier = Barrier::new(o.threads);
    std::thread::scope(|scope| {
        for id in 0..o.threads {
            let (done, barrier) = (&done, &barrier);
            scope.spawn(move || worker(o, id, start, done, barrier));
        }
    });
    let done = done.into_inner().unwrap();
    if !done.stopped {
        let bytes: Vec<u8> = done.equity.0.iter().flat_map(|e| e.to_le_bytes()).collect();
        std::fs::write(o.dir.join("equity.bin"), bytes)?;
    }
    Ok(!done.stopped)
}

fn worker(o: &Options, id: usize, start: Instant, done: &Mutex<Done>, barrier: &Barrier) {
    let shared = Shared::new();
    let mut last: Option<Solver> = None;
    for sum in (0..=2 * (TARGET - 1)).rev() {
        let scores = || (0..TARGET).filter(|&m| sum >= m && sum - m < TARGET).map(|m| [m, sum - m]);
        if barrier.wait().is_leader() {
            let mut d = done.lock().unwrap();
            for s in scores().filter(|&s| is_solved(s)) {
                match load(&file(&o.dir, s)) {
                    Some((value, outcomes)) => {
                        d.equity.0[s[0] as usize * 30 + s[1] as usize] = value;
                        d.outcomes.insert(s, outcomes);
                    }
                    None => d.queue.push_back(s),
                }
            }
        }
        barrier.wait();
        loop {
            let (score, equity) = {
                let mut d = done.lock().unwrap();
                if start.elapsed() > o.limit && !d.queue.is_empty() {
                    d.stopped = true;
                }
                if d.stopped {
                    break;
                }
                // Each thread stays on its side, so neighbours follow each other.
                let next = if id % 2 == 0 { d.queue.pop_front() } else { d.queue.pop_back() };
                let Some(score) = next else { break };
                (score, Arc::new(d.equity.clone()))
            };
            let t = Instant::now();
            let settings = Settings::default();
            let mut s = match last.take() {
                Some(old) => Solver::after(old, equity.clone(), score, settings, 60, 0.5),
                None => Solver::new(&shared, equity.clone(), score, settings, Memory::default()),
            };
            // Every point counts at the very end, and strategies take longer to settle.
            let budget = if score.iter().all(|&s| s >= 22) { 2.0 } else { 1.0 } * o.seconds;
            while s.iterations < 400 && t.elapsed().as_secs_f64() < budget {
                s.run(10);
            }
            let (gap, value, early) = s.gap();
            let outcomes = s.simulate(300_000, 0x1234_5678_9ABC_DEF1);
            println!(
                "{:>2}-{:<2} equity {value:.4} (simulated {:.4}) gap {gap:.5} early {early:.5} {} iterations {:.0?}",
                score[0],
                score[1],
                outcomes.equity(score, &equity),
                s.iterations,
                t.elapsed()
            );
            save(&file(&o.dir, score), &mut s, value as f32, early as f32, &outcomes).expect("save");
            let mut d = done.lock().unwrap();
            d.equity.0[score[0] as usize * 30 + score[1] as usize] = value as f32;
            d.outcomes.insert(score, outcomes);
            last = Some(s);
        }
        if barrier.wait().is_leader() {
            let mut d = done.lock().unwrap();
            if !d.stopped {
                for s in scores().filter(|&s| !is_solved(s)) {
                    let value = nearest(&d.outcomes, s).equity(s, &d.equity);
                    d.equity.0[s[0] as usize * 30 + s[1] as usize] = value;
                }
            }
        }
        barrier.wait();
        if done.lock().unwrap().stopped {
            return;
        }
    }
}

fn nearest(outcomes: &HashMap<[u8; 2], Outcomes>, s: [u8; 2]) -> &Outcomes {
    let distance = |o: &[u8; 2]| {
        let [a, b] = [0, 1].map(|i| (o[i] as i32 - s[i] as i32).pow(2));
        // Break ties the same way every time.
        (a + b, o[0])
    };
    outcomes.iter().filter(|(o, _)| o.iter().all(|&x| x <= 20)).min_by_key(|(o, _)| distance(o)).unwrap().1
}

const MAGIC: &[u8; 4] = b"TRU1";

/// Little-endian: magic, equity, gap, outcomes, then the stored decisions.
fn save(path: &Path, s: &mut Solver, value: f32, early: f32, outcomes: &Outcomes) -> std::io::Result<()> {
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
    let part = path.with_extension("part");
    std::fs::File::create(&part)?.write_all(&out)?;
    std::fs::rename(part, path)
}

/// Match equity and outcomes from a saved score.
fn load(path: &Path) -> Option<(f32, Outcomes)> {
    let b = std::fs::read(path).ok()?;
    if b.get(..4)? != MAGIC {
        return None;
    }
    let value = f32::from_le_bytes(b.get(4..8)?.try_into().ok()?);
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
    Some((value, Outcomes(outcomes.collect())))
}

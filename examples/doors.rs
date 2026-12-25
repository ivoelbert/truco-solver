use std::sync::Arc;
use std::time::Instant;
use truco_solver::first_trick::{Memory, Resolve, Settings, Shared, Solver};
use truco_solver::sweep;
// dir score seconds iterations rare
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (m, p) = a[1].split_once('-').unwrap();
    let score: [u8; 2] = [m.parse().unwrap(), p.parse().unwrap()];
    let shared = Shared::new();
    let equity = Arc::new(sweep::load_equity(a[0].as_ref()).unwrap());
    let e = |m: u8, p: u8| if m > 29 { 1.0 } else if p > 29 { 0.0 } else { equity.0[m as usize * 30 + p as usize] as f64 };
    let point = (e(score[0] + 1, score[1]) - e(score[0], score[1] + 1)) / 2.0;
    let mut s = Solver::new(&shared, equity.clone(), score, Settings { threads: 2, ..Settings::default() }, Memory::default());
    let t = Instant::now();
    while t.elapsed().as_secs_f64() < a[2].parse().unwrap() {
        s.run(5);
    }
    let gap = s.gap();
    println!("{} {} its {:.0?}: gap {:.4} early {:.4}", a[1], s.iterations, t.elapsed(), gap.0 / point, gap.2 / point);
    for cut in [1e-7, 1e-5, 3e-5, 1e-4, 3e-4, 1e-3, 1e-2, 0.1f32] {
        let mut out = [(0, 0, 0.0); 2];
        for w in s.worths() {
            for p in 0..2 {
                let o = &mut out[(w.hands[0].0 == 14) as usize];
                if w.chance[p] > cut { o.0 += 1; o.1 += w.values[p].len(); } else { o.2 += w.chance[p]; }
            }
        }
        println!("  above {cut}: live doors {:?}, trick-one doors {:?} (count, values, chance left out)", out[0], out[1]);
    }
    let rare: f32 = a[4].parse().unwrap();
    for its in a[3].split(',') {
        for (safe, late) in [(true, None), (false, None), (true, Some(Resolve::Safe)), (false, Some(Resolve::Plain(0.003)))] {
            if late.is_some() && a.len() < 7 { continue; }
            let t = Instant::now();
            let (before, after, n) = s.door_gap(its.parse().unwrap(), safe, late, rare, a[5].parse().unwrap());
            println!("  {its} its safe {safe} {late:?}: before {:.4} after {:.4} points, {n} solves, {:.0?}", before / point, after / point, t.elapsed());
        }
    }
}

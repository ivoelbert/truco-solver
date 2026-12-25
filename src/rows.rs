//! Arithmetic on long rows of numbers, eight at a time.
//!
//! The solver spends nearly all its time here. Explicit vectors, because the compiler does
//! not reliably find them by itself in loops over short rows. All lengths are multiples
//! of eight.
pub use wide::f32x8 as V;

/// A row in groups of eight.
#[inline(always)]
pub fn lanes(x: &[f32]) -> &[[f32; 8]] {
    x.as_chunks::<8>().0
}

#[inline(always)]
pub fn lanes_mut(x: &mut [f32]) -> &mut [[f32; 8]] {
    x.as_chunks_mut::<8>().0
}

/// `out = f(out, x, y)`, place by place.
#[inline(always)]
pub fn each(out: &mut [f32], x: &[f32], y: &[f32], f: impl Fn(V, V, V) -> V) {
    debug_assert!(out.len() % 8 == 0 && x.len() >= out.len() && y.len() >= out.len());
    for ((o, x), y) in lanes_mut(out).iter_mut().zip(lanes(x)).zip(lanes(y)) {
        *o = f(V::from_array(*o), V::from_array(*x), V::from_array(*y)).to_array();
    }
}

#[inline(always)]
pub fn add(out: &mut [f32], x: &[f32]) {
    each(out, x, x, |o, x, _| o + x);
}

#[inline(always)]
pub fn add_scaled(out: &mut [f32], x: &[f32], by: f32) {
    let by = V::splat(by);
    each(out, x, x, |o, x, _| o + x * by);
}

#[inline(always)]
pub fn scale(out: &mut [f32], x: &[f32], by: f32) {
    let by = V::splat(by);
    each(out, x, x, |_, x, _| x * by);
}

#[inline(always)]
pub fn product(out: &mut [f32], x: &[f32], y: &[f32]) {
    each(out, x, y, |_, x, y| x * y);
}

#[inline(always)]
pub fn add_product(out: &mut [f32], x: &[f32], y: &[f32]) {
    each(out, x, y, |o, x, y| o + x * y);
}

#[inline(always)]
pub fn sum(x: &[f32]) -> f32 {
    lanes(x).iter().fold(V::ZERO, |t, x| t + V::from_array(*x)).reduce_add()
}

/// Turns weights for `K` actions, one row after another, into probabilities. `even` is
/// what to do without any weight, and mixed in `slip` of the time.
#[inline(always)]
pub fn normalize<const K: usize>(from: &[f32], out: &mut [f32], slip: f32, even: [&[f32]; K]) {
    let n = out.len() / K / 8;
    let (from, out) = (&lanes(from)[..K * n], &mut lanes_mut(out)[..K * n]);
    let even = even.map(|e| &lanes(e)[..n]);
    let (keep, slip, small) = (V::splat(1.0 - slip), V::splat(slip), V::splat(1e-20));
    for i in 0..n {
        let mut total = V::ZERO;
        for a in 0..K {
            total += V::from_array(from[a * n + i]);
        }
        let some = total.simd_gt(small);
        let scale = some.select(keep / some.select(total, V::ONE), V::ZERO);
        let extra = some.select(slip, V::ONE);
        for a in 0..K {
            out[a * n + i] =
                (V::from_array(from[a * n + i]) * scale + V::from_array(even[a][i]) * extra).to_array();
        }
    }
}

/// Where an update of `K` actions goes: what regrets will probably be, what they are, and
/// the sums for the average strategy, which may be empty.
pub struct Learned<'a> {
    pub guess: &'a mut [f32],
    pub total: &'a mut [f32],
    pub average: &'a mut [f32],
}

/// Predictive CFR+: values of each action in, value of each hand out. `real` is 0 for
/// hands to which an action is not open.
#[inline(always)]
pub fn learn<const K: usize>(
    to: Learned,
    out: &mut [f32],
    values: [&[f32]; K],
    sigma: &[f32],
    real: [Option<&[f32]>; K],
    reach: &[f32],
    weight: f32,
) {
    let n = out.len() / 8;
    let out = &mut lanes_mut(out)[..n];
    let sigma = &lanes(sigma)[..K * n];
    let values = values.map(|v| &lanes(v)[..n]);
    let real = real.map(|r| r.map(|r| &lanes(r)[..n]));
    let (guess, total) = (&mut lanes_mut(to.guess)[..K * n], &mut lanes_mut(to.total)[..K * n]);
    let average = lanes_mut(to.average);
    let averaging = !average.is_empty();
    let average = &mut average[..if averaging { K * n } else { 0 }];
    let reach = &lanes(reach)[..n];
    let weight = V::splat(weight);
    for i in 0..n {
        let mut value = V::ZERO;
        for a in 0..K {
            value += V::from_array(values[a][i]) * V::from_array(sigma[a * n + i]);
        }
        out[i] = value.to_array();
        for a in 0..K {
            let mut gain = V::from_array(values[a][i]) - value;
            if let Some(real) = real[a] {
                gain *= V::from_array(real[i]);
            }
            let at = a * n + i;
            let new = (V::from_array(total[at]) + gain).fast_max(V::ZERO);
            total[at] = new.to_array();
            guess[at] = (new + gain).fast_max(V::ZERO).to_array();
        }
        if averaging {
            let reach = V::from_array(reach[i]) * weight;
            for a in 0..K {
                let at = a * n + i;
                average[at] = (V::from_array(average[at]) + reach * V::from_array(sigma[at])).to_array();
            }
        }
    }
}

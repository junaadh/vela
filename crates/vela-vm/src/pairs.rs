//! Which instruction follows which, counted as the threaded handlers dispatch: the data
//! for choosing fused instructions. Only with the `pairs` feature.

use std::sync::atomic::{AtomicU64, Ordering};

static COUNTS: [[AtomicU64; 256]; 256] = [const { [const { AtomicU64::new(0) }; 256] }; 256];

/// Counts instruction `next` dispatched after `prev` (tags).
#[inline(always)]
pub(crate) fn note(prev: u8, next: u8) {
    COUNTS[prev as usize][next as usize].fetch_add(1, Ordering::Relaxed);
}

/// The `top` commonest pairs and single instructions, with their share of all dispatches.
pub fn report(top: usize) -> String {
    let names = &crate::threaded::NAMES;
    let mut pairs = Vec::new();
    let mut singles = [0u64; 256];
    for (prev, row) in COUNTS.iter().enumerate() {
        for (next, count) in row.iter().enumerate() {
            let count = count.load(Ordering::Relaxed);
            if count > 0 {
                pairs.push((count, prev, next));
                singles[next] += count;
            }
        }
    }
    let total: u64 = singles.iter().sum::<u64>().max(1);
    let share = |count: u64| count as f64 * 100.0 / total as f64;
    pairs.sort_unstable_by(|a, b| b.cmp(a));
    let mut out = format!("{total} dispatches\n-- instructions\n");
    let mut ranked: Vec<(u64, usize)> = singles.iter().copied().enumerate().map(|(tag, count)| (count, tag)).filter(|&(count, _)| count > 0).collect();
    ranked.sort_unstable_by(|a, b| b.cmp(a));
    for &(count, tag) in ranked.iter().take(top) {
        out += &format!("{:6.2}%  {}\n", share(count), names[tag]);
    }
    out += "-- pairs\n";
    for &(count, prev, next) in pairs.iter().take(top) {
        out += &format!("{:6.2}%  {} -> {}\n", share(count), names[prev], names[next]);
    }
    out
}

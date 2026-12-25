//! Which instruction follows which, counted as the threaded handlers dispatch: the data
//! for choosing fused instructions. Only with the `pairs` feature.

use std::sync::atomic::{AtomicU64, Ordering};

static COUNTS: [[AtomicU64; 256]; 256] = [const { [const { AtomicU64::new(0) }; 256] }; 256];

/// Counts instruction `next` dispatched after `prev` (tags).
#[inline(always)]
pub(crate) fn note(prev: u8, next: u8) {
    COUNTS[prev as usize][next as usize].fetch_add(1, Ordering::Relaxed);
}

/// How often the instruction at each pc of the main program was dispatched.
static AT: [AtomicU64; 1 << 24] = [const { AtomicU64::new(0) }; 1 << 24];

#[inline(always)]
pub(crate) fn at(pc: usize) {
    if let Some(count) = AT.get(pc) {
        count.fetch_add(1, Ordering::Relaxed);
    }
}

/// The functions `program` spent the most instructions in: their share of all, how often
/// each was entered, instructions per entry, and for the first ones the bytecode with counts.
pub(crate) fn functions(program: &crate::Program) -> String {
    let mut starts: Vec<usize> = program.funcs.iter().map(|info| info.get().entry).filter(|&entry| entry != crate::load::FuncInfo::LATER).map(|entry| entry as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let filled = program.filled.get().max(program.own_code);
    let count = |pc: usize| AT.get(pc).map_or(0, |count| count.load(Ordering::Relaxed));
    let mut all: Vec<(u64, usize, usize)> = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(filled);
        let sum: u64 = (start..end).map(count).sum();
        if sum > 0 {
            all.push((sum, start, end));
        }
    }
    let total: u64 = all.iter().map(|x| x.0).sum::<u64>().max(1);
    all.sort_unstable_by(|a, b| b.cmp(a));
    let name = |pc: usize| program.func_at(pc).and_then(|func| program.fn_meta.get(func as usize).map(|meta| String::from_utf16_lossy(meta.name.units(program.pool().units)))).unwrap_or_default();
    let label = |pc: usize| {
        let files = program.files.borrow();
        let at = files.partition_point(|&(start, _)| start as usize <= pc);
        let Some((base, debug)) = at.checked_sub(1).and_then(|at| files.get(at)) else { return name(pc) };
        let at = debug.starts.partition_point(|&start| (start as usize) <= pc - *base as usize || (start as usize) <= pc && start >= *base);
        at.checked_sub(1).and_then(|at| debug.labels.get(at)).map_or_else(|| name(pc), |(name, file, _)| format!("{name} {}", file.rsplit("node_modules/").next().unwrap_or(file)))
    };
    let mut out = format!("-- functions: {total} instructions, {} functions ran\n", all.len());
    let mut small = [0u64; 6];
    let mut entries = 0;
    for &(_, start, end) in &all {
        let calls = count(start);
        entries += calls;
        let len = end - start;
        small[match len { 0..=8 => 0, 9..=16 => 1, 17..=32 => 2, 33..=64 => 3, 65..=128 => 4, _ => 5 }] += calls;
    }
    out += &format!("{entries} entries; by code length <=8 <=16 <=32 <=64 <=128 more: {:?}\n", small.map(|n| n * 100 / entries.max(1)));
    for &(sum, start, end) in all.iter().take(60) {
        out += &format!("{:5.1}% {:>9} x {:<5.1} len {:<4} {}\n", sum as f64 * 100.0 / total as f64, count(start), sum as f64 / count(start).max(1) as f64, end - start, label(start));
    }
    let constants = std::collections::HashMap::new();
    for &(_, start, end) in all.iter().take(16) {
        out += &format!("\n### {}\n", label(start));
        for pc in (start..end).filter(|&pc| count(pc) > 0) {
            out += &format!("{:>9} {pc} {}\n", count(pc), program.line(&constants, pc));
        }
    }
    out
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

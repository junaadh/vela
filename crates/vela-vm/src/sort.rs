//! The sorts of arrays and typed arrays as V8 has them, so that a program's comparison
//! function gets the same pairs in the same order.

/// Which built-in sorts, by the number the prelude's `sortItems` gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `Array.prototype.sort`: TimSort, short arrays by insertion alone.
    Array,
    /// `Array.prototype.toSorted`: TimSort (`array-sort.tq`).
    Copy,
    /// `sort` and `toSorted` of a typed array: a merge sort (`typed-array-sort.tq`).
    Typed,
}

impl Kind {
    pub(crate) fn from_number(kind: f64) -> Option<Self> {
        [Self::Array, Self::Copy, Self::Typed].get(kind as usize).copied()
    }
}

/// A merge switches to galloping once one side won this many times in a row.
const MIN_GALLOP: usize = 7;

/// Fewer items than this are inserted one by one, without looking for runs.
const MIN_RUNS: usize = 8;

struct Sort<'a, T, F> {
    items: &'a mut [T],
    /// Whether the first comes before the second.
    less: F,
    /// Sorted runs still to merge: first item and length.
    runs: Vec<(usize, usize)>,
    min_gallop: usize,
    /// The shorter side of a merge.
    side: Vec<T>,
}

/// Sorts `items`, stably, by the number `compare` gives. When it fails, they are left in no
/// particular state.
pub(crate) fn sort<T: Copy, E>(items: &mut [T], kind: Kind, mut compare: impl FnMut(T, T) -> Result<f64, E>) -> Result<(), E> {
    let len = items.len();
    if len < 2 {
        return Ok(());
    }
    if kind == Kind::Typed {
        let mut from = items.to_vec();
        return merge_sort(&mut from, items, &mut compare);
    }
    let less = |a, b| Ok(compare(a, b)? < 0.0);
    let mut sort = Sort { items, less, runs: Vec::new(), min_gallop: MIN_GALLOP, side: Vec::new() };
    if kind == Kind::Array && len < MIN_RUNS {
        return sort.insert(0, 1, len);
    }
    let min_run = min_run(len);
    let mut low = 0;
    while low < len {
        let mut run = sort.natural_run(low)?;
        if run < min_run {
            let forced = min_run.min(len - low);
            sort.insert(low, low + run, low + forced)?;
            run = forced;
        }
        sort.runs.push((low, run));
        sort.collapse()?;
        low += run;
    }
    while sort.runs.len() > 1 {
        let mut at = sort.runs.len() - 2;
        if at > 0 && sort.runs[at - 1].1 < sort.runs[at + 1].1 {
            at -= 1;
        }
        sort.merge_at(at)?;
    }
    Ok(())
}

/// Sorts what `from` and `to` both hold into `to`.
fn merge_sort<T: Copy, E>(from: &mut [T], to: &mut [T], compare: &mut impl FnMut(T, T) -> Result<f64, E>) -> Result<(), E> {
    let (len, middle) = (from.len(), from.len() / 2);
    if middle > 1 {
        merge_sort(&mut to[..middle], &mut from[..middle], compare)?;
    }
    if len - middle > 1 {
        merge_sort(&mut to[middle..], &mut from[middle..], compare)?;
    }
    let (mut left, mut right) = (0, middle);
    for slot in to {
        // The left one unless the right one comes before it: `NaN` counts as equal.
        if left < middle && (right == len || !(compare(from[left], from[right])? > 0.0)) {
            *slot = from[left];
            left += 1;
        } else {
            *slot = from[right];
            right += 1;
        }
    }
    Ok(())
}

/// The shortest run to merge: 32 to 64, so that merges are balanced.
fn min_run(mut len: usize) -> usize {
    let mut odd = 0;
    while len >= 64 {
        odd |= len & 1;
        len >>= 1;
    }
    len + odd
}

/// Where `key` goes in sorted `items`: before those equal to it if `left`, else after them.
/// Looks around `hint` first, in growing steps.
fn gallop<T: Copy, E>(
    less: &mut impl FnMut(T, T) -> Result<bool, E>,
    key: T,
    items: &[T],
    hint: usize,
    left: bool,
) -> Result<usize, E> {
    // Whether `key` goes after `item`.
    let mut after = |item: T| if left { less(item, key) } else { less(key, item).map(|before| !before) };
    let (mut last, mut offset) = (0, 1);
    let (mut low, mut high);
    if after(items[hint])? {
        let most = items.len() - hint;
        while offset < most && after(items[hint + offset])? {
            last = offset;
            offset = offset * 2 + 1;
        }
        (low, high) = (hint + last + 1, hint + offset.min(most));
    } else {
        let most = hint + 1;
        while offset < most && !after(items[hint - offset])? {
            last = offset;
            offset = offset * 2 + 1;
        }
        (low, high) = (hint + 1 - offset.min(most), hint - last);
    }
    while low < high {
        let middle = low + (high - low) / 2;
        if after(items[middle])? {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Ok(high)
}

impl<T: Copy, E, F: FnMut(T, T) -> Result<bool, E>> Sort<'_, T, F> {
    /// The length of the sorted run at `low`. A descending one is reversed.
    fn natural_run(&mut self, low: usize) -> Result<usize, E> {
        let rest = &mut self.items[low..];
        if rest.len() == 1 {
            return Ok(1);
        }
        let descending = (self.less)(rest[1], rest[0])?;
        let mut len = 2;
        while len < rest.len() && (self.less)(rest[len], rest[len - 1])? == descending {
            len += 1;
        }
        if descending {
            rest[..len].reverse();
        }
        Ok(len)
    }

    /// Sorts `low..high`, sorted up to `start` already, finding each place by halving.
    fn insert(&mut self, low: usize, start: usize, high: usize) -> Result<(), E> {
        for at in start..high {
            let item = self.items[at];
            let (mut left, mut right) = (low, at);
            while left < right {
                let middle = left + (right - left) / 2;
                if (self.less)(item, self.items[middle])? {
                    right = middle;
                } else {
                    left = middle + 1;
                }
            }
            self.items.copy_within(left..at, left + 1);
            self.items[left] = item;
        }
        Ok(())
    }

    /// Merges the last runs until each is longer than the two after it together.
    fn collapse(&mut self) -> Result<(), E> {
        while self.runs.len() > 1 {
            let len = |at: usize| self.runs[at].1;
            let holds = |at: usize| at < 2 || len(at - 2) > len(at - 1) + len(at);
            let mut at = self.runs.len() - 2;
            if !holds(at + 1) || !holds(at) {
                if len(at - 1) < len(at + 1) {
                    at -= 1;
                }
            } else if len(at) > len(at + 1) {
                break;
            }
            self.merge_at(at)?;
        }
        Ok(())
    }

    /// Merges runs `at` and `at + 1`.
    fn merge_at(&mut self, at: usize) -> Result<(), E> {
        let ((mut a, mut a_len), (b, mut b_len)) = (self.runs[at], self.runs[at + 1]);
        self.runs[at].1 = a_len + b_len;
        self.runs.remove(at + 1);
        // What is in place already at either end stays.
        let before = gallop(&mut self.less, self.items[b], &self.items[a..a + a_len], 0, false)?;
        a += before;
        a_len -= before;
        if a_len == 0 {
            return Ok(());
        }
        b_len = gallop(&mut self.less, self.items[a + a_len - 1], &self.items[b..b + b_len], b_len - 1, true)?;
        if b_len == 0 {
            return Ok(());
        }
        self.side.clear();
        if a_len <= b_len {
            self.side.extend_from_slice(&self.items[a..a + a_len]);
            self.merge_low(a, b, b_len)
        } else {
            self.side.extend_from_slice(&self.items[b..b + b_len]);
            self.merge_high(a, a_len, b + b_len)
        }
    }

    /// Merges `side` and the `b_len` items at `b` into `to`, where `side` was, from the start.
    fn merge_low(&mut self, mut to: usize, mut b: usize, mut b_len: usize) -> Result<(), E> {
        let Sort { items, less, side, min_gallop, .. } = self;
        let mut side = &side[..];
        let mut gallop_from = *min_gallop;
        items[to] = items[b];
        (to, b, b_len) = (to + 1, b + 1, b_len - 1);
        'merge: while b_len > 0 && side.len() > 1 {
            let (mut a_wins, mut b_wins) = (0, 0);
            while a_wins < gallop_from && b_wins < gallop_from {
                if less(items[b], side[0])? {
                    items[to] = items[b];
                    (to, b, b_len) = (to + 1, b + 1, b_len - 1);
                    (a_wins, b_wins) = (0, b_wins + 1);
                    if b_len == 0 {
                        break 'merge;
                    }
                } else {
                    items[to] = side[0];
                    (to, side) = (to + 1, &side[1..]);
                    (a_wins, b_wins) = (a_wins + 1, 0);
                    if side.len() == 1 {
                        break 'merge;
                    }
                }
            }
            gallop_from += 1;
            loop {
                gallop_from = (gallop_from - 1).max(1);
                *min_gallop = gallop_from;
                a_wins = gallop(less, items[b], side, 0, false)?;
                items[to..to + a_wins].copy_from_slice(&side[..a_wins]);
                (to, side) = (to + a_wins, &side[a_wins..]);
                // None left: the comparisons contradict each other.
                if a_wins > 0 && side.len() <= 1 {
                    break 'merge;
                }
                items[to] = items[b];
                (to, b, b_len) = (to + 1, b + 1, b_len - 1);
                if b_len == 0 {
                    break 'merge;
                }
                b_wins = gallop(less, side[0], &items[b..b + b_len], 0, true)?;
                items.copy_within(b..b + b_wins, to);
                (to, b, b_len) = (to + b_wins, b + b_wins, b_len - b_wins);
                if b_len == 0 {
                    break 'merge;
                }
                items[to] = side[0];
                (to, side) = (to + 1, &side[1..]);
                if side.len() == 1 {
                    break 'merge;
                }
                if a_wins < MIN_GALLOP && b_wins < MIN_GALLOP {
                    break;
                }
            }
            gallop_from += 1;
            *min_gallop = gallop_from;
        }
        // At most one of `side` is left when some of the others are, and it goes last.
        items.copy_within(b..b + b_len, to);
        items[to + b_len..to + b_len + side.len()].copy_from_slice(side);
        Ok(())
    }

    /// Merges the `a_len` items at `a` and `side` so that they end at `to`, where `side`
    /// ended, from the end.
    fn merge_high(&mut self, a: usize, mut a_len: usize, mut to: usize) -> Result<(), E> {
        let Sort { items, less, side, min_gallop, .. } = self;
        let mut side = &side[..];
        let mut gallop_from = *min_gallop;
        (to, a_len) = (to - 1, a_len - 1);
        items[to] = items[a + a_len];
        'merge: while a_len > 0 && side.len() > 1 {
            let (mut a_wins, mut b_wins) = (0, 0);
            while a_wins < gallop_from && b_wins < gallop_from {
                let last = side[side.len() - 1];
                to -= 1;
                if less(last, items[a + a_len - 1])? {
                    a_len -= 1;
                    items[to] = items[a + a_len];
                    (a_wins, b_wins) = (a_wins + 1, 0);
                    if a_len == 0 {
                        break 'merge;
                    }
                } else {
                    items[to] = last;
                    side = &side[..side.len() - 1];
                    (a_wins, b_wins) = (0, b_wins + 1);
                    if side.len() == 1 {
                        break 'merge;
                    }
                }
            }
            gallop_from += 1;
            loop {
                gallop_from = (gallop_from - 1).max(1);
                *min_gallop = gallop_from;
                let keep = gallop(less, side[side.len() - 1], &items[a..a + a_len], a_len - 1, false)?;
                a_wins = a_len - keep;
                to -= a_wins;
                items.copy_within(a + keep..a + a_len, to);
                a_len = keep;
                if a_len == 0 {
                    break 'merge;
                }
                to -= 1;
                items[to] = side[side.len() - 1];
                side = &side[..side.len() - 1];
                if side.len() == 1 {
                    break 'merge;
                }
                let keep = gallop(less, items[a + a_len - 1], side, side.len() - 1, true)?;
                b_wins = side.len() - keep;
                to -= b_wins;
                items[to..to + b_wins].copy_from_slice(&side[keep..]);
                side = &side[..keep];
                if b_wins > 0 && side.len() <= 1 {
                    break 'merge;
                }
                (to, a_len) = (to - 1, a_len - 1);
                items[to] = items[a + a_len];
                if a_len == 0 {
                    break 'merge;
                }
                if a_wins < MIN_GALLOP && b_wins < MIN_GALLOP {
                    break;
                }
            }
            gallop_from += 1;
            *min_gallop = gallop_from;
        }
        // At most one of `side` is left when some of the others are, and it goes first.
        items.copy_within(a..a + a_len, to - a_len);
        to -= a_len + side.len();
        items[to..to + side.len()].copy_from_slice(side);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    /// Numbers of `kinds` kinds in no order, with runs both ways every so often.
    fn mixed(len: usize, kinds: u32, mut seed: u32) -> Vec<(u32, usize)> {
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        (0..len)
            .map(|at| match at / 100 % 4 {
                1 => (at as u32 % kinds, at),
                2 => ((len - at) as u32 % kinds, at),
                _ => (next() % kinds, at),
            })
            .collect()
    }

    #[test]
    fn sorts_as_the_standard_library_does() {
        for len in [0, 1, 2, 3, 31, 63, 64, 65, 127, 500, 1000, 5000] {
            for kinds in [1, 2, 10, 1000, 100_000] {
                for kind in [Kind::Array, Kind::Copy, Kind::Typed] {
                    let mut items = mixed(len, kinds, len as u32 + kinds);
                    let mut expected = items.clone();
                    expected.sort_by_key(|item| item.0);
                    let done = sort(&mut items, kind, |a: (u32, usize), b: (u32, usize)| Ok::<_, Infallible>(f64::from(a.0) - f64::from(b.0)));
                    assert!(done.is_ok());
                    assert_eq!(items, expected, "{len} of {kinds}");
                }
            }
        }
    }

    #[test]
    fn survives_comparisons_that_make_no_sense() {
        let mut seed = 1u32;
        for len in [2, 64, 100, 1000, 3000] {
            for round in 0..60 {
                let kind = [Kind::Array, Kind::Copy, Kind::Typed][round % 3];
                let mut items: Vec<usize> = (0..len).collect();
                let done = sort(&mut items, kind, |_, _| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    Ok::<_, Infallible>(if seed >> 30 == 0 { -1.0 } else { 1.0 })
                });
                assert!(done.is_ok());
                items.sort_unstable();
                assert!(items.into_iter().eq(0..len), "every item is still there once");
            }
        }
        assert_eq!(sort(&mut [3, 2, 1], Kind::Array, |_, _| Err(5)), Err(5));
    }
}

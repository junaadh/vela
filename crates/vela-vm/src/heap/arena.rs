//! Variable-size storage, laid out as Go's heap is.
//!
//! An arena is address space reserved once, so an index into it stays good and growing
//! copies nothing. It is handed out in pages. A chunk of up to a page is in a page of
//! chunks of its size; a larger one has pages of its own. Each size has a free list, which
//! allocation takes from without looking further (Go's `mcache`).
//!
//! A page whose chunks are all free can serve any size again, and free pages beyond what
//! was lately used go back to the system (Go's scavenger). Finding them reads every free
//! list, so it is done before the arena grows, or once that much has been freed since the
//! last time: a program that keeps reusing the same sizes does not pay for it.

use crate::{Fault, RunError};
use bytemuck::Pod;
use std::ops::Range;
use vela_sys::pages::{MOST, Pages};

/// At least the system's page size on every target (16 KiB on Apple's).
const PAGE_BYTES: usize = 16 << 10;
/// A page in no use.
const FREE: u8 = u8::MAX;
/// After a sweep, `reclaim` waits until this many times the arena's size was freed.
const RECLAIM_AFTER: usize = 8;
const MIN_CHUNK: usize = 4;

/// The size class holding `n` elements, and its capacity.
#[inline(always)]
fn size_class(n: usize) -> (usize, usize) {
    let capacity = n.max(MIN_CHUNK).next_power_of_two();
    ((capacity.trailing_zeros() - MIN_CHUNK.trailing_zeros()) as usize, capacity)
}

/// Storage in power-of-two size classes, at least 4 elements each.
pub(crate) struct Chunks<T: Pod> {
    pub(crate) data: Pages<T>,
    /// Free chunks, by size class.
    free: Vec<Vec<u32>>,
    /// The size class each page handed out so far is for, or `FREE`.
    pages: Vec<u8>,
    /// The free pages among them, as runs: first page and length.
    runs: Vec<(u32, u32)>,
    /// Pages whose memory the system has back.
    released: Vec<bool>,
    /// Elements freed since the last `reclaim`.
    freed: usize,
    /// Pages in use, the most there were since the last `reclaim`, and the most before it.
    used: usize,
    peak: usize,
    last_peak: usize,
}

impl<T: Pod> Default for Chunks<T> {
    fn default() -> Self {
        Chunks {
            data: Pages::default(),
            free: Vec::new(),
            pages: Vec::new(),
            runs: Vec::new(),
            released: Vec::new(),
            freed: 0,
            used: 0,
            peak: 0,
            last_peak: 0,
        }
    }
}

impl<T: Pod> Chunks<T> {
    /// Elements in a page.
    pub(crate) const PAGE: usize = PAGE_BYTES / size_of::<T>();

    pub(crate) fn clear(&mut self) {
        self.free.iter_mut().for_each(Vec::clear);
        self.pages.clear();
        self.runs.clear();
        (self.freed, self.used, self.peak, self.last_peak) = (0, 0, 0, 0);
    }

    /// A chunk with room for `n`: its start and capacity. What it holds is unspecified.
    #[inline(always)]
    pub(crate) fn alloc(&mut self, n: usize) -> Result<(u32, u32), RunError> {
        match self.try_alloc(n) {
            Some(chunk) => Ok(chunk),
            None => self.alloc_page(n),
        }
    }

    /// `alloc` when no chunk of the size is free: from new pages.
    #[cold]
    #[inline(never)]
    fn alloc_page(&mut self, n: usize) -> Result<(u32, u32), RunError> {
        let (class, capacity) = size_class(n);
        let start = self.take_pages(capacity.div_ceil(Self::PAGE), class as u8)? * Self::PAGE;
        if capacity < Self::PAGE {
            // Taken from the end: the lowest address next.
            let rest = (start + capacity..start + Self::PAGE).step_by(capacity).rev();
            self.free_list(class).extend(rest.map(|start| start as u32));
        }
        Ok((start as u32, capacity as u32))
    }

    /// `alloc` from the free list only: small enough for a threaded handler.
    #[inline(always)]
    pub(crate) fn try_alloc(&mut self, n: usize) -> Option<(u32, u32)> {
        let (class, capacity) = size_class(n);
        let start = self.free.get_mut(class).and_then(Vec::pop)?;
        Some((start, capacity as u32))
    }

    /// How far `start` is into its chunk, of which `capacity`, more than half, follows:
    /// a chunk lies at a multiple of its size, or of a page's.
    pub(crate) fn trimmed(start: u32, capacity: u32) -> u32 {
        let (_, capacity) = size_class(capacity as usize);
        start & (capacity.min(Self::PAGE) - 1) as u32
    }

    /// Frees a chunk. `start` may be anywhere in its first half and first page, and
    /// `capacity` what follows, if that is more than half.
    #[inline(always)]
    pub(crate) fn release(&mut self, start: u32, capacity: u32) {
        // Whole, as most are: it starts where its chunk does.
        let (class, whole) = size_class(capacity as usize);
        if whole == capacity as usize
            && let Some(free) = self.free.get_mut(class)
        {
            free.push(start);
            self.freed += whole;
            return;
        }
        self.release_trimmed(start, capacity);
    }

    #[inline(never)]
    fn release_trimmed(&mut self, start: u32, capacity: u32) {
        let before = Self::trimmed(start, capacity);
        let (class, capacity) = size_class(capacity as usize);
        self.free_list(class).push(start - before);
        self.freed += capacity;
    }

    fn free_list(&mut self, class: usize) -> &mut Vec<u32> {
        if self.free.len() <= class {
            self.free.resize_with(class + 1, Vec::new);
        }
        &mut self.free[class]
    }

    /// `count` pages in a row, for chunks of `class`: the first one's number.
    fn take_pages(&mut self, count: usize, class: u8) -> Result<usize, RunError> {
        const FULL: RunError = RunError::Fault(Fault::HeapExhausted);
        let mut run = self.run_of(count);
        // Rather than grow, look for empty pages, if enough was freed to be worth it or
        // the arena cannot grow.
        let full = self.pages.len() + count > MOST / Self::PAGE;
        if run.is_none() && (full || self.freed > self.pages.len() * Self::PAGE / 4) {
            self.reclaim();
            run = self.run_of(count);
        }
        let first = match run {
            Some(at) => {
                let (first, len) = self.runs[at];
                if len as usize == count {
                    self.runs.swap_remove(at);
                } else {
                    self.runs[at] = (first + count as u32, len - count as u32);
                }
                first as usize
            }
            None => {
                if self.data.is_empty() {
                    // An index is a `u32`.
                    self.data = Pages::reserve(MOST, 1 << 20).map_err(|_| FULL)?;
                }
                let first = self.pages.len();
                if !self.data.grow((first + count) * Self::PAGE) {
                    return Err(FULL);
                }
                self.pages.resize(first + count, FREE);
                if self.released.len() < first + count {
                    self.released.resize(first + count, false);
                }
                first
            }
        };
        let taken = first..first + count;
        self.pages[taken.clone()].fill(class);
        if self.released[taken.clone()].contains(&true) {
            self.released[taken.clone()].fill(false);
            self.data.reuse(Self::elements(taken));
        }
        self.used += count;
        self.peak = self.peak.max(self.used);
        Ok(first)
    }

    fn run_of(&self, count: usize) -> Option<usize> {
        self.runs.iter().rposition(|&(_, len)| len as usize >= count)
    }

    fn elements(pages: Range<usize>) -> Range<usize> {
        pages.start * Self::PAGE..pages.end * Self::PAGE
    }

    /// Bytes in the pages that are not in use, whether handed out before or not.
    pub(crate) fn room(&self) -> usize {
        (MOST - self.used * Self::PAGE).saturating_mul(size_of::<T>())
    }

    /// Bytes in pages that are in use, free chunks included.
    pub(crate) fn page_bytes(&self) -> usize {
        self.used * Self::PAGE * size_of::<T>()
    }

    /// Bytes in chunks that are not free.
    pub(crate) fn live_bytes(&self) -> usize {
        let free: usize = self.free.iter().enumerate().map(|(class, list)| list.len() * (MIN_CHUNK << class)).sum();
        (self.used * Self::PAGE - free) * size_of::<T>()
    }

    /// After a sweep: `reclaim`, when enough was freed since the last one to pay for it.
    pub(crate) fn swept(&mut self) {
        if self.freed > self.pages.len() * Self::PAGE * RECLAIM_AFTER {
            self.reclaim();
        }
    }

    /// Takes back the pages with nothing in them, and gives the system those that should
    /// not be needed soon. Touches free chunks only, so it may run between any two calls.
    fn reclaim(&mut self) {
        self.freed = 0;
        let mut free_in = vec![0u16; self.pages.len()];
        for (class, list) in self.free.iter_mut().enumerate() {
            let capacity = MIN_CHUNK << class;
            if capacity >= Self::PAGE {
                for start in list.drain(..) {
                    let first = start as usize / Self::PAGE;
                    self.pages[first..first + capacity / Self::PAGE].fill(FREE);
                }
                continue;
            }
            for &start in &*list {
                free_in[start as usize / Self::PAGE] += 1;
            }
            let whole = (Self::PAGE / capacity) as u16;
            list.retain(|&start| {
                let page = start as usize / Self::PAGE;
                if free_in[page] == whole {
                    self.pages[page] = FREE;
                }
                free_in[page] != whole
            });
        }
        // Past the last page in use, they are as if never handed out.
        let end = self.pages.iter().rposition(|&class| class != FREE).map_or(0, |last| last + 1);
        let spare = end..self.released.len();
        self.pages.truncate(end);
        self.runs.clear();
        for (page, _) in self.pages.iter().enumerate().filter(|&(_, &class)| class == FREE) {
            match self.runs.last_mut() {
                Some((first, len)) if (*first + *len) as usize == page => *len += 1,
                _ => self.runs.push((page as u32, 1)),
            }
        }
        self.used = end - self.runs.iter().map(|&(_, len)| len as usize).sum::<usize>();

        let wanted = self.peak.max(self.last_peak);
        self.last_peak = std::mem::replace(&mut self.peak, self.used);
        // Free pages to keep, the lowest first. A tenth more than was needed, as in Go.
        let mut keep = (wanted + wanted / 10).saturating_sub(self.used);
        let free = self.runs.iter().map(|&(first, len)| first as usize..(first + len) as usize).chain([spare]);
        for run in free {
            let kept = keep.min(run.len());
            keep -= kept;
            let given = run.start + kept..run.end;
            if self.released[given.clone()].contains(&false) {
                self.released[given.clone()].fill(true);
                self.data.release(Self::elements(given));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounting_tracks_reuse_across_size_classes() {
        let mut chunks = Chunks::<u16>::default();
        let small = chunks.alloc(0).unwrap();
        let large = chunks.alloc(17).unwrap();
        assert_eq!(chunks.live_bytes(), (4 + 32) * 2);
        chunks.release(small.0, small.1);
        chunks.release(large.0, large.1);
        assert_eq!(chunks.live_bytes(), 0);
        assert_eq!(chunks.try_alloc(24), Some(large));
        assert_eq!(chunks.live_bytes(), 32 * 2);
        chunks.clear();
        assert_eq!(chunks.live_bytes(), 0);
    }

    #[test]
    fn empty_pages_serve_other_sizes() {
        let mut chunks = Chunks::<u64>::default();
        let kept = chunks.alloc(4).unwrap();
        chunks.data[kept.0 as usize..][..4].fill(1);
        let small: Vec<_> = (0..10_000).map(|_| chunks.alloc(4).unwrap()).collect();
        let pages = chunks.pages.len();
        small.into_iter().for_each(|(start, capacity)| chunks.release(start, capacity));
        chunks.reclaim();
        assert_eq!((chunks.used, chunks.live_bytes()), (1, 32));
        // Larger than a page, and where the small ones were.
        let large = chunks.alloc(5000).unwrap();
        chunks.data[large.0 as usize..][..8192].fill(2);
        assert_eq!(chunks.data[kept.0 as usize..][..4], [1; 4]);
        assert!(chunks.pages.len() <= pages);
    }

    #[test]
    fn freed_space_is_used_before_growing() {
        let mut chunks = Chunks::<u64>::default();
        let small: Vec<_> = (0..50_000).map(|_| chunks.alloc(4).unwrap()).collect();
        let pages = chunks.pages.len();
        small.into_iter().for_each(|(start, capacity)| chunks.release(start, capacity));
        // Another size, with no sweep in between.
        for _ in 0..1000 {
            chunks.alloc(64).unwrap();
        }
        assert!(chunks.pages.len() <= pages);
        assert_eq!(chunks.live_bytes(), 1000 * 64 * 8);
    }

    #[test]
    fn reusing_one_size_does_not_reclaim_each_time() {
        let mut chunks = Chunks::<u64>::default();
        for round in 1..=RECLAIM_AFTER {
            let held: Vec<_> = (0..4096).map(|_| chunks.alloc(4).unwrap()).collect();
            held.into_iter().for_each(|(start, capacity)| chunks.release(start, capacity));
            chunks.swept();
            assert_eq!(chunks.freed, round * 4096 * 4);
        }
        let (start, capacity) = chunks.alloc(4).unwrap();
        chunks.release(start, capacity);
        chunks.swept();
        assert_eq!((chunks.freed, chunks.used), (0, 0));
    }

    #[test]
    fn unneeded_pages_go_back_and_are_reused() {
        let mut chunks = Chunks::<u64>::default();
        let big = chunks.alloc(1 << 20).unwrap();
        chunks.data[..1 << 20].fill(3);
        chunks.release(big.0, big.1);
        for _ in 0..3 {
            chunks.reclaim();
        }
        assert!(chunks.released.iter().all(|&released| released));
        let again = chunks.alloc(1 << 20).unwrap();
        chunks.data[again.0 as usize..][..1 << 20].fill(4);
        assert!(chunks.released.iter().all(|&released| !released));
        assert!(chunks.data[again.0 as usize..][..1 << 20].iter().all(|&item| item == 4));
    }

    #[test]
    fn chunks_never_overlap() {
        let mut chunks = Chunks::<u32>::default();
        let mut held: Vec<(u32, u32, u32)> = Vec::new();
        let mut seed = 1u32;
        for step in 1..40_000u32 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if seed >> 30 == 0 && !held.is_empty() {
                let (start, capacity, tag) = held.swap_remove(seed as usize % held.len());
                assert!(chunks.data[start as usize..][..capacity as usize].iter().all(|&item| item == tag));
                chunks.release(start, capacity);
            } else {
                let (start, capacity) = chunks.alloc(1 << (seed >> 16 & 15) >> (seed >> 8 & 7)).unwrap();
                chunks.data[start as usize..][..capacity as usize].fill(step);
                held.push((start, capacity, step));
            }
            if step % 5000 == 0 {
                for (start, capacity, _) in held.drain(..held.len() * 3 / 4) {
                    chunks.release(start, capacity);
                }
                chunks.reclaim();
                let live: usize = held.iter().map(|&(_, capacity, _)| capacity as usize * 4).sum();
                assert_eq!(chunks.live_bytes(), live);
            }
        }
    }
}

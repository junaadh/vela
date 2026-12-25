//! Histograms of `node:perf_hooks` (`vela:node/histogram`): HdrHistogram_c, and what Node's
//! src/histogram.cc (v26.12.1, MIT: see `LICENSE`) computes from one. [crate::loop_delay] fills
//! those of `monitorEventLoopDelay`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use vela_host::{Registry, Resolver, Typed};
use vela_sys::math::{erfc, ln_gamma};
use vela_sys::process::now;
use vela_vm::{BigInt, Cx, JsValue, Throw, TypedArray};

/// HdrHistogram_c's `hdr_histogram`: counts of values in buckets that keep `figures` digits.
#[derive(Clone)]
struct Hdr {
    lowest: i64,
    highest: i64,
    figures: i32,
    unit_magnitude: u32,
    half_count_magnitude: u32,
    half_count: i32,
    sub_bucket_count: i32,
    sub_bucket_mask: i64,
    min: i64,
    max: i64,
    /// Only an imported histogram has one.
    index_offset: i32,
    conversion_ratio: f64,
    total: i64,
    counts: Vec<i64>,
}

impl Hdr {
    fn new(lowest: i64, highest: i64, figures: i32) -> Option<Hdr> {
        if lowest < 1 || !(1..=5).contains(&figures) || lowest.checked_mul(2).is_none_or(|least| least > highest) {
            return None;
        }
        let single_unit = 2 * 10i64.pow(figures as u32);
        let count_magnitude = single_unit.ilog2() + u32::from(!(single_unit as u64).is_power_of_two());
        let half_count_magnitude = count_magnitude.max(1) - 1;
        let unit_magnitude = lowest.ilog2();
        if unit_magnitude + half_count_magnitude > 61 {
            return None;
        }
        let sub_bucket_count = 1i32 << (half_count_magnitude + 1);
        let mut buckets = 1;
        let mut untrackable = i64::from(sub_bucket_count) << unit_magnitude;
        while untrackable <= highest {
            buckets += 1;
            if untrackable > i64::MAX / 2 {
                break;
            }
            untrackable <<= 1;
        }
        let half_count = sub_bucket_count / 2;
        Some(Hdr {
            lowest,
            highest,
            figures,
            unit_magnitude,
            half_count_magnitude,
            half_count,
            sub_bucket_count,
            sub_bucket_mask: i64::from(sub_bucket_count - 1) << unit_magnitude,
            min: i64::MAX,
            max: 0,
            index_offset: 0,
            conversion_ratio: 1.0,
            total: 0,
            counts: vec![0; (buckets + 1) * half_count as usize],
        })
    }

    fn len(&self) -> usize {
        self.counts.len()
    }

    fn bucket(&self, value: i64) -> i32 {
        let ceiling = 64 - (value | self.sub_bucket_mask).leading_zeros();
        ceiling as i32 - self.unit_magnitude as i32 - (self.half_count_magnitude as i32 + 1)
    }

    fn sub_bucket(&self, value: i64, bucket: i32) -> i32 {
        (value >> (bucket as u32 + self.unit_magnitude)) as i32
    }

    /// Where `value` is counted, if it can be.
    fn index_of(&self, value: i64) -> Option<usize> {
        if value < 0 {
            return None;
        }
        let bucket = self.bucket(value);
        let base = (bucket + 1) << self.half_count_magnitude;
        let index = base + self.sub_bucket(value, bucket) - self.half_count;
        usize::try_from(index).ok().filter(|&index| index < self.len())
    }

    fn place(&self, index: usize) -> usize {
        if self.index_offset == 0 {
            return index;
        }
        let len = self.len() as i64;
        let place = index as i64 - i64::from(self.index_offset);
        (if place < 0 { place + len } else if place >= len { place - len } else { place }) as usize
    }

    fn count(&self, index: usize) -> i64 {
        self.counts[self.place(index)]
    }

    /// The least value counted at `index`.
    fn value_at(&self, index: usize) -> i64 {
        let index = index as i32;
        let mut bucket = (index >> self.half_count_magnitude) - 1;
        let mut sub_bucket = (index & (self.half_count - 1)) + self.half_count;
        if bucket < 0 {
            sub_bucket -= self.half_count;
            bucket = 0;
        }
        i64::from(sub_bucket).wrapping_shl(bucket as u32 + self.unit_magnitude)
    }

    /// How many values are counted together with `value`.
    fn range(&self, value: i64) -> i64 {
        let bucket = self.bucket(value);
        let adjusted = bucket + i32::from(self.sub_bucket(value, bucket) >= self.sub_bucket_count);
        1i64.wrapping_shl(self.unit_magnitude + adjusted as u32)
    }

    fn lowest_of(&self, value: i64) -> i64 {
        let bucket = self.bucket(value);
        i64::from(self.sub_bucket(value, bucket)) << (bucket as u32 + self.unit_magnitude)
    }

    fn highest_of(&self, value: i64) -> i64 {
        self.lowest_of(value).wrapping_add(self.range(value)).wrapping_sub(1)
    }

    fn median_of(&self, value: i64) -> i64 {
        self.lowest_of(value).wrapping_add(self.range(value) >> 1)
    }

    fn min(&self) -> i64 {
        if self.count(0) > 0 {
            0
        } else if self.min == i64::MAX {
            i64::MAX
        } else {
            self.lowest_of(self.min)
        }
    }

    fn max(&self) -> i64 {
        if self.max == 0 { 0 } else { self.highest_of(self.max) }
    }

    fn record(&mut self, value: i64, count: i64) -> bool {
        let Some(index) = self.index_of(value).filter(|_| value <= self.highest) else { return false };
        let place = self.place(index);
        self.counts[place] = self.counts[place].wrapping_add(count);
        self.total = self.total.wrapping_add(count);
        if value != 0 {
            self.min = self.min.min(value);
        }
        self.max = self.max.max(value);
        true
    }

    /// Also counts what a stall of `value` kept from being recorded every `expected`.
    fn record_corrected(&mut self, value: i64, expected: i64) -> bool {
        if !self.record(value, 1) {
            return false;
        }
        if expected <= 0 || value <= expected {
            return true;
        }
        let mut missing = value - expected;
        while missing >= expected {
            if !self.record(missing, 1) {
                return false;
            }
            missing -= expected;
        }
        true
    }

    fn reset(&mut self) {
        self.total = 0;
        self.min = i64::MAX;
        self.max = 0;
        self.counts.fill(0);
    }

    /// Finds the total, the least and the greatest value again, from the counts.
    fn recount(&mut self) {
        let (mut total, mut first, mut last) = (0i64, None, None);
        for index in 0..self.len() {
            let count = self.count(index);
            if count > 0 {
                total += count;
                last = Some(index);
                if first.is_none() && index != 0 {
                    first = Some(index);
                }
            }
        }
        self.max = last.map_or(0, |index| self.highest_of(self.value_at(index)));
        self.min = first.map_or(i64::MAX, |index| self.value_at(index));
        self.total = total;
    }

    /// The indexes that count something, up to the last: `(least value, count, count so far)`.
    fn recorded(&self) -> impl Iterator<Item = (i64, i64, i64)> + '_ {
        let mut so_far = 0;
        (0..self.len())
            .map_while(move |index| {
                if so_far >= self.total {
                    return None;
                }
                let count = self.count(index);
                so_far += count;
                Some((index, count, so_far))
            })
            .filter(|&(_, count, _)| count != 0)
            .map(|(index, count, so_far)| (self.value_at(index), count, so_far))
    }

    fn mean(&self) -> f64 {
        let sum: f64 = self.recorded().map(|(value, count, _)| count as f64 * self.median_of(value) as f64).sum();
        sum / self.total as f64
    }

    fn stddev(&self) -> f64 {
        let mean = self.mean();
        let squares: f64 = self
            .recorded()
            .map(|(value, count, _)| {
                let off = self.median_of(value) as f64 - mean;
                off * off * count as f64
            })
            .sum();
        (squares / self.total as f64).sqrt()
    }

    fn count_at_percentile(&self, percentile: f64) -> i64 {
        ((percentile.min(100.0) / 100.0 * self.total as f64 + 0.5) as i64).max(1)
    }

    fn at_percentile(&self, percentile: f64) -> i64 {
        let wanted = self.count_at_percentile(percentile);
        let mut so_far = 0;
        let index = self.counts.iter().position(|count| {
            so_far += count;
            so_far >= wanted
        });
        let value = index.map_or(0, |index| self.value_at(index));
        if percentile == 0.0 { self.lowest_of(value) } else { self.highest_of(value) }
    }

    /// The values at `percentiles`, which are sorted.
    fn at_percentiles(&self, percentiles: &[f64]) -> Vec<i64> {
        if self.total == 0 {
            return vec![0; percentiles.len()];
        }
        let mut values: Vec<i64> = percentiles.iter().map(|&percentile| self.count_at_percentile(percentile)).collect();
        let (mut so_far, mut next) = (0, 0);
        for (index, count) in self.counts.iter().enumerate() {
            so_far += count;
            while next < values.len() && so_far >= values[next] {
                values[next] = self.highest_of(self.value_at(index));
                next += 1;
            }
            if next == values.len() {
                break;
            }
        }
        values
    }

    /// Each percentile with its value: a step per half of what is left to 100.
    fn percentiles(&self) -> Vec<(f64, i64)> {
        let mut steps = Vec::new();
        let mut next = 0.0;
        let mut last = 0;
        for index in 0..self.len() {
            if last >= self.total {
                break;
            }
            let count = self.count(index);
            last += count;
            let current = 100.0 * last as f64 / self.total as f64;
            // All of the last value's are one step, then 100.
            while count != 0 && next <= current {
                steps.push((next, self.value_at(index)));
                let halves = ((100.0 / (100.0 - next)).ln() / 2f64.ln()) as i64 + 1;
                next += 100.0 / 2f64.powf(halves as f64);
                if last >= self.total {
                    break;
                }
            }
        }
        let end = steps.last().map_or(0, |&(_, value)| value);
        steps.push((100.0, end));
        steps
    }

    /// Counts by levels: the first ends at `first`, and `next` gives the end after one.
    fn levels(&self, first: i64, next: impl Fn(i64) -> i64) -> Vec<(i64, i64)> {
        let mut levels = Vec::new();
        let (mut level, mut bound) = (first, self.lowest_of(first));
        // What libhdr's iterator has read: how many indexes, the last's value and their counts.
        let (mut read, mut value, mut so_far) = (0usize, 0i64, 0i64);
        loop {
            let more = so_far < self.total || (read <= self.len() && self.value_at(read) > bound);
            if !more {
                return levels;
            }
            let mut added = 0;
            while value < bound {
                if read >= self.len() {
                    levels.push((value, added));
                    return levels;
                }
                let count = self.count(read);
                value = self.value_at(read);
                read += 1;
                added += count;
                so_far += count;
            }
            levels.push((value, added));
            level = next(level);
            bound = self.lowest_of(level);
        }
    }

    fn same_layout(&self, other: &Hdr) -> bool {
        (self.len(), self.lowest, self.highest, self.figures) == (other.len(), other.lowest, other.highest, other.figures)
    }

    fn bytes(&self) -> usize {
        size_of::<Hdr>() + self.len() * size_of::<i64>()
    }
}

struct Bucket {
    value: f64,
    resolution: f64,
    count: i64,
    /// This one's count and those before.
    up_to: i64,
}

struct Buckets {
    buckets: Vec<Bucket>,
    total: i64,
}

/// Node's `Histogram`.
pub(crate) struct Histogram {
    hdr: Hdr,
    previous: u64,
    exceeds: u64,
    /// How often recorded values were taken out.
    resets: u64,
    alpha: f64,
    ewma_mean: f64,
    ewma_variance: f64,
    ewma_started: bool,
    threshold: i64,
    ewma_error_rate: f64,
    /// For `qrde`, until something is recorded.
    buckets: Option<Arc<Buckets>>,
}

/// What a handle in JavaScript carries. The structured clone of one shares it.
pub(crate) type Shared = Rc<RefCell<Histogram>>;

impl Histogram {
    fn new(lowest: i64, highest: i64, figures: i32, half_life: f64, threshold: i64) -> Option<Histogram> {
        let alpha = if half_life > 0.0 { 1.0 - (-(2f64.ln()) / half_life).exp() } else { 0.0 };
        Some(Histogram::of(Hdr::new(lowest, highest, figures)?, alpha, threshold))
    }

    fn of(hdr: Hdr, alpha: f64, threshold: i64) -> Histogram {
        Histogram {
            hdr,
            previous: 0,
            exceeds: 0,
            resets: 0,
            alpha,
            ewma_mean: 0.0,
            ewma_variance: 0.0,
            ewma_started: false,
            threshold,
            ewma_error_rate: 0.0,
            buckets: None,
        }
    }

    fn snapshot(&self) -> Histogram {
        Histogram { hdr: self.hdr.clone(), buckets: None, ..*self }
    }

    fn note(&mut self, recorded: bool, value: i64) {
        if !recorded {
            self.exceeds += 1;
            return;
        }
        self.buckets = None;
        if self.alpha <= 0.0 {
            return;
        }
        let value = value as f64;
        let exceeded = if value > self.threshold as f64 { 1.0 } else { 0.0 };
        if !self.ewma_started {
            self.ewma_mean = value;
            self.ewma_variance = 0.0;
            self.ewma_started = true;
            if self.threshold > 0 {
                self.ewma_error_rate = exceeded;
            }
            return;
        }
        let off = value - self.ewma_mean;
        self.ewma_mean += self.alpha * off;
        self.ewma_variance = (1.0 - self.alpha) * (self.ewma_variance + self.alpha * off * off);
        if self.threshold > 0 {
            self.ewma_error_rate += self.alpha * (exceeded - self.ewma_error_rate);
        }
    }

    pub(crate) fn record(&mut self, value: i64) {
        let recorded = self.hdr.record(value, 1);
        self.note(recorded, value);
    }

    fn record_corrected(&mut self, value: i64, expected: i64) {
        let recorded = self.hdr.record_corrected(value, expected);
        self.note(recorded, value);
    }

    /// Records the time since the last call.
    pub(crate) fn record_delta(&mut self) {
        let time = now();
        if self.previous > 0 {
            self.record(time.saturating_sub(self.previous) as i64);
        }
        self.previous = time;
    }

    pub(crate) fn reset(&mut self) {
        self.hdr.reset();
        self.buckets = None;
        self.resets += 1;
        self.exceeds = 0;
        self.previous = 0;
        self.ewma_mean = 0.0;
        self.ewma_variance = 0.0;
        self.ewma_error_rate = 0.0;
        self.ewma_started = false;
    }

    /// How many values did not fit.
    fn add(&mut self, other: &Histogram) -> i64 {
        self.exceeds += other.exceeds;
        self.previous = self.previous.max(other.previous);
        self.buckets = None;
        let mut dropped = 0;
        for (value, count, _) in other.hdr.recorded() {
            if !self.hdr.record(value, count) {
                dropped += count;
            }
        }
        dropped
    }

    /// How many values of `other` there were not.
    fn subtract(&mut self, other: &Histogram) -> i64 {
        let mut dropped = 0;
        for (count, taken) in self.hdr.counts.iter_mut().zip(&other.hdr.counts) {
            let left = *count - taken;
            dropped += (-left).max(0);
            *count = left.max(0);
        }
        self.hdr.recount();
        self.buckets = None;
        self.resets += 1;
        self.exceeds = self.exceeds.saturating_sub(other.exceeds);
        dropped
    }

    /// What was recorded since `other`, an earlier copy, or a [DiffError].
    fn diff(&self, other: &Histogram) -> Result<Histogram, DiffError> {
        if !self.hdr.same_layout(&other.hdr) || self.hdr.index_offset != other.hdr.index_offset {
            return Err(DiffError::Incompatible);
        }
        if self.resets != other.resets {
            return Err(DiffError::Reset);
        }
        let exceeds = self.exceeds.checked_sub(other.exceeds).ok_or(DiffError::NotEarlier)?;
        let mut hdr = self.hdr.clone();
        for (count, taken) in hdr.counts.iter_mut().zip(&other.hdr.counts) {
            if *count < *taken {
                return Err(DiffError::NotEarlier);
            }
            *count -= taken;
        }
        hdr.recount();
        Ok(Histogram { exceeds, ..Histogram::of(hdr, 0.0, 0) })
    }

    fn cdf(&self, value: i64) -> f64 {
        let total = self.hdr.total;
        if total == 0 {
            return 0.0;
        }
        let mut so_far = 0;
        for index in 0..self.hdr.len() {
            so_far += self.hdr.count(index);
            if self.hdr.highest_of(self.hdr.value_at(index)) >= value {
                return so_far as f64 / total as f64;
            }
            if so_far >= total {
                break;
            }
        }
        1.0
    }

    /// The sums of the squares, and of the `power`s, of how far values are from the mean, by count.
    fn moments(&self, power: i32) -> (f64, f64) {
        let mean = self.hdr.mean();
        let n = self.hdr.total as f64;
        let (mut second, mut higher) = (0.0, 0.0);
        for (value, count, _) in self.hdr.recorded() {
            let off = self.hdr.median_of(value) as f64 - mean;
            let square = off * off;
            second += count as f64 * square;
            higher += count as f64 * square * if power == 3 { off } else { square };
        }
        (second / n, higher / n)
    }

    fn skewness(&self) -> f64 {
        if self.hdr.total < 3 {
            return 0.0;
        }
        let (variance, third) = self.moments(3);
        if variance == 0.0 { 0.0 } else { third / (variance * variance.sqrt()) }
    }

    fn kurtosis(&self) -> f64 {
        if self.hdr.total < 4 {
            return 0.0;
        }
        let (variance, fourth) = self.moments(4);
        if variance == 0.0 { 0.0 } else { fourth / (variance * variance) - 3.0 }
    }

    /// The variance of a sample: libhdr's is that of the whole population.
    fn sample_variance(&self) -> f64 {
        let (stddev, n) = (self.hdr.stddev(), self.hdr.total);
        stddev * stddev * n as f64 / (n - 1) as f64
    }

    /// The mean, and the interval it is in.
    fn mean_ci(&self, confidence: f64) -> [f64; 3] {
        let count = self.hdr.total;
        let mean = self.hdr.mean();
        if count < 2 {
            return [mean, f64::NAN, f64::NAN];
        }
        if self.hdr.stddev() == 0.0 {
            return [mean; 3];
        }
        let error = (self.sample_variance() / count as f64).sqrt();
        let margin = student_t_upper_quantile((1.0 - confidence) / 2.0, (count - 1) as f64) * error;
        [mean, mean - margin, mean + margin]
    }

    /// The value at a percentile, and the interval it is in.
    fn percentile_ci(&self, percentile: f64, confidence: f64) -> [f64; 3] {
        let value = self.hdr.at_percentile(percentile);
        let n = self.hdr.total;
        if n < 2 {
            return [value as f64; 3];
        }
        let p = percentile / 100.0;
        let tail = (1.0 - confidence) / 2.0;
        let (mut low, mut high) = (0, n);
        while low < high {
            let middle = low + (high - low + 1) / 2;
            if binomial_cdf(middle - 1, n, p) <= tail { low = middle } else { high = middle - 1 }
        }
        let lower = self.hdr.at_percentile(low as f64 / n as f64 * 100.0);
        (low, high) = (0, n);
        while low < high {
            let middle = low + (high - low) / 2;
            if binomial_cdf(middle - 1, n, p) >= 1.0 - tail { high = middle } else { low = middle + 1 }
        }
        let upper = self.hdr.at_percentile(low as f64 / n as f64 * 100.0);
        [value as f64, lower as f64, upper as f64]
    }

    fn buckets(&mut self, keep: bool) -> Arc<Buckets> {
        if let Some(buckets) = self.buckets.as_ref().filter(|_| keep) {
            return buckets.clone();
        }
        let hdr = &self.hdr;
        let buckets = hdr
            .recorded()
            .map(|(value, count, up_to)| Bucket {
                value: hdr.median_of(value) as f64,
                resolution: hdr.range(value) as f64,
                count,
                up_to,
            })
            .collect();
        let buckets = Arc::new(Buckets { buckets, total: hdr.total });
        if keep {
            self.buckets = Some(buckets.clone());
        }
        buckets
    }
}

#[derive(Clone, Copy)]
enum DiffError {
    Incompatible = 1,
    /// Values were taken out since.
    Reset = 2,
    NotEarlier = 3,
}

/// The counts of two histograms, index by index.
fn pairs<'a>(a: &'a Hdr, b: &'a Hdr) -> impl Iterator<Item = (i64, i64)> + 'a {
    let at = |hdr: &Hdr, index| hdr.counts.get(index).copied().unwrap_or(0);
    (0..a.len().max(b.len())).map(move |index| (at(a, index), at(b, index)))
}

fn ks_test(a: &Hdr, b: &Hdr) -> f64 {
    if a.total == 0 || b.total == 0 {
        return 0.0;
    }
    let (mut in_a, mut in_b, mut most) = (0, 0, 0f64);
    for (count_a, count_b) in pairs(a, b) {
        in_a += count_a;
        in_b += count_b;
        most = most.max((in_a as f64 / a.total as f64 - in_b as f64 / b.total as f64).abs());
    }
    most
}

/// Welch's t-test: t, the degrees of freedom, p, and the interval of the difference of the means.
fn welch_test(a: &Histogram, b: &Histogram, confidence: f64) -> [f64; 5] {
    const SAME: [f64; 5] = [0.0, 0.0, 1.0, 0.0, 0.0];
    let (n1, n2) = (a.hdr.total, b.hdr.total);
    if n1 < 2 || n2 < 2 {
        return SAME;
    }
    let error1 = a.sample_variance() / n1 as f64;
    let error2 = b.sample_variance() / n2 as f64;
    let error = error1 + error2;
    if error == 0.0 {
        return SAME;
    }
    let difference = a.hdr.mean() - b.hdr.mean();
    let t = difference / error.sqrt();
    let freedom = error * error / (error1 * error1 / (n1 - 1) as f64 + error2 * error2 / (n2 - 1) as f64);
    let p = 2.0 * student_t_cdf(-t.abs(), freedom);
    let margin = student_t_upper_quantile((1.0 - confidence) / 2.0, freedom) * error.sqrt();
    [t, freedom, p, difference - margin, difference + margin]
}

/// How many pairs have the greater value in `a`, and how many have the same.
fn concordance(a: &Hdr, b: &Hdr) -> (f64, f64) {
    let (mut below, mut concordant, mut tied) = (0i64, 0.0, 0.0);
    for (count_a, count_b) in pairs(a, b) {
        concordant += count_a as f64 * below as f64;
        tied += count_a as f64 * count_b as f64;
        below += count_b;
    }
    (concordant, tied)
}

/// The Mann-Whitney U test: U, the z-score and p.
fn mann_whitney_test(a: &Hdr, b: &Hdr) -> [f64; 3] {
    if a.total == 0 || b.total == 0 {
        return [0.0, 0.0, 1.0];
    }
    let (concordant, tied) = concordance(a, b);
    let u = concordant + 0.5 * tied;
    let (n1, n2) = (a.total as f64, b.total as f64);
    let n = n1 + n2;
    let ties = pairs(a, b).map(|(x, y)| (x + y) as f64).filter(|&t| t > 1.0).fold(0.0, |sum, t| sum + (t * t * t - t));
    let variance = (n1 * n2 / 12.0) * (n + 1.0 - ties / (n * (n - 1.0)));
    if variance <= 0.0 {
        return [u, 0.0, 1.0];
    }
    let z = (u - n1 * n2 / 2.0) / variance.sqrt();
    [u, z, 2.0 * normal_cdf(-z.abs())]
}

fn cohens_d(a: &Histogram, b: &Histogram) -> f64 {
    let (n1, n2) = (a.hdr.total, b.hdr.total);
    if n1 < 2 || n2 < 2 {
        return 0.0;
    }
    let squares = (n1 - 1) as f64 * a.sample_variance() + (n2 - 1) as f64 * b.sample_variance();
    let pooled = (squares / (n1 + n2 - 2) as f64).sqrt();
    if pooled == 0.0 { 0.0 } else { (a.hdr.mean() - b.hdr.mean()) / pooled }
}

fn cliffs_d(a: &Hdr, b: &Hdr) -> f64 {
    if a.total == 0 || b.total == 0 {
        return 0.0;
    }
    let (concordant, tied) = concordance(a, b);
    let all = a.total as f64 * b.total as f64;
    (concordant - (all - concordant - tied)) / all
}

/// The continued fraction of the incomplete beta function, by Lentz's method.
fn beta_fraction(a: f64, b: f64, x: f64) -> f64 {
    const LEAST: f64 = 1e-30;
    let away = |value: f64| if value.abs() < LEAST { LEAST } else { value };
    let sum = a + b;
    let mut c = 1.0;
    let mut d = 1.0 / away(1.0 - sum * x / (a + 1.0));
    let mut h = d;
    for m in 1..=200 {
        let m = f64::from(m);
        let m2 = 2.0 * m;
        let even = m * (b - m) * x / ((a - 1.0 + m2) * (a + m2));
        d = 1.0 / away(1.0 + even * d);
        c = away(1.0 + even / c);
        h *= d * c;
        let odd = -(a + m) * (sum + m) * x / ((a + m2) * (a + 1.0 + m2));
        d = 1.0 / away(1.0 + odd * d);
        c = away(1.0 + odd / c);
        let step = d * c;
        h *= step;
        if (step - 1.0).abs() <= 3e-12 {
            break;
        }
    }
    h
}

#[derive(Clone, Copy)]
struct Beta {
    a: f64,
    b: f64,
    log_normalization: f64,
    mean: f64,
    deviation: f64,
    skewness: f64,
    excess_kurtosis: f64,
    log_scale: f64,
    symmetry_point: f64,
    asymptotic_front: bool,
    asymptotic_cdf: bool,
}

fn stirling_correction(x: f64) -> f64 {
    let inverse = 1.0 / x;
    let square = inverse * inverse;
    inverse * (1.0 / 12.0 + square * (-1.0 / 360.0 + square * (1.0 / 1260.0 + square * (-1.0 / 1680.0 + square / 1188.0))))
}

impl Beta {
    fn new(a: f64, b: f64, approximate: bool) -> Beta {
        let sum = a + b;
        let mean = a / sum;
        let asymptotic_front = approximate && a >= 8.0 && b >= 8.0;
        Beta {
            a,
            b,
            log_normalization: if asymptotic_front { 0.0 } else { ln_gamma(sum) - ln_gamma(a) - ln_gamma(b) },
            mean,
            deviation: (mean * (1.0 - mean) / (sum + 1.0)).sqrt(),
            skewness: 2.0 * (b - a) * (sum + 1.0).sqrt() / ((sum + 2.0) * (a * b).sqrt()),
            excess_kurtosis: 6.0 * ((a - b) * (a - b) * (sum + 1.0) - a * b * (sum + 2.0))
                / (a * b * (sum + 2.0) * (sum + 3.0)),
            log_scale: if asymptotic_front {
                0.5 * (sum * mean * (1.0 - mean) / (2.0 * std::f64::consts::PI)).ln() + stirling_correction(sum)
                    - stirling_correction(a)
                    - stirling_correction(b)
            } else {
                0.0
            },
            symmetry_point: (a + 1.0) / (sum + 2.0),
            asymptotic_front,
            // Where the fraction would need more steps than it gets.
            asymptotic_cdf: approximate && a * b / sum >= 25_000.0,
        }
    }

    fn reflected(self) -> Beta {
        Beta {
            a: self.b,
            b: self.a,
            mean: 1.0 - self.mean,
            skewness: -self.skewness,
            symmetry_point: 1.0 - self.symmetry_point,
            ..self
        }
    }

    fn front(&self, x: f64) -> f64 {
        if x <= 0.0 || x >= 1.0 {
            return 0.0;
        }
        let log = if self.asymptotic_front {
            self.a * ((x - self.mean) / self.mean).ln_1p()
                + self.b * ((self.mean - x) / (1.0 - self.mean)).ln_1p()
                + self.log_scale
        } else {
            self.log_normalization + self.a * x.ln() + self.b * (1.0 - x).ln()
        };
        log.exp()
    }

    fn asymptotic(&self, x: f64) -> (f64, f64) {
        let z = (x - self.mean) / self.deviation;
        let normal = 0.5 * erfc(-z / std::f64::consts::SQRT_2);
        if z.abs() >= 8.0 {
            return (normal, 0.0);
        }
        let (z2, z3) = (z * z, z * z * z);
        let density = (-0.5 * z2).exp() / (2.0 * std::f64::consts::PI).sqrt();
        let (z4, z6) = (z2 * z2, z3 * z3);
        let skew = self.skewness;
        let front_correction = 1.0
            + skew / 6.0 * (z3 - 3.0 * z)
            + self.excess_kurtosis / 24.0 * (z4 - 6.0 * z2 + 3.0)
            + skew * skew / 72.0 * (z6 - 15.0 * z4 + 45.0 * z2 - 15.0);
        let front = x * (1.0 - x) * density / self.deviation * front_correction.max(0.0);
        let correction = skew / 6.0 * (1.0 - z2)
            - self.excess_kurtosis / 24.0 * (z3 - 3.0 * z)
            - skew * skew / 72.0 * (z3 * z2 - 10.0 * z3 + 15.0 * z);
        ((normal + density * correction).clamp(0.0, 1.0), front)
    }

    /// The regularized incomplete beta function, and the density's front factor.
    fn cdf(&self, x: f64) -> (f64, f64) {
        if x <= 0.0 {
            return (0.0, 0.0);
        }
        if x >= 1.0 {
            return (1.0, 0.0);
        }
        if self.asymptotic_cdf {
            return self.asymptotic(x);
        }
        let front = self.front(x);
        let cdf = if x < self.symmetry_point {
            front * beta_fraction(self.a, self.b, x) / self.a
        } else {
            1.0 - front * beta_fraction(self.b, self.a, 1.0 - x) / self.b
        };
        (cdf, front)
    }
}

fn normal_cdf(x: f64) -> f64 {
    0.5 * erfc(-x * std::f64::consts::SQRT_2 / 2.0)
}

fn student_t_cdf(t: f64, freedom: f64) -> f64 {
    let square = t * t;
    let whole = freedom + square;
    if square < freedom {
        let half = 0.5 * Beta::new(0.5, freedom / 2.0, false).cdf(square / whole).0;
        return if t >= 0.0 { 0.5 + half } else { 0.5 - half };
    }
    let half = 0.5 * Beta::new(freedom / 2.0, 0.5, false).cdf(freedom / whole).0;
    if t >= 0.0 { 1.0 - half } else { half }
}

fn student_t_upper_quantile(p: f64, freedom: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    while student_t_cdf(-high, freedom) > p {
        high *= 2.0;
    }
    for _ in 0..100 {
        let middle = (low + high) / 2.0;
        if student_t_cdf(-middle, freedom) > p { low = middle } else { high = middle }
    }
    (low + high) / 2.0
}

fn binomial_cdf(k: i64, n: i64, p: f64) -> f64 {
    if k < 0 {
        0.0
    } else if k >= n {
        1.0
    } else {
        Beta::new((n - k) as f64, (k + 1) as f64, false).cdf(1.0 - p).0
    }
}

/// Which buckets `qrde` spreads over the values they stand for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spread {
    None,
    /// Those that stand for several values.
    Hdr,
    All,
}

impl Buckets {
    fn spreads(&self, index: usize, spread: Spread) -> bool {
        let bucket = &self.buckets[index];
        bucket.count > 1 && (spread == Spread::All || (spread == Spread::Hdr && bucket.resolution > 1.0))
    }

    fn range(&self, index: usize, spread: Spread) -> (f64, f64) {
        let Bucket { value, resolution, .. } = self.buckets[index];
        if !self.spreads(index, spread) {
            return (value, value);
        }
        let half = resolution / 2.0;
        let (first, last) = (index == 0, index + 1 == self.buckets.len());
        (if first && !last { value } else { value - half }, if last && !first { value } else { value + half })
    }

    /// The buckets that matter to a quantile: the mass of the others is under 2^-80.
    fn support(&self, mass: &Beta, reflected: &Beta) -> Option<(usize, usize)> {
        let tail = 2f64.powi(-80);
        let count = self.total as f64;
        let mut finite = true;
        let mut below = |beta: &Beta, rank: f64| {
            let cdf = beta.cdf(rank).0;
            finite &= cdf.is_finite();
            cdf
        };
        let first = self.buckets.partition_point(|bucket| below(mass, bucket.up_to as f64 / count) < tail);
        let end = first
            + self.buckets[first..]
                .partition_point(|bucket| below(reflected, (self.total - bucket.up_to) as f64 / count) > tail);
        (finite && end < self.buckets.len()).then_some((first, end + 1))
    }

    /// The Harrell-Davis quantile at `p`.
    fn quantile(&self, p: f64, spread: Spread) -> f64 {
        let count = self.total as f64;
        let a = (count + 1.0) * p;
        let b = (count + 1.0) * (1.0 - p);
        let beta = Beta::new(a, b, true);
        let reflected = beta.reflected();
        let (mut begin, mut end) = (0, self.buckets.len());
        if beta.asymptotic_cdf {
            let lower = (beta.mean - 12.0 * beta.deviation).max(0.0) * count;
            let upper = (beta.mean + 12.0 * beta.deviation).min(1.0) * count;
            begin = self.buckets.partition_point(|bucket| (bucket.up_to as f64) < lower);
            end = (begin + self.buckets[begin..].partition_point(|bucket| (bucket.up_to as f64) < upper) + 1).min(end);
        } else if self.buckets.len() >= 512
            && let Some(support) = self.support(&beta, &reflected)
        {
            (begin, end) = support;
        }

        let spreading = spread != Spread::None;
        let lowest = self.range(0, spread).0;
        let highest = self.range(self.buckets.len() - 1, spread).1;
        let (mut previous_cdf, mut previous_survival, mut previous_front) = (0.0, 0.0, 0.0);
        let mut previous_count = if begin == 0 { 0 } else { self.buckets[begin - 1].up_to };
        if previous_count != 0 {
            let (cdf, front) = beta.cdf(previous_count as f64 / count);
            if !cdf.is_finite() || (spreading && !front.is_finite()) {
                (begin, end, previous_count) = (0, self.buckets.len(), 0);
            } else {
                (previous_cdf, previous_front) = (cdf.clamp(0.0, 1.0), front);
            }
        }

        let mut quantile = lowest * previous_cdf;
        let mut above = false;
        for index in begin..end {
            let bucket = &self.buckets[index];
            let rank = bucket.up_to as f64 / count;
            let (mass, front);
            // From above the middle, so that a small upper tail is not lost in 1 - x.
            if rank <= beta.symmetry_point {
                let (cdf, its_front) = beta.cdf(rank);
                let cdf = clamp(cdf, previous_cdf, 1.0);
                (mass, front) = (cdf - previous_cdf, its_front);
                previous_cdf = cdf;
            } else {
                let (survival, its_front) = reflected.cdf((self.total - bucket.up_to) as f64 / count);
                let left = if above { previous_survival } else { 1.0 - previous_cdf };
                let survival = clamp(survival, 0.0, left);
                (mass, front) = (left - survival, its_front);
                above = true;
                previous_survival = survival;
            }
            if self.spreads(index, spread) {
                let sum = a + b;
                let width = bucket.count as f64 / count;
                let moment = (a / sum - previous_count as f64 / count) * mass - (front - previous_front) / sum;
                let (lower, upper) = self.range(index, spread);
                quantile += lower * mass + (upper - lower) * clamp(moment, 0.0, width * mass) / width;
            } else {
                quantile += bucket.value * mass;
            }
            previous_front = front;
            previous_count = bucket.up_to;
        }
        let left = if above { previous_survival } else { 1.0 - previous_cdf };
        quantile + highest * left.clamp(0.0, 1.0)
    }

    /// The quantiles, the densities between them, and how many quantiles had to be corrected.
    fn qrde(&self, probabilities: &[f64], spread: Spread) -> (Vec<f64>, Vec<f64>, f64) {
        if self.buckets.is_empty() {
            return (Vec::new(), Vec::new(), 0.0);
        }
        let lowest = self.range(0, spread).0;
        let highest = self.range(self.buckets.len() - 1, spread).1;
        let mut corrections = 0.0;
        let mut quantiles = vec![lowest];
        for &probability in &probabilities[1..probabilities.len() - 1] {
            let previous = quantiles[quantiles.len() - 1];
            let value = clamp(self.quantile(probability, spread), lowest, highest);
            corrections += f64::from(u8::from(value < previous));
            quantiles.push(if value < previous { previous } else { value });
        }
        quantiles.push(highest);
        let densities = quantiles.windows(2).zip(probabilities.windows(2)).map(|(values, ranks)| {
            let width = values[1] - values[0];
            if width == 0.0 { f64::INFINITY } else { (ranks[1] - ranks[0]) / width }
        });
        let densities = densities.collect();
        (quantiles, densities, corrections)
    }
}

/// C++'s `std::clamp`, which has no panic for bounds that crossed.
fn clamp(value: f64, low: f64, high: f64) -> f64 {
    if value < low {
        low
    } else if high < value {
        high
    } else {
        value
    }
}

/// The CBOR (RFC 8949) that Node writes a histogram as: a map by the numbers in [key].
mod cbor {
    use super::{Hdr, Histogram};

    const UINT: u8 = 0;
    const ARRAY: u8 = 4;
    const MAP: u8 = 5;
    const FLOAT64: u8 = 0xfb;
    /// Values nested deeper are not skipped over.
    const MAX_DEPTH: u32 = 16;
    const VERSION: u64 = 2;
    /// A map of this version, or of none, has no keys but these.
    const STRICT_VERSION: u64 = 1;

    mod key {
        pub const VERSION: u64 = 0;
        pub const LOWEST: u64 = 1;
        pub const HIGHEST: u64 = 2;
        pub const FIGURES: u64 = 3;
        pub const TOTAL: u64 = 4;
        pub const MIN: u64 = 5;
        pub const MAX: u64 = 6;
        pub const INDEX_OFFSET: u64 = 7;
        pub const CONVERSION_RATIO: u64 = 8;
        pub const COUNTS_LEN: u64 = 9;
        pub const COUNTS: u64 = 10;
        pub const EWMA: u64 = 11;
        pub const ALPHA: u64 = 0;
        pub const MEAN: u64 = 1;
        pub const VARIANCE: u64 = 2;
        pub const ERROR_RATE: u64 = 3;
        pub const THRESHOLD: u64 = 4;
    }

    #[derive(Default)]
    struct Writer(Vec<u8>);

    impl Writer {
        fn head(&mut self, major: u8, value: u64) {
            let major = major << 5;
            match value {
                0..=23 => self.0.push(major | value as u8),
                24..=0xff => self.0.extend([major | 24, value as u8]),
                0x100..=0xffff => {
                    self.0.push(major | 25);
                    self.0.extend((value as u16).to_be_bytes());
                }
                0x1_0000..=0xffff_ffff => {
                    self.0.push(major | 26);
                    self.0.extend((value as u32).to_be_bytes());
                }
                _ => {
                    self.0.push(major | 27);
                    self.0.extend(value.to_be_bytes());
                }
            }
        }

        fn uint(&mut self, key: u64, value: i64) {
            self.head(UINT, key);
            self.head(UINT, value as u64);
        }

        fn float(&mut self, key: u64, value: f64) {
            self.head(UINT, key);
            self.0.push(FLOAT64);
            self.0.extend(value.to_be_bytes());
        }
    }

    pub(super) fn export(histogram: &Histogram) -> Vec<u8> {
        let hdr = &histogram.hdr;
        let averaged = histogram.alpha > 0.0;
        let mut out = Writer::default();
        out.head(MAP, if averaged { 12 } else { 11 });
        out.uint(key::VERSION, VERSION as i64);
        out.uint(key::LOWEST, hdr.lowest);
        out.uint(key::HIGHEST, hdr.highest);
        out.uint(key::FIGURES, hdr.figures.into());
        out.uint(key::TOTAL, hdr.total);
        out.uint(key::MIN, hdr.min);
        out.uint(key::MAX, hdr.max);
        out.uint(key::INDEX_OFFSET, hdr.index_offset.into());
        out.float(key::CONVERSION_RATIO, hdr.conversion_ratio);
        out.uint(key::COUNTS_LEN, hdr.len() as i64);
        out.head(UINT, key::COUNTS);
        let counts = hdr.counts.iter().enumerate().filter(|&(_, &count)| count != 0);
        out.head(ARRAY, counts.clone().count() as u64 * 2);
        let mut previous = 0;
        for (index, &count) in counts {
            out.head(UINT, (index - previous) as u64);
            out.head(UINT, count as u64);
            previous = index;
        }
        if averaged {
            out.head(UINT, key::EWMA);
            out.head(MAP, 5);
            out.float(key::ALPHA, histogram.alpha);
            out.float(key::MEAN, histogram.ewma_mean);
            out.float(key::VARIANCE, histogram.ewma_variance);
            out.float(key::ERROR_RATE, histogram.ewma_error_rate);
            out.uint(key::THRESHOLD, histogram.threshold);
        }
        out.0
    }

    struct Reader<'a>(&'a [u8]);

    impl Reader<'_> {
        fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
            let (bytes, rest) = self.0.split_first_chunk()?;
            self.0 = rest;
            Some(*bytes)
        }

        /// The major type of the next item and its argument.
        fn head(&mut self) -> Option<(u8, u64)> {
            let [first] = self.bytes()?;
            let argument = match first & 0x1f {
                small @ 0..=23 => small.into(),
                24 => self.bytes::<1>()?[0].into(),
                25 => u16::from_be_bytes(self.bytes()?).into(),
                26 => u32::from_be_bytes(self.bytes()?).into(),
                27 => u64::from_be_bytes(self.bytes()?),
                _ => return None,
            };
            Some((first >> 5, argument))
        }

        fn argument(&mut self, major: u8) -> Option<u64> {
            self.head().filter(|&(is, _)| is == major).map(|(_, argument)| argument)
        }

        fn int<T: TryFrom<u64>>(&mut self) -> Option<T> {
            self.argument(UINT)?.try_into().ok()
        }

        fn number(&mut self) -> Option<f64> {
            if self.0.first() == Some(&FLOAT64) {
                self.bytes::<1>()?;
                return Some(f64::from_be_bytes(self.bytes()?));
            }
            Some(self.argument(UINT)? as f64)
        }

        fn drop_bytes(&mut self, count: u64) -> Option<()> {
            self.0 = self.0.get(usize::try_from(count).ok()?..)?;
            Some(())
        }

        fn skip(&mut self, depth: u32) -> Option<()> {
            if depth > MAX_DEPTH {
                return None;
            }
            let first = *self.0.first()?;
            if first >> 5 == 7 {
                self.bytes::<1>()?;
                return match first & 0x1f {
                    0..=23 => Some(()),
                    size @ 24..=27 => self.drop_bytes(1 << (size - 24)),
                    _ => None,
                };
            }
            let (major, argument) = self.head()?;
            match major {
                0 | 1 => Some(()),
                2 | 3 => self.drop_bytes(argument),
                4 | 5 => {
                    // Each item is a byte at least.
                    if argument > self.0.len() as u64 {
                        return None;
                    }
                    (0..argument * u64::from(major - 3)).try_for_each(|_| self.skip(depth + 1))
                }
                _ => self.skip(depth + 1),
            }
        }
    }

    /// Notes `key`, once.
    fn first(seen: &mut u64, key: u64) -> Option<()> {
        let bit = 1 << key;
        let new = *seen & bit == 0;
        *seen |= bit;
        new.then_some(())
    }

    pub(super) fn import(data: &[u8]) -> Option<Histogram> {
        let mut data = Reader(data);
        let (mut lowest, mut highest, mut figures) = (1i64, i64::MAX, 3i32);
        let (mut total, mut min, mut max) = (None, None, None);
        let (mut index_offset, mut conversion_ratio, mut counts_len) = (0i32, 1.0, 0i32);
        let mut version = STRICT_VERSION;
        let (mut seen, mut seen_ewma) = (0, 0);
        let mut unknown = false;
        let mut counts: Vec<(i32, i64)> = Vec::new();
        let (mut alpha, mut mean, mut variance, mut error_rate, mut threshold) = (0.0, 0.0, 0.0, 0.0, 0i64);
        for _ in 0..data.argument(MAP)? {
            let key = data.argument(UINT)?;
            if key > key::EWMA {
                data.skip(0)?;
                unknown = true;
                continue;
            }
            first(&mut seen, key)?;
            match key {
                key::VERSION => version = data.int().filter(|version| (STRICT_VERSION..=VERSION).contains(version))?,
                key::LOWEST => lowest = data.int()?,
                key::HIGHEST => highest = data.int()?,
                key::FIGURES => figures = data.int()?,
                key::TOTAL => total = Some(data.int::<i64>()?),
                key::MIN => min = Some(data.int::<i64>()?),
                key::MAX => max = Some(data.int::<i64>()?),
                key::INDEX_OFFSET => index_offset = data.int()?,
                key::CONVERSION_RATIO => conversion_ratio = data.number()?,
                key::COUNTS_LEN => counts_len = data.int()?,
                key::COUNTS => {
                    let len = data.argument(ARRAY)?;
                    if len % 2 != 0 || len > data.0.len() as u64 {
                        return None;
                    }
                    let mut index = 0i32;
                    for pair in 0..len / 2 {
                        let step = data.int::<i32>()?;
                        let count = data.int()?;
                        if pair > 0 && step == 0 {
                            return None;
                        }
                        index = index.checked_add(step)?;
                        counts.push((index, count));
                    }
                }
                _ => {
                    for _ in 0..data.argument(MAP)? {
                        let key = data.argument(UINT)?;
                        if key > key::THRESHOLD {
                            data.skip(0)?;
                            unknown = true;
                            continue;
                        }
                        first(&mut seen_ewma, key)?;
                        match key {
                            key::ALPHA => alpha = data.number()?,
                            key::MEAN => mean = data.number()?,
                            key::VARIANCE => variance = data.number()?,
                            key::ERROR_RATE => error_rate = data.number()?,
                            _ => threshold = data.int()?,
                        }
                    }
                }
            }
        }
        if version == STRICT_VERSION && unknown {
            return None;
        }
        let half_life = if alpha > 0.0 && alpha < 1.0 { -1.0 / (1.0f64 - alpha).log2() } else { 0.0 };
        let mut histogram = Histogram::new(lowest, highest, figures, half_life, threshold)?;
        let hdr: &mut Hdr = &mut histogram.hdr;
        if i32::try_from(hdr.len()) != Ok(counts_len) || !(0..counts_len).contains(&index_offset) {
            return None;
        }
        let mut sum = 0i64;
        for (index, count) in counts {
            sum = sum.checked_add(count)?;
            *hdr.counts.get_mut(index as usize)? = count;
        }
        hdr.index_offset = index_offset;
        hdr.conversion_ratio = conversion_ratio;
        hdr.recount();
        if total.is_some_and(|total| total != hdr.total) {
            return None;
        }
        hdr.min = min.unwrap_or(hdr.min);
        hdr.max = max.unwrap_or(hdr.max);
        if alpha > 0.0 {
            histogram.ewma_mean = mean;
            histogram.ewma_variance = variance;
            histogram.ewma_error_rate = error_rate;
            histogram.ewma_started = true;
        }
        Some(histogram)
    }
}

/// Node's `SlidingWindowHistogram`: a ring of histograms, each of a time or a number of values.
struct Window {
    options: (i64, i64, i32),
    chunks: Vec<Option<(u64, Histogram)>>,
    timed: bool,
    rotate_at: u64,
    origin: u64,
    generation: u64,
    /// Values recorded in the current chunk; none yet in any when 0 and `generation` is 0.
    recorded: u64,
}

impl Window {
    fn time_generation(&self) -> u64 {
        now().saturating_sub(self.origin) / self.rotate_at
    }

    /// Whether there was memory for it, and how much it took.
    fn record(&mut self, value: i64) -> usize {
        let generation = if self.timed {
            self.time_generation()
        } else {
            self.generation + u64::from(self.recorded == self.rotate_at)
        };
        let index = (generation % self.chunks.len() as u64) as usize;
        let mut took = 0;
        let chunk = match &mut self.chunks[index] {
            Some((of, chunk)) => {
                if *of != generation {
                    chunk.reset();
                    *of = generation;
                }
                chunk
            }
            empty => {
                let (lowest, highest, figures) = self.options;
                let Some(chunk) = Histogram::new(lowest, highest, figures, 0.0, 0) else { return 0 };
                took = chunk.hdr.bytes();
                &mut empty.insert((generation, chunk)).1
            }
        };
        chunk.record(value);
        if !self.timed {
            if generation != self.generation {
                self.generation = generation;
                self.recorded = 0;
            }
            self.recorded += 1;
        }
        took
    }

    fn snapshot(&self) -> Option<Histogram> {
        let (lowest, highest, figures) = self.options;
        let mut whole = Histogram::new(lowest, highest, figures, 0.0, 0)?;
        let current = if self.timed { self.time_generation() } else { self.generation };
        for (generation, chunk) in self.chunks.iter().flatten() {
            if current.checked_sub(*generation).is_some_and(|age| age < self.chunks.len() as u64) {
                whole.add(chunk);
            }
        }
        Some(whole)
    }

    /// The chunks are kept for their memory, as of a time that never comes.
    fn reset(&mut self) {
        for (generation, _) in self.chunks.iter_mut().flatten() {
            *generation = u64::MAX;
        }
        self.origin = now();
        self.generation = 0;
        self.recorded = 0;
    }
}

/// A number, or a BigInt that fits, as Node's binding takes one.
fn integer(cx: &Cx, value: JsValue) -> Result<Option<i64>, Throw> {
    if let Some(number) = cx.as_number(value)? {
        return Ok(Some(number as i64));
    }
    Ok(cx.as_bigint(value)?.and_then(|value| i64::try_from(value).ok()))
}

pub(crate) fn shared(cx: &Cx, handle: JsValue) -> Result<Shared, Throw> {
    cx.hosted::<Shared>(handle).cloned().ok_or_else(|| Throw::type_error("Illegal invocation"))
}

fn attach(cx: &mut Cx, handle: JsValue, histogram: Shared) -> Result<(), Throw> {
    let bytes = histogram.borrow().hdr.bytes();
    cx.attach(handle, histogram)?;
    cx.count_outside(bytes);
    Ok(())
}

/// What `measure` gives, by its number: `Measure` in vela/performance.ts.
fn measure(histogram: &Histogram, which: u32) -> f64 {
    let ewma = |value: f64| if histogram.ewma_started { value } else { 0.0 };
    match which {
        0 => histogram.hdr.total as f64,
        1 => histogram.hdr.min() as f64,
        2 => histogram.hdr.max() as f64,
        3 => histogram.hdr.mean(),
        4 => histogram.exceeds as f64,
        5 => histogram.hdr.stddev(),
        6 => histogram.skewness(),
        7 => histogram.kurtosis(),
        8 => ewma(histogram.ewma_mean),
        9 => ewma(histogram.ewma_variance.sqrt()),
        10 => ewma(histogram.ewma_error_rate),
        _ => histogram.resets as f64,
    }
}

/// Two columns: what a `Map` is filled with.
type Columns<K, V> = (Typed<K>, Typed<V>);

pub(crate) fn install(registry: &mut Registry) {
    let mut module = registry.module("vela:node/histogram");
    let result = (|| {
        module
            // Makes the object `handle` one. False when the options are none a histogram can have,
            // undefined when a BigInt does not fit.
            .function(
                "create",
                |cx: &mut Cx, handle: JsValue, lowest: JsValue, highest: JsValue, figures: i32, half_life: f64, threshold: f64| -> Result<Option<bool>, Throw> {
                    let (Some(lowest), Some(highest)) = (integer(cx, lowest)?, integer(cx, highest)?) else { return Ok(None) };
                    let Some(histogram) = Histogram::new(lowest, highest, figures, half_life, threshold as i64) else {
                        return Ok(Some(false));
                    };
                    attach(cx, handle, Rc::new(RefCell::new(histogram)))?;
                    Ok(Some(true))
                },
            )?
            // Another handle on the same histogram.
            .function("share", |cx: &mut Cx, handle: JsValue, from: JsValue| -> Result<(), Throw> {
                let histogram = shared(cx, from)?;
                attach(cx, handle, histogram)
            })?
            .function("measure", |cx: &mut Cx, handle: JsValue, which: u32| -> Result<f64, Throw> {
                Ok(measure(&shared(cx, handle)?.borrow(), which))
            })?
            .function("measureBigInt", |cx: &mut Cx, handle: JsValue, which: u32| -> Result<JsValue, Throw> {
                let histogram = shared(cx, handle)?;
                let histogram = histogram.borrow();
                let value = match which {
                    0 => histogram.hdr.total,
                    1 => histogram.hdr.min(),
                    2 => histogram.hdr.max(),
                    _ => histogram.exceeds as i64,
                };
                Ok(cx.bigint_from(value))
            })?
            // Whether `value` is one that can be recorded.
            .function("record", |cx: &mut Cx, handle: JsValue, value: JsValue| -> Result<bool, Throw> {
                let Some(value) = integer(cx, value)?.filter(|&value| value >= 0) else { return Ok(false) };
                shared(cx, handle)?.borrow_mut().record(value);
                Ok(true)
            })?
            .function("recordCorrected", |cx: &mut Cx, handle: JsValue, value: JsValue, expected: JsValue| -> Result<u32, Throw> {
                let Some(value) = integer(cx, value)?.filter(|&value| value >= 0) else { return Ok(1) };
                let Some(expected) = integer(cx, expected)?.filter(|&expected| expected >= 1) else { return Ok(2) };
                shared(cx, handle)?.borrow_mut().record_corrected(value, expected);
                Ok(0)
            })?
            .function("recordDelta", |cx: &mut Cx, handle: JsValue| -> Result<(), Throw> {
                shared(cx, handle)?.borrow_mut().record_delta();
                Ok(())
            })?
            .function("reset", |cx: &mut Cx, handle: JsValue| -> Result<(), Throw> {
                shared(cx, handle)?.borrow_mut().reset();
                Ok(())
            })?
            .function("add", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<f64, Throw> {
                // A copy, as it may be the same one.
                let other = shared(cx, other)?.borrow().snapshot();
                Ok(shared(cx, handle)?.borrow_mut().add(&other) as f64)
            })?
            .function("subtract", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<f64, Throw> {
                let other = shared(cx, other)?.borrow().snapshot();
                Ok(shared(cx, handle)?.borrow_mut().subtract(&other) as f64)
            })?
            .function("cdf", |cx: &mut Cx, handle: JsValue, value: f64| -> Result<f64, Throw> {
                Ok(shared(cx, handle)?.borrow().cdf(value as i64))
            })?
            .function("countAt", |cx: &mut Cx, handle: JsValue, value: f64| -> Result<f64, Throw> {
                let histogram = shared(cx, handle)?;
                let hdr = &histogram.borrow().hdr;
                Ok(hdr.index_of(value as i64).map_or(0, |index| hdr.count(index)) as f64)
            })?
            .function("percentile", |cx: &mut Cx, handle: JsValue, percentile: f64| -> Result<f64, Throw> {
                Ok(shared(cx, handle)?.borrow().hdr.at_percentile(percentile) as f64)
            })?
            .function("percentileBigInt", |cx: &mut Cx, handle: JsValue, percentile: f64| -> Result<JsValue, Throw> {
                let value = shared(cx, handle)?.borrow().hdr.at_percentile(percentile);
                Ok(cx.bigint_from(value))
            })?
            .function("percentiles", |cx: &mut Cx, handle: JsValue| -> Result<Columns<f64, i64>, Throw> {
                let (keys, values) = shared(cx, handle)?.borrow().hdr.percentiles().into_iter().unzip();
                Ok((Typed(keys), Typed(values)))
            })?
            .function("percentilesAt", |cx: &mut Cx, handle: JsValue, percentiles: Typed<f64>| -> Result<Typed<i64>, Throw> {
                Ok(Typed(shared(cx, handle)?.borrow().hdr.at_percentiles(&percentiles)))
            })?
            .function("linearBuckets", |cx: &mut Cx, handle: JsValue, step: f64| -> Result<Columns<i64, i64>, Throw> {
                let step = step as i64;
                let (keys, values) = shared(cx, handle)?.borrow().hdr.levels(step, |level| level.wrapping_add(step)).into_iter().unzip();
                Ok((Typed(keys), Typed(values)))
            })?
            .function("logBuckets", |cx: &mut Cx, handle: JsValue, first: f64, base: f64| -> Result<Columns<i64, i64>, Throw> {
                let histogram = shared(cx, handle)?;
                // A base that grows no level has one level left: the rest.
                let next = |level: i64| if base < 2.0 { i64::MAX } else { level.saturating_mul(base as i64) };
                let (keys, values) = histogram.borrow().hdr.levels(first as i64, next).into_iter().unzip();
                Ok((Typed(keys), Typed(values)))
            })?
            .function("meanCI", |cx: &mut Cx, handle: JsValue, confidence: f64| -> Result<Vec<f64>, Throw> {
                Ok(shared(cx, handle)?.borrow().mean_ci(confidence).to_vec())
            })?
            .function("percentileCI", |cx: &mut Cx, handle: JsValue, percentile: f64, confidence: f64| -> Result<Vec<f64>, Throw> {
                Ok(shared(cx, handle)?.borrow().percentile_ci(percentile, confidence).to_vec())
            })?
            .function("ksTest", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<f64, Throw> {
                Ok(ks_test(&shared(cx, handle)?.borrow().hdr, &shared(cx, other)?.borrow().hdr))
            })?
            .function("welchTest", |cx: &mut Cx, handle: JsValue, other: JsValue, confidence: f64| -> Result<Vec<f64>, Throw> {
                let (a, b) = (shared(cx, handle)?, shared(cx, other)?);
                if Rc::ptr_eq(&a, &b) {
                    return Ok(vec![0.0, 0.0, 1.0, 0.0, 0.0]);
                }
                Ok(welch_test(&a.borrow(), &b.borrow(), confidence).to_vec())
            })?
            .function("mannWhitneyTest", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<Vec<f64>, Throw> {
                let (a, b) = (shared(cx, handle)?, shared(cx, other)?);
                if Rc::ptr_eq(&a, &b) {
                    return Ok(vec![0.0, 0.0, 1.0]);
                }
                Ok(mann_whitney_test(&a.borrow().hdr, &b.borrow().hdr).to_vec())
            })?
            .function("cohensD", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<f64, Throw> {
                Ok(cohens_d(&shared(cx, handle)?.borrow(), &shared(cx, other)?.borrow()))
            })?
            .function("cliffsD", |cx: &mut Cx, handle: JsValue, other: JsValue| -> Result<f64, Throw> {
                Ok(cliffs_d(&shared(cx, handle)?.borrow().hdr, &shared(cx, other)?.borrow().hdr))
            })?
            .function("exportBytes", |cx: &mut Cx, handle: JsValue| -> Result<Typed<u8>, Throw> {
                Ok(Typed(cbor::export(&shared(cx, handle)?.borrow())))
            })?
            // Whether `data` is of a histogram, which `handle` then is.
            .function("importBytes", |cx: &mut Cx, handle: JsValue, data: TypedArray<u8>| -> Result<bool, Throw> {
                let Some(histogram) = cbor::import(cx.slice(data)?) else { return Ok(false) };
                attach(cx, handle, Rc::new(RefCell::new(histogram)))?;
                Ok(true)
            })?
            .function("snapshot", |cx: &mut Cx, handle: JsValue, of: JsValue| -> Result<(), Throw> {
                let copy = shared(cx, of)?.borrow().snapshot();
                attach(cx, handle, Rc::new(RefCell::new(copy)))
            })?
            // 0, or the number of a [DiffError].
            .function("diff", |cx: &mut Cx, handle: JsValue, of: JsValue, other: JsValue| -> Result<u32, Throw> {
                let difference = shared(cx, of)?.borrow().diff(&shared(cx, other)?.borrow());
                match difference {
                    Ok(histogram) => attach(cx, handle, Rc::new(RefCell::new(histogram))).map(|()| 0),
                    Err(error) => Ok(error as u32),
                }
            })?
            // What `qrde` takes: the buckets as they are now.
            .function("buckets", |cx: &mut Cx, handle: JsValue, of: JsValue, keep: bool| -> Result<(BigInt, f64), Throw> {
                let buckets = shared(cx, of)?.borrow_mut().buckets(keep);
                let counts = (BigInt::from(buckets.total), buckets.buckets.len() as f64);
                cx.attach(handle, buckets)?;
                Ok(counts)
            })?
            .async_function(
                "qrde",
                |buckets: OfBuckets, probabilities: Typed<f64>, spread: u32, resolver: Resolver<(Typed<f64>, Typed<f64>, f64)>| {
                    let spread = [Spread::None, Spread::Hdr, Spread::All][spread.min(2) as usize];
                    resolver.spawn_blocking(move || {
                        let (quantiles, densities, corrections) = buckets.0.qrde(&probabilities, spread);
                        Ok::<_, String>((Typed(quantiles), Typed(densities), corrections))
                    });
                },
            )?
            .function(
                "createWindow",
                |cx: &mut Cx, handle: JsValue, lowest: JsValue, highest: JsValue, figures: i32, chunks: u32, timed: bool, rotate_at: JsValue| -> Result<Option<bool>, Throw> {
                    let (Some(lowest), Some(highest)) = (integer(cx, lowest)?, integer(cx, highest)?) else { return Ok(None) };
                    let rotate_at = cx.as_bigint(rotate_at)?.and_then(|value| u64::try_from(value).ok());
                    let Some(rotate_at) = rotate_at.filter(|&at| at > 0 && chunks > 0) else { return Ok(None) };
                    if Hdr::new(lowest, highest, figures).is_none() {
                        return Ok(Some(false));
                    }
                    let window = Window {
                        options: (lowest, highest, figures),
                        chunks: (0..chunks).map(|_| None).collect(),
                        timed,
                        rotate_at,
                        origin: now(),
                        generation: 0,
                        recorded: 0,
                    };
                    cx.attach(handle, RefCell::new(window))?;
                    Ok(Some(true))
                },
            )?
            .function("recordInWindow", |cx: &mut Cx, handle: JsValue, value: JsValue| -> Result<bool, Throw> {
                let Some(value) = integer(cx, value)?.filter(|&value| value >= 0) else { return Ok(false) };
                let took = window(cx, handle)?.borrow_mut().record(value);
                cx.count_outside(took);
                Ok(true)
            })?
            .function("windowSnapshot", |cx: &mut Cx, handle: JsValue, of: JsValue| -> Result<(), Throw> {
                let whole = window(cx, of)?.borrow().snapshot();
                let whole = whole.ok_or_else(|| Throw::range_error("Array buffer allocation failed"))?;
                attach(cx, handle, Rc::new(RefCell::new(whole)))
            })?
            .function("resetWindow", |cx: &mut Cx, handle: JsValue| -> Result<(), Throw> {
                window(cx, handle)?.borrow_mut().reset();
                Ok(())
            })?;
        Ok::<_, vela_host::RegistrationError>(())
    })();
    result.expect("vela:node/histogram installs");
}

fn window<'a>(cx: &'a Cx, handle: JsValue) -> Result<&'a RefCell<Window>, Throw> {
    cx.hosted::<RefCell<Window>>(handle).ok_or_else(|| Throw::type_error("Illegal invocation"))
}

/// The buckets a handle of `buckets` carries.
struct OfBuckets(Arc<Buckets>);

impl vela_host::FromJs for OfBuckets {
    fn from_js(cx: &mut Cx<'_>, value: JsValue) -> Result<Self, Throw> {
        cx.hosted::<Arc<Buckets>>(value).cloned().map(OfBuckets).ok_or_else(|| Throw::type_error("Illegal invocation"))
    }

    fn ts_type(_: &mut vela_host::Declarations) -> String {
        "object".to_string()
    }
}

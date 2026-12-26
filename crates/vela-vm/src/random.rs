//! `Math.random`: V8's generator (xorshift128+, 64 numbers at a time and the last first), so that
//! `--random-seed` gives the numbers it gives there.

use std::sync::atomic::Ordering;

const AHEAD: usize = 64;

pub(crate) struct Random {
    state: (u64, u64),
    ahead: [f64; AHEAD],
    left: usize,
}

impl Default for Random {
    fn default() -> Self {
        Self { state: (0, 0), ahead: [0.0; AHEAD], left: 0 }
    }
}

/// MurmurHash3's finalizer.
fn mixed(mut hash: u64) -> u64 {
    hash = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash = (hash ^ (hash >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^ (hash >> 33)
}

impl Random {
    /// A number in [0, 1).
    #[inline]
    pub(crate) fn next(&mut self) -> f64 {
        if self.left == 0 {
            self.refill();
        }
        self.left -= 1;
        self.ahead[self.left]
    }

    #[cold]
    fn refill(&mut self) {
        if self.state == (0, 0) {
            let seed = match vela_ir::RANDOM_SEED.load(Ordering::Relaxed) {
                0 => vela_sys::clock::seed(),
                seed => i64::from(seed).cast_unsigned(),
            };
            self.state = (mixed(seed), mixed(!seed));
        }
        for number in &mut self.ahead {
            let (mut one, other) = self.state;
            one ^= one << 23;
            one ^= one >> 17;
            self.state = (other, one ^ other ^ (other >> 26));
            let sum = self.state.0.wrapping_add(self.state.1);
            *number = (sum >> 11) as f64 / (1_u64 << 53) as f64;
        }
        self.left = AHEAD;
    }
}

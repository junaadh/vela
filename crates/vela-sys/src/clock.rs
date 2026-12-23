//! The clocks. WebAssembly has none: there, the host that starts the module gives them.

#[cfg(not(target_family = "wasm"))]
pub use std::time::Instant;

#[cfg(target_family = "wasm")]
pub use host::Instant;

use std::time::Duration;

/// The time since 1970 by the system's clock.
pub fn since_epoch() -> Duration {
    #[cfg(not(target_family = "wasm"))]
    return std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    #[cfg(target_family = "wasm")]
    host::since_epoch()
}

/// A number to seed generators with, which differs from call to call; not for secrets.
pub fn seed() -> u64 {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::hash::{BuildHasher, Hasher};
        std::collections::hash_map::RandomState::new().build_hasher().finish()
    }
    #[cfg(target_family = "wasm")]
    host::seed()
}

#[cfg(target_family = "wasm")]
mod host {
    use std::ops::{Add, Sub};
    use std::time::Duration;

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        /// Milliseconds, never going back.
        safe fn vela_now() -> f64;
        /// Milliseconds since 1970.
        safe fn vela_wall() -> f64;
        /// In [0, 1).
        safe fn vela_random() -> f64;
    }

    fn millis(value: f64) -> Duration {
        Duration::try_from_secs_f64(value / 1000.0).unwrap_or_default()
    }

    pub fn since_epoch() -> Duration {
        millis(vela_wall())
    }

    pub fn seed() -> u64 {
        let word = || (vela_random() * (1u64 << 32) as f64) as u64;
        word() << 32 | word()
    }

    /// `std::time::Instant`, of the host's clock.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Instant(Duration);

    impl Instant {
        pub fn now() -> Self {
            Self(millis(vela_now()))
        }

        pub fn elapsed(&self) -> Duration {
            Self::now() - *self
        }

        pub fn duration_since(&self, earlier: Self) -> Duration {
            *self - earlier
        }
    }

    impl Add<Duration> for Instant {
        type Output = Self;

        fn add(self, time: Duration) -> Self {
            Self(self.0.saturating_add(time))
        }
    }

    impl Sub for Instant {
        type Output = Duration;

        fn sub(self, earlier: Self) -> Duration {
            self.0.saturating_sub(earlier.0)
        }
    }
}

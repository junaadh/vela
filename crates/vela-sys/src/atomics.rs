//! What `Atomics` does to an element.

use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering::SeqCst};

/// What [update] does to an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    Add,
    And,
    Exchange,
    Load,
    Or,
    Store,
    Sub,
    Xor,
    /// Puts the second value where the first one is.
    CompareExchange,
}

/// Does `how` to the element that `bytes` (1, 2, 4 or 8, aligned) are, in one step for
/// every thread: the element before. Its bits and the values' are in the low bytes.
/// `None` for other bytes.
pub fn update(bytes: &mut [u8], how: Update, value: u64, other: u64) -> Option<u64> {
    macro_rules! apply {
        ($atomic:ty, $int:ty) => {{
            let start = bytes.as_mut_ptr().cast::<$int>();
            if !start.is_aligned() {
                return None;
            }
            // SAFETY: aligned, as many bytes as the type has, and borrowed for the call.
            let element = unsafe { <$atomic>::from_ptr(start) };
            let (value, other) = (value as $int, other as $int);
            u64::from(match how {
                Update::Add => element.fetch_add(value, SeqCst),
                Update::And => element.fetch_and(value, SeqCst),
                Update::Exchange => element.swap(value, SeqCst),
                Update::Load => element.load(SeqCst),
                Update::Or => element.fetch_or(value, SeqCst),
                Update::Store => {
                    element.store(value, SeqCst);
                    value
                }
                Update::Sub => element.fetch_sub(value, SeqCst),
                Update::Xor => element.fetch_xor(value, SeqCst),
                Update::CompareExchange => {
                    element.compare_exchange(value, other, SeqCst, SeqCst).unwrap_or_else(|now| now)
                }
            })
        }};
    }
    Some(match bytes.len() {
        1 => apply!(AtomicU8, u8),
        2 => apply!(AtomicU16, u16),
        4 => apply!(AtomicU32, u32),
        8 => apply!(AtomicU64, u64),
        _ => return None,
    })
}

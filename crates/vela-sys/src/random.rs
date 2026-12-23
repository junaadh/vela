//! The system's random numbers, without a file to open.

use std::io;

/// Fills `bytes` from the system's CSPRNG.
pub fn fill(bytes: &mut [u8]) -> io::Result<()> {
    // `getentropy` gives at most 256 bytes a call.
    for part in bytes.chunks_mut(256) {
        // SAFETY: writes the `part.len()` bytes it is given.
        if unsafe { libc::getentropy(part.as_mut_ptr().cast(), part.len()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn fills_more_than_one_call_gives() {
        let mut bytes = [0u8; 700];
        super::fill(&mut bytes).unwrap();
        for part in bytes.chunks(100) {
            assert!(part.iter().any(|&byte| byte != 0));
        }
    }
}

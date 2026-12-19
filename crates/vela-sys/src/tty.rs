//! Save the actual terminal settings, including the user's input and echo
//! preferences. Keep a duplicate so restoring never changes a reused fd.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

pub struct RawMode {
    fd: OwnedFd,
    saved: libc::termios,
    active: bool,
}

impl RawMode {
    pub fn enter(fd: i32) -> io::Result<Self> {
        // SAFETY: a successful duplication returns a new descriptor we own.
        let duplicate = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if duplicate < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: duplicate is live and has no other owner.
        let fd = unsafe { OwnedFd::from_raw_fd(duplicate) };
        let mut saved = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr writes a termios on success.
        if unsafe { libc::tcgetattr(fd.as_raw_fd(), saved.as_mut_ptr()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: tcgetattr succeeded.
        let saved = unsafe { saved.assume_init() };
        let mut raw = saved;
        // SAFETY: raw is an initialized termios.
        unsafe { libc::cfmakeraw(&mut raw) };
        raw.c_oflag |= libc::OPOST;
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        let mut mode = Self {
            fd,
            saved,
            active: false,
        };
        mode.apply(&raw, libc::TCSADRAIN)?;
        mode.active = true;
        Ok(mode)
    }

    fn apply(&self, settings: &libc::termios, action: libc::c_int) -> io::Result<()> {
        loop {
            // SAFETY: fd stays open and settings is valid for the call.
            if unsafe { libc::tcsetattr(self.fd.as_raw_fd(), action, settings) } == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    pub fn restore(&mut self) -> io::Result<()> {
        if self.active {
            // Returning to canonical mode with TCSADRAIN sets PENDIN on macOS.
            self.apply(&self.saved, libc::TCSAFLUSH)?;
            self.active = false;
        }
        Ok(())
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(fd: i32) -> libc::termios {
        let mut value = std::mem::MaybeUninit::uninit();
        // SAFETY: tcgetattr initializes the output on success.
        unsafe {
            assert_eq!(libc::tcgetattr(fd, value.as_mut_ptr()), 0);
            value.assume_init()
        }
    }

    #[test]
    fn raw_input_restores_terminal_on_disable_and_drop() {
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: openpty writes two descriptors. Optional arguments are null.
        let (master, slave) = unsafe {
            assert_eq!(
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                0
            );
            (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        };
        let fd = slave.as_raw_fd();
        let original = settings(fd);
        for explicit in [true, false] {
            let mut mode = RawMode::enter(fd).unwrap();
            let raw = settings(fd);
            assert_eq!(raw.c_lflag & (libc::ICANON | libc::ECHO | libc::ISIG), 0);
            assert_eq!(raw.c_cc[libc::VMIN], 1);
            if explicit {
                mode.restore().unwrap();
            }
            drop(mode);
            let after = settings(fd);
            assert_eq!(after.c_lflag, original.c_lflag);
            assert_eq!(after.c_iflag, original.c_iflag);
            assert_eq!(after.c_oflag, original.c_oflag);
            assert_eq!(after.c_cc, original.c_cc);
        }
        drop(master);
    }
}

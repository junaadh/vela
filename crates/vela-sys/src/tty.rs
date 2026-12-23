//! Save the actual terminal settings, including the user's input and echo
//! preferences. Keep a duplicate so restoring never changes a reused fd.

use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::fd::{AsRawFd, OwnedFd};

/// Whether `fd` is a terminal: either end of one.
pub fn is_terminal(fd: i32) -> bool {
    // SAFETY: isatty only asks about the descriptor, which need not be open.
    unsafe { libc::isatty(fd) == 1 }
}

/// The program's end of the terminal `fd` opened once more, as libuv does for its handles, so
/// that settings of the open file are not shared with other processes. `None` for the end that
/// controls the terminal, which has no name to open.
pub fn reopen(fd: i32) -> Option<OwnedFd> {
    let mut name = [0; 1024];
    #[cfg(target_os = "macos")]
    let request = libc::c_ulong::from(libc::TIOCPTYGNAME);
    #[cfg(not(target_os = "macos"))]
    let request = libc::TIOCGPTN;
    // SAFETY: the request writes a name of at most 128 bytes, or a number, into `name`.
    if unsafe { libc::ioctl(fd, request, name.as_mut_ptr()) } == 0 {
        return None;
    }
    // SAFETY: `name` is written within its length, and is a C string on success.
    let path = unsafe {
        if libc::ttyname_r(fd, name.as_mut_ptr(), name.len()) != 0 {
            return None;
        }
        std::ffi::CStr::from_ptr(name.as_ptr())
    };
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(path.to_bytes()));
    let file = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(path);
    file.ok().map(OwnedFd::from)
}

pub struct RawMode {
    fd: OwnedFd,
    saved: libc::termios,
    active: bool,
}

impl RawMode {
    pub fn enter(fd: i32) -> io::Result<Self> {
        let fd = crate::fs::duplicate(fd)?;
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
    use std::os::fd::FromRawFd;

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

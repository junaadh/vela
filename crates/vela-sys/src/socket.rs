//! The socket calls that take what no safe crate gives them: addresses of Unix sockets as long as
//! the kernel takes them, and descriptors that come from outside as numbers.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

/// A `sockaddr_un`, whose path macOS takes past the 104 bytes its header has.
#[repr(C, align(8))]
struct PathAddress([u8; 256]);

#[cfg(target_os = "macos")]
const LONGEST: usize = u8::MAX as usize - 3;
#[cfg(not(target_os = "macos"))]
const LONGEST: usize = 107;

/// Where the path begins.
const PATH: usize = 2;

fn address(path: &[u8]) -> io::Result<(PathAddress, libc::socklen_t)> {
    // Linux's abstract names begin with a NUL, and have no other at the end.
    let named = !cfg!(target_os = "macos") && path.first() == Some(&0);
    if path.is_empty() || path.len() > LONGEST || path[usize::from(named)..].contains(&0) {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let len = PATH + path.len() + usize::from(!named);
    let mut address = PathAddress([0; 256]);
    #[cfg(target_os = "macos")]
    {
        address.0[0] = len as u8;
        address.0[1] = libc::AF_UNIX as u8;
    }
    #[cfg(not(target_os = "macos"))]
    address.0[..PATH].copy_from_slice(&(libc::AF_UNIX as u16).to_ne_bytes());
    address.0[PATH..PATH + path.len()].copy_from_slice(path);
    Ok((address, len as libc::socklen_t))
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// `bind`, to a file.
pub fn bind_path(socket: BorrowedFd<'_>, path: &[u8]) -> io::Result<()> {
    let (address, len) = address(path)?;
    // SAFETY: `address` is at least `len` long.
    done(unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), len) })
}

/// `connect`, to a file.
pub fn connect_path(socket: BorrowedFd<'_>, path: &[u8]) -> io::Result<()> {
    let (address, len) = address(path)?;
    // SAFETY: as above.
    done(unsafe { libc::connect(socket.as_raw_fd(), (&raw const address).cast(), len) })
}

/// The address family of a socket: `AF_INET`, `AF_UNIX`, … The address itself may be longer than
/// `sockaddr_storage`, a file's on macOS.
pub fn family(socket: BorrowedFd<'_>) -> io::Result<i32> {
    // SAFETY: `address` is at least `len` long, and any bytes are one.
    unsafe {
        let mut address: libc::sockaddr_storage = std::mem::zeroed();
        let mut len = size_of_val(&address) as libc::socklen_t;
        done(libc::getsockname(socket.as_raw_fd(), (&raw mut address).cast(), &raw mut len))?;
        Ok(i32::from(address.ss_family))
    }
}

/// The number of the network interface an IPv6 address names after its `%`, 0 for none.
pub fn scope(name: &str) -> u32 {
    let Ok(name) = std::ffi::CString::new(name) else { return 0 };
    // SAFETY: a string that ends with a NUL.
    unsafe { libc::if_nametoindex(name.as_ptr()) }
}

/// The name of the network interface `index`, for the `%` part of an IPv6 address.
pub fn scope_name(index: u32) -> Option<String> {
    let mut name = [0 as libc::c_char; libc::IF_NAMESIZE];
    // SAFETY: `name` has the `IF_NAMESIZE` bytes the call writes into.
    if unsafe { libc::if_indextoname(index, name.as_mut_ptr()) }.is_null() {
        return None;
    }
    // SAFETY: it ends with a NUL, which the call wrote.
    let name = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) };
    name.to_str().ok().map(str::to_string)
}

/// Takes over the open descriptor `fd`, which whoever gives the number leaves to the caller, as
/// `uv_tcp_open` does.
pub fn adopt(fd: i32) -> io::Result<OwnedFd> {
    // SAFETY: asking for the flags changes nothing; an open descriptor has them.
    if fd < 0 || unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    }
    // SAFETY: it is open.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// `getnameinfo` for the host of `address`: its name, or the address when it has none. Asks the network.
pub fn host_name(address: std::net::SocketAddr) -> Option<String> {
    // SAFETY: all zeros is a valid one.
    let mut storage: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let len = match address {
        std::net::SocketAddr::V4(address) => {
            // SAFETY: `sockaddr_storage` has room for each kind of address and is aligned for it.
            let name = unsafe { &mut *(&raw mut storage).cast::<libc::sockaddr_in>() };
            name.sin_family = libc::AF_INET as libc::sa_family_t;
            name.sin_port = address.port().to_be();
            name.sin_addr.s_addr = u32::from_ne_bytes(address.ip().octets());
            size_of::<libc::sockaddr_in>()
        }
        std::net::SocketAddr::V6(address) => {
            // SAFETY: as above.
            let name = unsafe { &mut *(&raw mut storage).cast::<libc::sockaddr_in6>() };
            name.sin6_family = libc::AF_INET6 as libc::sa_family_t;
            name.sin6_port = address.port().to_be();
            name.sin6_addr.s6_addr = address.ip().octets();
            name.sin6_scope_id = address.scope_id();
            size_of::<libc::sockaddr_in6>()
        }
    };
    let mut host = [0 as libc::c_char; libc::NI_MAXHOST as usize];
    // SAFETY: both buffers have the length that is given, and no service is asked for.
    let failed = unsafe {
        libc::getnameinfo(
            (&raw const storage).cast(),
            len as libc::socklen_t,
            host.as_mut_ptr(),
            host.len() as _,
            std::ptr::null_mut(),
            0,
            libc::NI_NUMERICSERV,
        )
    } != 0;
    // SAFETY: when it worked the name ends with a zero.
    (!failed).then(|| unsafe { std::ffi::CStr::from_ptr(host.as_ptr()) }.to_string_lossy().into_owned())
}

//! Node's `os` module: what libuv asks of the system.

use std::ffi::{CStr, c_char};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// One logical CPU (`uv_cpu_info_t`): times in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cpu {
    pub model: String,
    /// MHz.
    pub speed: u64,
    pub user: u64,
    pub nice: u64,
    pub sys: u64,
    pub idle: u64,
    pub irq: u64,
}

/// `uv_utsname_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct Uname {
    pub sysname: String,
    pub release: String,
    pub version: String,
    pub machine: String,
}

/// One address of a network interface (`uv_interface_address_t`).
#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceAddress {
    pub name: String,
    pub address: IpAddr,
    pub netmask: IpAddr,
    pub mac: [u8; 6],
    pub internal: bool,
    /// An IPv6 address's scope id.
    pub scope_id: Option<u32>,
}

/// The effective user's entry in the user database (`uv_passwd_t`).
#[derive(Clone, Debug, PartialEq)]
pub struct Passwd {
    pub username: String,
    pub uid: u32,
    pub gid: u32,
    pub shell: Option<String>,
    pub homedir: String,
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

fn c_string(chars: &[c_char]) -> String {
    // `c_char` is `i8` or `u8` by target: as bytes up to the first NUL.
    let bytes: Vec<u8> = chars.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Reads a C string the system owns.
///
/// # Safety
/// `ptr` is null or points at a NUL-terminated string.
unsafe fn owned(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        // SAFETY: the caller's contract.
        Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    }
}

/// Milliseconds per clock tick, as libuv's `multiplier`.
fn tick_ms() -> u64 {
    // SAFETY: sysconf only reads a configuration value.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks > 0 { 1000 / ticks as u64 } else { 10 }
}

#[cfg(target_os = "macos")]
fn sysctl_bytes(name: &CStr) -> Option<Vec<u8>> {
    let mut size: libc::size_t = 0;
    // SAFETY: a null buffer asks for the size only.
    if unsafe { libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    let mut buffer = vec![0u8; size];
    // SAFETY: `buffer` has `size` bytes.
    if unsafe { libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buffer.truncate(size);
    Some(buffer)
}

#[cfg(target_os = "macos")]
fn sysctl_value<T: Copy + Default>(name: &CStr) -> Option<T> {
    let mut value = T::default();
    let mut size = std::mem::size_of::<T>();
    // SAFETY: `value` is `size` bytes of plain data.
    let failed = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut value).cast(), &mut size, std::ptr::null_mut(), 0) } != 0;
    (!failed && size == std::mem::size_of::<T>()).then_some(value)
}

/// `uv_cpu_info`.
#[cfg(target_os = "macos")]
pub fn cpu_info() -> io::Result<Vec<Cpu>> {
    let model = sysctl_bytes(c"machdep.cpu.brand_string")
        .or_else(|| sysctl_bytes(c"hw.model"))
        .ok_or_else(last_error)?;
    let model = String::from_utf8_lossy(&model).trim_end_matches('\0').to_string();
    // hw.cpufrequency is not available on Apple Silicon: libuv's plausible value.
    let speed = match sysctl_value::<u64>(c"hw.cpufrequency") {
        Some(hz) if hz != 0 => hz,
        _ => 2_400_000_000,
    } / 1_000_000;
    let mut count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_count: libc::mach_msg_type_number_t = 0;
    // SAFETY: the out-pointers are valid; the kernel allocates `info`, freed below.
    let status = unsafe {
        #[allow(deprecated)]
        libc::host_processor_info(libc::mach_host_self(), libc::PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut info_count)
    };
    if status != libc::KERN_SUCCESS {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let multiplier = tick_ms();
    let loads = info as *const libc::processor_cpu_load_info;
    let cpus = (0..count as usize)
        .map(|i| {
            // SAFETY: the kernel gave `count` load records.
            let ticks = unsafe { (*loads.add(i)).cpu_ticks };
            let at = |state: libc::c_int| u64::from(ticks[state as usize]) * multiplier;
            Cpu {
                model: model.clone(),
                speed,
                user: at(libc::CPU_STATE_USER),
                nice: at(libc::CPU_STATE_NICE),
                sys: at(libc::CPU_STATE_SYSTEM),
                idle: at(libc::CPU_STATE_IDLE),
                irq: 0,
            }
        })
        .collect();
    // SAFETY: `info` is the kernel's allocation of `info_count` integers in this task.
    unsafe {
        libc::vm_deallocate(
            #[allow(deprecated)]
            libc::mach_task_self(),
            info as libc::vm_address_t,
            info_count as libc::vm_size_t * std::mem::size_of::<libc::integer_t>(),
        );
    }
    Ok(cpus)
}

/// `uv_cpu_info`: /proc/stat's times, /proc/cpuinfo's model names, cpufreq's speed.
#[cfg(not(target_os = "macos"))]
pub fn cpu_info() -> io::Result<Vec<Cpu>> {
    let stat = std::fs::read_to_string("/proc/stat")?;
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let models: Vec<&str> = cpuinfo
        .lines()
        .filter_map(|line| line.strip_prefix("model name").and_then(|rest| rest.split_once(':')).map(|(_, v)| v.trim()))
        .collect();
    let multiplier = tick_ms();
    let mut cpus = Vec::new();
    for line in stat.lines() {
        let mut fields = line.split_ascii_whitespace();
        let Some(name) = fields.next() else { continue };
        let Some(index) = name.strip_prefix("cpu").filter(|n| !n.is_empty()).and_then(|n| n.parse::<usize>().ok()) else {
            continue;
        };
        let times: Vec<u64> = fields.map(|f| f.parse().unwrap_or(0)).collect();
        let at = |i: usize| times.get(i).copied().unwrap_or(0) * multiplier;
        let speed = std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{index}/cpufreq/scaling_cur_freq"))
            .ok()
            .and_then(|khz| khz.trim().parse::<u64>().ok())
            .map_or(0, |khz| khz / 1000);
        cpus.push(Cpu {
            model: models.get(index).map_or_else(|| "unknown".to_string(), |m| m.to_string()),
            speed,
            user: at(0),
            nice: at(1),
            sys: at(2),
            idle: at(3),
            irq: at(5),
        });
    }
    Ok(cpus)
}

#[cfg(not(target_os = "macos"))]
fn meminfo(key: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

/// `uv_get_free_memory`: bytes, 0 when unknown.
pub fn free_memory() -> u64 {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        let mut count = (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
        // SAFETY: `info` holds `count` integers.
        let status = unsafe {
            #[allow(deprecated)]
            libc::host_statistics64(libc::mach_host_self(), libc::HOST_VM_INFO64, (&raw mut info).cast(), &mut count)
        };
        if status != libc::KERN_SUCCESS {
            return 0;
        }
        // SAFETY: sysconf only reads a configuration value.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(0) as u64;
        u64::from(info.free_count) * page
    }
    #[cfg(not(target_os = "macos"))]
    {
        meminfo("MemAvailable:").unwrap_or(0)
    }
}

/// `uv_get_total_memory`: bytes, 0 when unknown.
pub fn total_memory() -> u64 {
    #[cfg(target_os = "macos")]
    {
        sysctl_value::<u64>(c"hw.memsize").unwrap_or(0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        meminfo("MemTotal:").unwrap_or(0)
    }
}

/// `uv_loadavg`: the 1, 5 and 15 minute load averages.
pub fn load_average() -> [f64; 3] {
    let mut loads = [0f64; 3];
    // SAFETY: `loads` has room for 3.
    if unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) } != 3 {
        return [0.0; 3];
    }
    loads
}

/// `uv_uptime`: seconds since the system booted.
pub fn uptime() -> io::Result<f64> {
    #[cfg(target_os = "macos")]
    {
        let boot = sysctl_value::<libc::timeval>(c"kern.boottime").ok_or_else(last_error)?;
        // SAFETY: a null argument only asks for the time.
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        Ok((now - boot.tv_sec) as f64)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let text = std::fs::read_to_string("/proc/uptime")?;
        text.split_ascii_whitespace()
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL))
    }
}

/// `uv_getrusage`, in the order of Node's `process.resourceUsage()`: user and system CPU
/// time in microseconds, the largest resident size in kilobytes, then the counts.
pub fn resource_usage() -> [f64; 16] {
    // SAFETY: all zeros is a valid `rusage`, and the kernel fills it. With these
    // arguments the call cannot fail.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    // macOS counts it in bytes.
    let max_rss = usage.ru_maxrss as f64 / if cfg!(target_os = "macos") { 1024.0 } else { 1.0 };
    [
        micros(usage.ru_utime),
        micros(usage.ru_stime),
        max_rss.floor(),
        usage.ru_ixrss as f64,
        usage.ru_idrss as f64,
        usage.ru_isrss as f64,
        usage.ru_minflt as f64,
        usage.ru_majflt as f64,
        usage.ru_nswap as f64,
        usage.ru_inblock as f64,
        usage.ru_oublock as f64,
        usage.ru_msgsnd as f64,
        usage.ru_msgrcv as f64,
        usage.ru_nsignals as f64,
        usage.ru_nvcsw as f64,
        usage.ru_nivcsw as f64,
    ]
}

fn micros(time: libc::timeval) -> f64 {
    time.tv_sec as f64 * 1e6 + time.tv_usec as f64
}

/// `uv_getrusage_thread`: this thread's user and system CPU time, in microseconds.
pub fn thread_cpu_time() -> [f64; 2] {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: `info` has the size `count` says, and the port is this thread's own.
        let info = unsafe {
            let mut info: libc::thread_basic_info = std::mem::zeroed();
            let mut count = libc::THREAD_BASIC_INFO_COUNT;
            libc::thread_info(
                libc::pthread_mach_thread_np(libc::pthread_self()),
                libc::THREAD_BASIC_INFO as libc::thread_flavor_t,
                (&raw mut info).cast(),
                &mut count,
            );
            info
        };
        let micros = |time: libc::time_value_t| f64::from(time.seconds) * 1e6 + f64::from(time.microseconds);
        [micros(info.user_time), micros(info.system_time)]
    }
    #[cfg(not(target_os = "macos"))]
    {
        // SAFETY: as in `resource_usage`.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_THREAD, &mut usage);
            usage
        };
        [micros(usage.ru_utime), micros(usage.ru_stime)]
    }
}

/// `uv_os_gethostname`.
pub fn hostname() -> io::Result<String> {
    let mut buffer = [0 as c_char; 256];
    // SAFETY: `buffer` has its length.
    if unsafe { libc::gethostname(buffer.as_mut_ptr(), buffer.len()) } != 0 {
        return Err(last_error());
    }
    Ok(c_string(&buffer))
}

/// `uv_os_uname`.
pub fn uname() -> io::Result<Uname> {
    // SAFETY: utsname is plain data, filled by uname.
    let mut names: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut names) } != 0 {
        return Err(last_error());
    }
    Ok(Uname {
        sysname: c_string(&names.sysname),
        release: c_string(&names.release),
        version: c_string(&names.version),
        machine: c_string(&names.machine),
    })
}

/// Reads an IPv4 or IPv6 socket address.
///
/// # Safety
/// `address` is null or points at a socket address of its `sa_family`.
unsafe fn ip_of(address: *const libc::sockaddr) -> Option<(IpAddr, Option<u32>)> {
    if address.is_null() {
        return None;
    }
    // SAFETY: the caller's contract, for each family.
    unsafe {
        match i32::from((*address).sa_family) {
            libc::AF_INET => {
                let v4 = &*(address as *const libc::sockaddr_in);
                Some((IpAddr::V4(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr))), None))
            }
            libc::AF_INET6 => {
                let v6 = &*(address as *const libc::sockaddr_in6);
                Some((IpAddr::V6(Ipv6Addr::from(v6.sin6_addr.s6_addr)), Some(v6.sin6_scope_id)))
            }
            _ => None,
        }
    }
}

#[cfg(target_os = "macos")]
const LINK_FAMILY: i32 = libc::AF_LINK;
#[cfg(not(target_os = "macos"))]
const LINK_FAMILY: i32 = libc::AF_PACKET;

/// Reads a link-level address's first 6 bytes (the MAC).
///
/// # Safety
/// `address` points at a link-level socket address.
unsafe fn mac_of(address: *const libc::sockaddr) -> [u8; 6] {
    let mut mac = [0u8; 6];
    // SAFETY: the caller's contract; LLADDR is the name's bytes on into the data.
    unsafe {
        #[cfg(target_os = "macos")]
        {
            let link = &*(address as *const libc::sockaddr_dl);
            let data = (&raw const link.sdl_data).cast::<u8>().add(usize::from(link.sdl_nlen));
            if link.sdl_alen >= 6 {
                std::ptr::copy_nonoverlapping(data, mac.as_mut_ptr(), 6);
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let link = &*(address as *const libc::sockaddr_ll);
            mac.copy_from_slice(&link.sll_addr[..6]);
        }
    }
    mac
}

/// `uv_interface_addresses`: the IPv4 and IPv6 addresses of interfaces up and running,
/// each with its interface's MAC.
pub fn interface_addresses() -> io::Result<Vec<InterfaceAddress>> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list`, freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Err(last_error());
    }
    let mut addresses = Vec::new();
    let mut macs: Vec<(String, [u8; 6])> = Vec::new();
    let mut entry = list;
    while !entry.is_null() {
        // SAFETY: a node of getifaddrs's list, alive until freeifaddrs.
        let ent = unsafe { &*entry };
        entry = ent.ifa_next;
        let flags = ent.ifa_flags as i32;
        // libuv's uv__ifaddr_exclude.
        if flags & libc::IFF_UP == 0 || flags & libc::IFF_RUNNING == 0 || ent.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: getifaddrs's names are C strings.
        let name = unsafe { owned(ent.ifa_name) }.unwrap_or_default();
        // SAFETY: ifa_addr is a socket address of its family.
        let family = i32::from(unsafe { (*ent.ifa_addr).sa_family });
        if family == LINK_FAMILY {
            // SAFETY: a link-level address.
            macs.push((name, unsafe { mac_of(ent.ifa_addr) }));
            continue;
        }
        // SAFETY: ifa_addr and ifa_netmask are socket addresses of their families.
        let Some((address, scope)) = (unsafe { ip_of(ent.ifa_addr) }) else { continue };
        let netmask = match (unsafe { ip_of(ent.ifa_netmask) }, address) {
            (Some((netmask, _)), _) => netmask,
            (None, IpAddr::V4(_)) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            (None, IpAddr::V6(_)) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        addresses.push(InterfaceAddress {
            name,
            address,
            netmask,
            mac: [0; 6],
            internal: flags & libc::IFF_LOOPBACK != 0,
            scope_id: if address.is_ipv6() { scope } else { None },
        });
    }
    // SAFETY: the list getifaddrs gave.
    unsafe { libc::freeifaddrs(list) };
    for address in &mut addresses {
        if let Some((_, mac)) = macs.iter().find(|(name, _)| *name == address.name) {
            address.mac = *mac;
        }
    }
    Ok(addresses)
}

/// `uv_os_get_passwd`: the effective user's entry.
pub fn passwd() -> io::Result<Passwd> {
    // SAFETY: geteuid cannot fail.
    passwd_of(unsafe { libc::geteuid() })
}

/// The entry of user `uid`.
pub fn passwd_of(uid: u32) -> io::Result<Passwd> {
    let mut size = 4096usize;
    loop {
        let mut buffer = vec![0 as c_char; size];
        // SAFETY: passwd is plain data, filled by getpwuid_r into `buffer`.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let status = unsafe { libc::getpwuid_r(uid, &mut entry, buffer.as_mut_ptr(), size, &mut result) };
        if status == libc::ERANGE {
            size *= 2;
            continue;
        }
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        if result.is_null() {
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        // SAFETY: the entry's strings point into `buffer`, alive here.
        return Ok(unsafe {
            Passwd {
                username: owned(entry.pw_name).unwrap_or_default(),
                uid: entry.pw_uid,
                gid: entry.pw_gid,
                shell: owned(entry.pw_shell),
                homedir: owned(entry.pw_dir).unwrap_or_default(),
            }
        });
    }
}

/// `uv_os_getpriority`.
pub fn get_priority(pid: i32) -> io::Result<i32> {
    // getpriority may return -1 as a priority: errno tells.
    // SAFETY: errno is this thread's.
    unsafe { *errno() = 0 };
    let priority = unsafe { libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t) };
    if priority == -1 && unsafe { *errno() } != 0 {
        return Err(last_error());
    }
    Ok(priority)
}

/// `uv_os_setpriority`.
pub fn set_priority(pid: i32, priority: i32) -> io::Result<()> {
    // SAFETY: setpriority only takes numbers.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, priority) } != 0 {
        return Err(last_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn errno() -> *mut libc::c_int {
    // SAFETY: this thread's errno.
    unsafe { libc::__error() }
}
#[cfg(not(target_os = "macos"))]
fn errno() -> *mut libc::c_int {
    // SAFETY: this thread's errno.
    unsafe { libc::__errno_location() }
}

/// Node's `os.constants.errno` (node_constants.cc's `DefineErrnoConstants`): the ones
/// this system defines, in Node's order.
pub fn errno_constants() -> Vec<(&'static str, i32)> {
    vec![
        ("E2BIG", libc::E2BIG), ("EACCES", libc::EACCES), ("EADDRINUSE", libc::EADDRINUSE),
        ("EADDRNOTAVAIL", libc::EADDRNOTAVAIL), ("EAFNOSUPPORT", libc::EAFNOSUPPORT), ("EAGAIN", libc::EAGAIN),
        ("EALREADY", libc::EALREADY), ("EBADF", libc::EBADF), ("EBADMSG", libc::EBADMSG), ("EBUSY", libc::EBUSY),
        ("ECANCELED", libc::ECANCELED), ("ECHILD", libc::ECHILD), ("ECONNABORTED", libc::ECONNABORTED),
        ("ECONNREFUSED", libc::ECONNREFUSED), ("ECONNRESET", libc::ECONNRESET), ("EDEADLK", libc::EDEADLK),
        ("EDESTADDRREQ", libc::EDESTADDRREQ), ("EDOM", libc::EDOM), ("EDQUOT", libc::EDQUOT), ("EEXIST", libc::EEXIST),
        ("EFAULT", libc::EFAULT), ("EFBIG", libc::EFBIG), ("EHOSTUNREACH", libc::EHOSTUNREACH), ("EIDRM", libc::EIDRM),
        ("EILSEQ", libc::EILSEQ), ("EINPROGRESS", libc::EINPROGRESS), ("EINTR", libc::EINTR), ("EINVAL", libc::EINVAL),
        ("EIO", libc::EIO), ("EISCONN", libc::EISCONN), ("EISDIR", libc::EISDIR), ("ELOOP", libc::ELOOP),
        ("EMFILE", libc::EMFILE), ("EMLINK", libc::EMLINK), ("EMSGSIZE", libc::EMSGSIZE), ("EMULTIHOP", libc::EMULTIHOP),
        ("ENAMETOOLONG", libc::ENAMETOOLONG), ("ENETDOWN", libc::ENETDOWN), ("ENETRESET", libc::ENETRESET),
        ("ENETUNREACH", libc::ENETUNREACH), ("ENFILE", libc::ENFILE), ("ENOBUFS", libc::ENOBUFS), ("ENODATA", libc::ENODATA),
        ("ENODEV", libc::ENODEV), ("ENOENT", libc::ENOENT), ("ENOEXEC", libc::ENOEXEC), ("ENOLCK", libc::ENOLCK),
        ("ENOLINK", libc::ENOLINK), ("ENOMEM", libc::ENOMEM), ("ENOMSG", libc::ENOMSG), ("ENOPROTOOPT", libc::ENOPROTOOPT),
        ("ENOSPC", libc::ENOSPC), ("ENOSR", libc::ENOSR), ("ENOSTR", libc::ENOSTR), ("ENOSYS", libc::ENOSYS),
        ("ENOTCONN", libc::ENOTCONN), ("ENOTDIR", libc::ENOTDIR), ("ENOTEMPTY", libc::ENOTEMPTY), ("ENOTSOCK", libc::ENOTSOCK),
        ("ENOTSUP", libc::ENOTSUP), ("ENOTTY", libc::ENOTTY), ("ENXIO", libc::ENXIO), ("EOPNOTSUPP", libc::EOPNOTSUPP),
        ("EOVERFLOW", libc::EOVERFLOW), ("EPERM", libc::EPERM), ("EPIPE", libc::EPIPE), ("EPROTO", libc::EPROTO),
        ("EPROTONOSUPPORT", libc::EPROTONOSUPPORT), ("EPROTOTYPE", libc::EPROTOTYPE), ("ERANGE", libc::ERANGE),
        ("EROFS", libc::EROFS), ("ESPIPE", libc::ESPIPE), ("ESRCH", libc::ESRCH), ("ESTALE", libc::ESTALE),
        ("ETIME", libc::ETIME), ("ETIMEDOUT", libc::ETIMEDOUT), ("ETXTBSY", libc::ETXTBSY),
        ("EWOULDBLOCK", libc::EWOULDBLOCK), ("EXDEV", libc::EXDEV),
    ]
}

/// Node's `os.constants.dlopen` (`DefineDLopenConstants`).
pub fn dlopen_constants() -> Vec<(&'static str, i32)> {
    #[cfg_attr(not(all(target_os = "linux", target_env = "gnu")), allow(unused_mut))]
    let mut constants = vec![
        ("RTLD_LAZY", libc::RTLD_LAZY),
        ("RTLD_NOW", libc::RTLD_NOW),
        ("RTLD_GLOBAL", libc::RTLD_GLOBAL),
        ("RTLD_LOCAL", libc::RTLD_LOCAL),
    ];
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    constants.push(("RTLD_DEEPBIND", libc::RTLD_DEEPBIND));
    constants
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_describes_itself() {
        let cpus = cpu_info().unwrap();
        assert!(!cpus.is_empty());
        assert!(cpus.iter().all(|cpu| !cpu.model.is_empty() && cpu.user + cpu.sys + cpu.idle > 0));
        assert!(total_memory() > free_memory());
        assert!(uptime().unwrap() > 0.0);
        assert!(!hostname().unwrap().is_empty());
        assert!(!uname().unwrap().sysname.is_empty());
        assert!(interface_addresses().unwrap().iter().any(|a| a.internal));
        assert_eq!(passwd().unwrap().uid, unsafe { libc::geteuid() });
        assert!((-20..=19).contains(&get_priority(0).unwrap()));
    }
}

/// A resource limit by the name Node's report gives it, then the soft and the hard one; `None` is no limit.
pub type UserLimit = (&'static str, Option<u64>, Option<u64>);

/// `getrlimit` of each limit Node's report lists, in its order.
pub fn user_limits() -> Vec<UserLimit> {
    let limits = [
        ("core_file_size_blocks", libc::RLIMIT_CORE),
        ("data_seg_size_bytes", libc::RLIMIT_DATA),
        ("file_size_blocks", libc::RLIMIT_FSIZE),
        ("max_locked_memory_bytes", libc::RLIMIT_MEMLOCK),
        ("max_memory_size_bytes", libc::RLIMIT_RSS),
        ("open_files", libc::RLIMIT_NOFILE),
        ("stack_size_bytes", libc::RLIMIT_STACK),
        ("cpu_time_seconds", libc::RLIMIT_CPU),
        ("max_user_processes", libc::RLIMIT_NPROC),
        ("virtual_memory_bytes", libc::RLIMIT_AS),
    ];
    let known = |value: libc::rlim_t| (value != libc::RLIM_INFINITY).then_some(value as u64);
    let read = |(name, which)| {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: the call fills `limit`.
        let failed = unsafe { libc::getrlimit(which, &mut limit) } != 0;
        (!failed).then(|| (name, known(limit.rlim_cur), known(limit.rlim_max)))
    };
    limits.into_iter().filter_map(read).collect()
}

/// The files of the libraries this process has loaded.
#[cfg(target_os = "macos")]
pub fn loaded_libraries() -> Vec<String> {
    unsafe extern "C" {
        fn _dyld_get_image_name(index: u32) -> *const c_char;
    }
    // SAFETY: the name of an image is null or a string that lives as long as the image does, and it is
    // copied at once.
    let name = |index| unsafe {
        let name = _dyld_get_image_name(index);
        (!name.is_null()).then(|| CStr::from_ptr(name).to_string_lossy().into_owned())
    };
    (0..).map_while(name).collect()
}

#[cfg(target_os = "linux")]
pub fn loaded_libraries() -> Vec<String> {
    unsafe extern "C" fn add(info: *mut libc::dl_phdr_info, _: libc::size_t, list: *mut libc::c_void) -> libc::c_int {
        // SAFETY: the call gives an entry that is valid until this returns, and `list` as it was given.
        let (name, list) = unsafe { (CStr::from_ptr((*info).dlpi_name), &mut *list.cast::<Vec<String>>()) };
        if !name.is_empty() {
            list.push(name.to_string_lossy().into_owned());
        }
        0
    }
    let mut list = Vec::new();
    // SAFETY: `add` takes what it is given here.
    unsafe { libc::dl_iterate_phdr(Some(add), (&raw mut list).cast()) };
    list
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn loaded_libraries() -> Vec<String> {
    Vec::new()
}

/// The date and time of day here: year, month (from 1), day, hour, minute and second.
pub fn local_time() -> [i32; 6] {
    // SAFETY: all zeros is a valid `tm`, and the call fills it.
    let time = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut time: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut time);
        time
    };
    [time.tm_year + 1900, time.tm_mon + 1, time.tm_mday, time.tm_hour, time.tm_min, time.tm_sec]
}

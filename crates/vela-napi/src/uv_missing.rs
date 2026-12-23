//! The rest of libuv's functions, which addons are not given yet: they say so, with `UV_ENOSYS` where
//! libuv returns an error, so that nothing pretends to work. Those that ask of what no function
//! here makes answer as for nothing. docs/napi.md lists what there is.

use crate::*;

const UV_ENOSYS: c_int = -libc::ENOSYS;

macro_rules! answers {
    ($type:ty = $value:expr => $($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> $type {
            $value
        }
    )*};
}

/// Where no answer can tell, the process ends rather than go on wrongly.
macro_rules! fatal {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() {
            eprintln!(concat!("An addon called ", stringify!($name), ", which Vela does not have."));
            std::process::abort();
        }
    )*};
}

answers! { c_int = UV_ENOSYS =>
    uv_replace_allocator uv_loop_init uv_loop_configure uv_loop_fork uv_run uv_shutdown uv_send_buffer_size
    uv_recv_buffer_size uv_pipe uv_socketpair uv_listen uv_accept uv_read_start uv_read_stop uv_write
    uv_write2 uv_try_write uv_try_write2 uv_stream_set_blocking uv_tcp_init uv_tcp_init_ex uv_tcp_open
    uv_tcp_nodelay uv_tcp_keepalive uv_tcp_keepalive_ex uv_tcp_simultaneous_accepts uv_tcp_bind
    uv_tcp_getsockname uv_tcp_getpeername uv_tcp_close_reset uv_tcp_connect uv_udp_init uv_udp_init_ex
    uv_udp_open uv_udp_open_ex uv_udp_bind uv_udp_connect uv_udp_getpeername uv_udp_getsockname
    uv_udp_set_membership uv_udp_set_source_membership uv_udp_set_multicast_loop uv_udp_set_multicast_ttl
    uv_udp_set_multicast_interface uv_udp_set_broadcast uv_udp_set_ttl uv_udp_send uv_udp_try_send
    uv_udp_try_send2 uv_udp_recv_start uv_udp_using_recvmmsg uv_udp_recv_stop uv_tty_init uv_tty_set_mode
    uv_tty_reset_mode uv_tty_get_winsize uv_tty_get_vterm_state uv_pipe_init uv_pipe_open uv_pipe_bind
    uv_pipe_bind2 uv_pipe_connect2 uv_pipe_getsockname uv_pipe_getpeername uv_pipe_chmod uv_getaddrinfo
    uv_getnameinfo uv_spawn uv_process_kill uv_kill uv_get_process_title uv_set_process_title
    uv_resident_set_memory uv_uptime uv_getrusage uv_getrusage_thread uv_os_homedir uv_os_tmpdir
    uv_os_get_passwd uv_os_get_passwd2 uv_os_get_group uv_os_getpriority uv_os_setpriority
    uv_thread_getpriority uv_thread_setpriority uv_cpu_info uv_cpumask_size uv_interface_addresses
    uv_os_environ uv_os_getenv uv_os_setenv uv_os_unsetenv uv_os_gethostname uv_os_uname uv_metrics_info
    uv_fs_get_system_error uv_fs_close uv_fs_open uv_fs_read uv_fs_unlink uv_fs_write uv_fs_copyfile
    uv_fs_mkdir uv_fs_mkdtemp uv_fs_mkstemp uv_fs_rmdir uv_fs_scandir uv_fs_scandir_next uv_fs_opendir
    uv_fs_readdir uv_fs_closedir uv_fs_stat uv_fs_fstat uv_fs_rename uv_fs_fsync uv_fs_fdatasync
    uv_fs_ftruncate uv_fs_sendfile uv_fs_access uv_fs_chmod uv_fs_utime uv_fs_futime uv_fs_lutime uv_fs_lstat
    uv_fs_link uv_fs_symlink uv_fs_readlink uv_fs_realpath uv_fs_fchmod uv_fs_chown uv_fs_fchown uv_fs_lchown
    uv_fs_statfs uv_fs_poll_init uv_fs_poll_start uv_fs_poll_stop uv_fs_poll_getpath uv_signal_init
    uv_signal_start uv_signal_start_oneshot uv_signal_stop uv_fs_event_init uv_fs_event_start uv_fs_event_stop
    uv_fs_event_getpath uv_ip4_addr uv_ip6_addr uv_ip4_name uv_ip6_name uv_ip_name uv_inet_ntop uv_inet_pton
    uv_random uv_if_indextoname uv_if_indextoiid uv_exepath uv_cwd uv_chdir uv_clock_gettime uv_dlopen
    uv_dlsym uv_gettimeofday uv_thread_setaffinity uv_thread_getaffinity uv_thread_getcpu uv_thread_setname
    uv_thread_getname uv_utf16_to_wtf8
}

answers! { isize = UV_ENOSYS as isize =>
    uv_fs_get_result
}

// Of nothing.
answers! { c_int = 0 =>
    uv_is_readable uv_is_writable uv_guess_handle uv_pipe_pending_count uv_pipe_pending_type
    uv_process_get_pid
}

answers! { u64 = 0 =>
    uv_stream_get_write_queue_size uv_write_nwritten uv_udp_get_send_queue_size uv_udp_get_send_queue_count
    uv_metrics_idle_time uv_get_free_memory uv_get_total_memory uv_get_constrained_memory
    uv_get_available_memory
}

answers! { *const c_void = std::ptr::null() =>
    uv_fs_get_ptr uv_fs_get_path uv_fs_get_statbuf
}

answers! { c_int = -1 =>
    uv_fs_get_type
}

// Nothing to free, or nothing done on Unix by libuv either.
answers! { () = () =>
    uv_library_shutdown uv_loop_delete uv_tty_set_vterm_state uv_pipe_pending_instances uv_freeaddrinfo
    uv_os_free_passwd uv_os_free_group uv_free_cpu_info uv_free_interface_addresses uv_os_free_environ
    uv_fs_req_cleanup uv_dlclose
}

fatal! {
    uv_stop uv_print_all_handles uv_print_active_handles uv_pipe_connect uv_setup_args uv_loadavg
    uv_disable_stdio_inheritance uv_utf16_length_as_wtf8 uv_wtf8_length_as_utf16 uv_wtf8_to_utf16
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_dlerror() -> *const c_char {
    c"function not implemented".as_ptr()
}

/// The same thing on Unix.
#[unsafe(no_mangle)]
pub extern "C" fn uv_get_osfhandle(fd: c_int) -> c_int {
    fd
}

#[unsafe(no_mangle)]
pub extern "C" fn uv_open_osfhandle(fd: c_int) -> c_int {
    fd
}

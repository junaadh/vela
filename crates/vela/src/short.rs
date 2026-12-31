//! The commands that are short for one of `vela`'s.

/// Runs `vela command` with this process's arguments: the `vela` beside it, so that both are of one
/// installation.
pub fn run(command: &str) -> std::io::Result<std::process::ExitCode> {
    let vela = std::env::current_exe()?.with_file_name(format!("vela{}", std::env::consts::EXE_SUFFIX));
    let mut process = std::process::Command::new(vela);
    process.arg(command).args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(process.exec())
    }
    #[cfg(not(unix))]
    Ok(std::process::ExitCode::from(process.status()?.code().unwrap_or(1) as u8))
}

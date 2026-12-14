//! Keep the alias on the same installation as the runtime.
fn main() -> std::io::Result<std::process::ExitCode> {
    let vela =
        std::env::current_exe()?.with_file_name(format!("vela{}", std::env::consts::EXE_SUFFIX));
    let mut command = std::process::Command::new(vela);
    command.arg("x").args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    Ok(std::process::ExitCode::from(
        command.status()?.code().unwrap_or(1) as u8,
    ))
}

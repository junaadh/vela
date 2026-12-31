//! `velac`: `vela build`.
mod short;

fn main() -> std::io::Result<std::process::ExitCode> {
    short::run("build")
}

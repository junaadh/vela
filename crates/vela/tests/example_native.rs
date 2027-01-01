//! `examples/native-app`, built and run as its README says.
#![cfg(all(unix, feature = "cli", feature = "node", feature = "ffi"))]

use std::path::{Path, PathBuf};
use std::process::Command;

/// A copy of the example, without what a build of it has left behind.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".vela" || name == "dist" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(name));
        } else {
            std::fs::copy(entry.path(), to.join(name)).unwrap();
        }
    }
}

fn output(mut command: Command) -> String {
    let output = command.env("NO_COLOR", "1").output().unwrap();
    assert!(output.status.success(), "{command:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn vela(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vela"));
    command.args(args).current_dir(dir);
    output(command)
}

const CELSIUS: &str = "7 readings\naverage 16.0 C, mild\nhighest 21.5 C\n";

#[test]
fn the_example_builds_and_runs() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("example-native");
    let _ = std::fs::remove_dir_all(&dir);
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/native-app"), &dir);
    let report: PathBuf = dir.join("dist/report");
    let ran = || output(Command::new(&report));

    vela(&dir, &["build", "--prepare"]);
    assert!(!report.exists());
    assert_eq!(vela(&dir, &["src/main.ts"]), CELSIUS);
    vela(&dir, &["build"]);
    assert_eq!(ran(), CELSIUS);
    vela(&dir, &["build", "--set", "unit=fahrenheit"]);
    assert_eq!(ran(), "7 readings\naverage 60.8 F, mild\nhighest 70.7 F\n");

    // With TypeScript (see build_types.rs), the whole of it checks.
    if let Some(typescript) = std::env::var_os("VELA_TYPESCRIPT") {
        let tsc = Path::new(&typescript).join("bin/tsc");
        vela(&dir, &[tsc.to_str().unwrap(), "-p", "."]);
    }
}

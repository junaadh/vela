//! The builtins (`src/builtins/*.ts`) type-check under `strict` against their own
//! declarations (`vela.d.ts`), with no TypeScript standard library: they are the
//! standard library. Skipped, with a note, when `tsc` is not installed.

use std::path::Path;
use std::process::Command;

#[test]
fn builtins_type_check() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/builtins");
    let output = match Command::new("tsc").arg("-p").arg(&dir).output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipped: tsc is not installed ({error})");
            return;
        }
    };
    assert!(
        output.status.success(),
        "tsc found errors in the builtins:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

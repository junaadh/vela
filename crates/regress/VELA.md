# regress 0.12.0, with limits

The `regress` crate (https://github.com/ridiculousfish/regress, MIT or Apache-2.0) as published, without its tests, and with one change: a search can be given a number of steps and of bytes (`Matches::limited`), so that a pattern that backtracks without end stops at the program's own limits. The changes are in `src/classicalbacktrack.rs` (look for "Vela") and `src/exec.rs` (a field's visibility). The workspace uses it through `[patch.crates-io]`.

To update: copy the new version here and make that change again.

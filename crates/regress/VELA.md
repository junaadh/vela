# regress 0.12.0, with limits

The `regress` crate (https://github.com/ridiculousfish/regress, MIT or Apache-2.0) as published, without its tests, and with these changes: a search can be given a number of steps and of bytes (`Matches::limited`), so that a pattern that backtracks without end stops at the program's own limits. The changes are in `src/classicalbacktrack.rs` (look for "Vela") and `src/exec.rs` (a field's visibility).

Changes for speed, also marked "Vela": a bracket has a table for the code points below 256 (`insn::Bracket`); a greedy loop over one class remembers where it ended (`Run`), so a long run is gone through once and not from each start in it, and goes back only to places with the character that has to follow.

And a fix: going back into a group, it has not ended (`EndCaptureGroup`), so a backreference to it inside it matches nothing.

The workspace uses it through `[patch.crates-io]`.

To update: copy the new version here and make these changes again.

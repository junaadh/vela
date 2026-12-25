# regress 0.12.0, with limits

The `regress` crate (https://github.com/ridiculousfish/regress, MIT or Apache-2.0) as published, without its tests, and with these changes: a search can be given a number of steps and of bytes (`Matches::limited`), so that a pattern that backtracks without end stops at the program's own limits. The changes are in `src/classicalbacktrack.rs` (look for "Vela") and `src/exec.rs` (a field's visibility).

Changes for speed, also marked "Vela": a bracket has a table for the code points below 256 (`insn::Bracket`); a greedy loop over one class remembers where it ended (`Run`), so a long run is gone through once and not from each start in it, and goes back only to places with the character that has to follow.

Also for speed: with `utf16`, the start predicate is the code units a match can start with (`insn::StartUnits`, from `src/startpredicate.rs`), and a search of UTF-16 goes to the first of them or ends at once (`src/api.rs`, `src/exec.rs`).

And a fix: going back into a group, it has not ended (`EndCaptureGroup`), so a backreference to it inside it matches nothing.

More fixes: a loop in a loop keeps its count when matching goes back into an earlier round (`EnterLoop`), without which some patterns never ended; a pattern in UTF-16 without `u` is read by code units (`Regex::from_utf16`); with `u` a search also tries the places between the halves of a pair, where only empty matches are and no backreference ends (`splits_pair`), and a backreference in its own group is nothing, all as in V8; and the groups of a lookbehind, which are read from right to left, keep their names (`src/emit.rs`).

The workspace uses it through `[patch.crates-io]`.

To update: copy the new version here and make these changes again.

# regress 0.12.0, with limits

The `regress` crate (https://github.com/ridiculousfish/regress, MIT or Apache-2.0) as published, without its tests, and with these changes: a search can be given a number of steps and of bytes (`Matches::limited`), so that a pattern that backtracks without end stops at the program's own limits. The changes are in `src/classicalbacktrack.rs` (look for "Vela") and `src/exec.rs` (a field's visibility).

Changes for speed, also marked "Vela": a bracket has a table for the code points below 256 (`insn::Bracket`); a greedy loop over one class remembers where it ended (`Run`), so a long run is gone through once and not from each start in it, and goes back only to places with the character that has to follow. A non-greedy loop over one class goes one character on when matching comes back for it, instead of first looking for the last place it could get to, which was the rest of the text, from every start. The tests of these are at the end of `src/classicalbacktrack.rs`. A search for a sticky match (`Matches::once`) tries one place, and the backtrack stack starts with room for 32, so that a search does not grow it from one.

Also for speed: with `utf16`, the start predicate is the code units a match can start with (`insn::StartUnits`, from `src/startpredicate.rs`), and a search of UTF-16 goes to the first of them or ends at once (`src/api.rs`, `src/exec.rs`). A pattern that starts with a multiline `^` is tried only where a line starts (`StartUnits::find_line`).

And a fix: going back into a group, it has not ended (`EndCaptureGroup`), so a backreference to it inside it matches nothing.

More fixes: a loop in a loop keeps its count when matching goes back into an earlier round (`EnterLoop`), without which some patterns never ended; a pattern in UTF-16 without `u` is read by code units (`Regex::from_utf16`); with `u` a search also tries the places between the halves of a pair, where only empty matches are and no backreference ends (`splits_pair`), and a backreference in its own group is nothing, all as in V8; and the groups of a lookbehind, which are read from right to left, keep their names (`src/emit.rs`).

What a pattern means, as in V8 (`src/parse.rs`, `src/unicode.rs`, `src/v8.rs`):

- `v` is `u` with other classes, so it sets both flags.
- Without `u` the characters of a class have their other cases by uppercase, as literal ones do, and no character past ASCII is one of ASCII (`TO_UPPERCASE` has no `ı` and no `ſ`).
- With `i` a class gets all cases before it is inverted (`[\W]`) and before `&&` and `--` (`ClassSet`). `\q{a|}` matches the empty string last, and `[^\q{ab}]` is refused.
- Without `u`, `\u{61}` is 61 times `u` and two escaped halves are two characters.
- `\b` and `\B` take no quantifier.
- The parser's errors are V8's words.

Where V8 differs from the specification, Vela does not follow it. With Node 26: after a group with modifiers, a class can have the group's `i` instead of its own (`/(?-i:)[s-z]/iu` does not match `ſ`, `/(?-i:)\P{Lu}/iv` matches `a`); with `iv`, a single character in `\q{}` matches only some of its cases (`/[\q{ba|k}]/iv` does not match `K`), and so does `[^\q{B}]`. The tables are of an older Unicode than Node's 18, so characters that are new in it differ (`/ß/iu` does not match U+1DF95).

The workspace uses it through `[patch.crates-io]`.

To update: copy the new version here and make these changes again.

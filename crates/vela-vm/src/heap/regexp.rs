//! Regular expressions: patterns compiled by `regress` (an ECMAScript engine), cached by
//! source and flags, and matched over UTF-16 strings. Everything a program sees of a
//! `RegExp` (`lastIndex`, the flags, `exec`'s result) is the prelude's
//! (builtins/regexp.ts); the VM only compiles and matches.

use super::Heap;
use super::direct::Direct;
use super::sequence::{Ends, NO_ENDS, Sequence};
use crate::{Fault, RunError};
use crate::value::{Pool, S, V, Val, Units, View, run_while};
use crate::FastMap;
use std::hash::BuildHasher;

/// Legacy `RegExp` static state (`input`/`$_`, `lastMatch`/`$&`, `lastParen`/`$+`,
/// `leftContext`/`$``, `rightContext`/`$'`, `$1`..`$9`). Stores the matched subject and
/// ranges without allocating strings until a property is read.
#[derive(Clone, Copy)]
pub(crate) struct RegExpLegacy {
    pub(crate) subject: Val,
    pub(crate) input: Val,
    start: u32,
    end: u32,
    captures: [(u32, u32); 9],
    last_paren: (u32, u32),
}

const NO_RANGE: (u32, u32) = (u32::MAX, u32::MAX);

impl Default for RegExpLegacy {
    fn default() -> Self {
        let empty = Val::str(crate::value::EMPTY);
        Self {
            subject: empty,
            input: empty,
            start: 0,
            end: 0,
            captures: [NO_RANGE; 9],
            last_paren: NO_RANGE,
        }
    }
}

/// Direct-mapped cache size for constant RegExp literal `(source, flags) -> pattern index`.
const LITERAL_CACHE: usize = 64;

/// Every pattern compiled so far, by source and flags. A compiled pattern is a pure
/// function of those, so it is kept for the VM's life and shared by every `RegExp`
/// made from the same source.
#[derive(Default)]
pub(crate) struct Regexps {
    items: Vec<Pattern>,
    /// By the hash of the source and flags, or the first free number after it.
    by_hash: FastMap<u64, u32>,
    /// Direct-mapped `(source_bits, flags_bits, pattern_index)` for non-heap string literals.
    literals: Vec<(u64, u64, u32)>,
}

impl Regexps {
    /// Clears cached `(source, flags)` literal bits on heap reset (const ids depend on the program).
    pub(crate) fn clear_literals(&mut self) {
        for pattern in &mut self.items {
            pattern.groups_shape = super::NO_SHAPE;
        }
        for entry in &mut self.literals {
            entry.2 = u32::MAX;
        }
    }

    #[inline(always)]
    fn literal_slot(sb: u64, fb: u64) -> usize {
        ((sb ^ fb.rotate_left(17)) as usize) & (LITERAL_CACHE - 1)
    }

    /// The pattern compiled from `source` and `flags`, or the hash to keep it under.
    fn find(&self, source: &[u16], flags: &[u16]) -> Result<u32, u64> {
        let mut hash = self.by_hash.hasher().hash_one((source, flags));
        while let Some(&index) = self.by_hash.get(&hash) {
            let pattern = &self.items[index as usize];
            if *pattern.source == *source && *pattern.flags == *flags {
                return Ok(index);
            }
            hash = hash.wrapping_add(1);
        }
        Err(hash)
    }
}

struct Pattern {
    source: Box<[u16]>,
    flags: Box<[u16]>,
    regex: regress::Regex,
    unicode: bool,
    global: bool,
    sticky_or_indices: bool,
    /// Conservative flag: false when `source` cannot contain a named capture group `(?<name>...)`.
    has_named: bool,
    /// The named groups with their places among the captures; `None` when only the engine can tell.
    names: Option<Names>,
    /// The structure of a match's `groups`, once one was made; for names that differ.
    groups_shape: u32,
    starts: Option<Starts>,
    /// What matches it instead of `regex`, if it is simple enough.
    sequence: Option<Sequence>,
}

type Names = Box<[(Box<[u16]>, usize)]>;

/// The named groups of the valid pattern `source`, in order, with their places among all the
/// groups. `None` for a name with an escape, and for `v`, whose classes nest.
fn group_names(source: &[u16], flags: &str) -> Option<Names> {
    if flags.contains('v') {
        return None;
    }
    let is = |at: usize, unit: u8| source.get(at) == Some(&u16::from(unit));
    let (mut names, mut groups, mut class, mut at) = (Vec::new(), 0, false, 0);
    while at < source.len() {
        if is(at, b'\\') {
            at += 1;
        } else if class {
            class = !is(at, b']');
        } else if is(at, b'[') {
            class = true;
        } else if is(at, b'(') && !is(at + 1, b'?') {
            groups += 1;
        } else if is(at, b'(') && is(at + 2, b'<') && !is(at + 3, b'=') && !is(at + 3, b'!') {
            let name = &source[at + 3..];
            let name = &name[..name.iter().position(|&unit| unit == u16::from(b'>'))?];
            if name.contains(&u16::from(b'\\')) {
                return None;
            }
            names.push((name.into(), groups));
            groups += 1;
            at += 3 + name.len();
        }
        at += 1;
    }
    Some(names.into())
}

/// From this many units on, looking for how a match starts first pays off.
const LONG: usize = 64;

impl Pattern {
    /// The match of `sequence`, this pattern's, at or after `from`.
    fn next<T: Copy + Into<u16>>(&self, sequence: &Sequence, text: &[T], mut from: usize, ends: &mut Ends, steps: &mut u64) -> Option<std::ops::Range<usize>> {
        let Some(starts) = self.starts.as_ref().filter(|starts| !starts.anchored && text.len() >= from + LONG) else {
            return sequence.find(text, from, ends, steps);
        };
        loop {
            let at = starts.find(text, from)?;
            if let Some(found) = sequence.match_at(text, at, ends, steps) {
                return Some(found);
            }
            if *steps == 0 {
                return None;
            }
            from = at + 1;
        }
    }

    /// Passes `each` the matches of `sequence`, this pattern's, at or after `from`, until it
    /// returns false or no step is left.
    fn each<T: Copy + Into<u16>>(&self, sequence: &Sequence, text: &[T], mut from: usize, steps: &mut u64, mut each: impl FnMut(Found) -> bool) {
        let mut ends = NO_ENDS;
        while from <= text.len()
            && let Some(range) = self.next(sequence, text, from, &mut ends, steps)
        {
            from = range.end + usize::from(range.is_empty());
            if !each(Found { range, groups: None, own: sequence.captures(&ends) }) {
                break;
            }
        }
    }
}

/// The code units a match must start with, when they are few and the pattern is simple
/// enough to tell: where none of them is, the engine need not look.
struct Starts {
    /// Unused places repeat the first.
    units: [u16; 8],
    alternatives: Vec<Alternative>,
    /// The pattern is no more than one of them.
    whole: bool,
    /// A match starts where the text does (`^`).
    anchored: bool,
    /// When every match starts with the same text of two or more characters: its first and
    /// last, and how far apart they are.
    pair: Option<(u16, u16, usize)>,
}

/// What one alternative of a pattern starts with: one of `first`, and the text `then`.
struct Alternative {
    first: Box<[u16]>,
    then: Box<[u16]>,
}

impl Starts {
    /// Those of pattern `source`.
    fn of(source: &[u16], flags: &str) -> Option<Starts> {
        if flags.contains(['i', 'u', 'v']) {
            return None;
        }
        let mut units = Vec::new();
        let mut alternatives = Vec::new();
        let anchored = source.first() == Some(&u16::from(b'^'));
        if anchored && (flags.contains('m') || next_alternative(source, 1).is_some()) {
            return None;
        }
        let (mut at, mut whole) = (usize::from(anchored), true);
        loop {
            let first = units.len();
            let next = first_atom(source, at, &mut units)?;
            if units.len() > 8 || units.iter().any(|unit| (0xD800..0xE000).contains(unit)) {
                return None;
            }
            // An atom that may be absent, or (`{`) that might be.
            if next < source.len() && b"*?{".iter().any(|&c| source[next] == u16::from(c)) {
                return None;
            }
            alternatives.push(Alternative { first: units[first..].into(), then: literal(source, next).into() });
            whole &= next == source.len();
            match next_alternative(source, next) {
                Some(alternative) => (at, whole) = (alternative, false),
                None => break,
            }
        }
        let mut all = [*units.first()?; 8];
        all[..units.len()].copy_from_slice(&units);
        let pair = match &alternatives[..] {
            [Alternative { first, then }] if first.len() == 1 => then.last().map(|&last| (first[0], last, then.len())),
            _ => None,
        };
        Some(Starts { units: all, alternatives, whole, anchored, pair })
    }

    /// The first place in `text`, at or after `from`, where a match may start.
    fn find<T: Copy + Into<u16>>(&self, text: &[T], mut from: usize) -> Option<usize> {
        let other = |unit: T| self.units.iter().fold(true, |all, &start| all & (unit.into() != start));
        loop {
            let at = match self.pair {
                _ if self.anchored => from,
                // Two characters at once: one alone stops at every `c` before the next `css-`.
                Some((first, last, apart)) => {
                    let far = text.get(from + apart..)?;
                    let near = &text[from..from + far.len()];
                    from + near
                        .chunks(32)
                        .zip(far.chunks(32))
                        .position(|(near, far)| near.iter().zip(far).fold(false, |any, (&a, &b)| any | ((a.into() == first) & (b.into() == last))))
                        .map(|chunk| chunk * 32)
                        .and_then(|at| Some(at + near[at..].iter().zip(&far[at..]).position(|(&a, &b)| a.into() == first && b.into() == last)?))?
                }
                None => from + run_while(&text[from..], other),
            };
            if self.anchored && at > 0 {
                return None;
            }
            let unit = (*text.get(at)?).into();
            let rest = &text[at + 1..];
            let follows = |then: &[u16]| rest.len() >= then.len() && rest.iter().zip(then).all(|(&a, &b)| a.into() == b);
            if self.alternatives.iter().any(|one| one.first.contains(&unit) && follows(&one.then)) {
                return Some(at);
            }
            from = at + 1;
        }
    }
}

/// The plain text the pattern goes on with at `source[at]`: what any match has there.
fn literal(source: &[u16], mut at: usize) -> Vec<u16> {
    let is = |at: usize, set: &[u8]| source.get(at).is_some_and(|&unit| set.iter().any(|&c| unit == u16::from(c)));
    let mut out = Vec::new();
    while !is(at, b"[](){}^$.*+?|")
        && let Some((unit, next)) = character(source, at)
        && !(0xD800..0xE000).contains(&unit)
        && !is(next, b"*?{")
    {
        out.push(unit);
        at = next;
    }
    out
}

/// Adds what the one-character atom at `source[at]` matches to `units`: where it ends.
/// `None` for any other atom, and for one that matches more than a few characters.
fn first_atom(source: &[u16], at: usize, units: &mut Vec<u16>) -> Option<usize> {
    let byte = |at: usize| source.get(at).map(|&unit| u8::try_from(unit).unwrap_or(0));
    match byte(at)? {
        b'[' if byte(at + 1) != Some(b'^') => {
            let mut at = at + 1;
            while byte(at)? != b']' {
                let (low, next) = character(source, at)?;
                at = next;
                if byte(at)? != b'-' || byte(at + 1)? == b']' {
                    units.push(low);
                    continue;
                }
                let (high, next) = character(source, at + 1)?;
                if high.checked_sub(low)? >= 8 {
                    return None;
                }
                units.extend(low..=high);
                at = next;
            }
            Some(at + 1)
        }
        b'[' | b']' | b'(' | b')' | b'{' | b'}' | b'^' | b'$' | b'.' | b'*' | b'+' | b'?' | b'|' => None,
        _ => {
            let (unit, next) = character(source, at)?;
            units.push(unit);
            Some(next)
        }
    }
}

/// The character at `source[at]`, written as itself or with a simple escape, and where it
/// ends.
fn character(source: &[u16], at: usize) -> Option<(u16, usize)> {
    let unit = *source.get(at)?;
    if unit != u16::from(b'\\') {
        return Some((unit, at + 1));
    }
    let escaped = u8::try_from(*source.get(at + 1)?).ok()?;
    match escaped {
        b'n' => Some((0x0A, at + 2)),
        b'r' => Some((0x0D, at + 2)),
        b't' => Some((0x09, at + 2)),
        b'u' => {
            let digits = String::from_utf16(source.get(at + 2..at + 6)?).ok()?;
            let hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
            Some((u16::from_str_radix(&digits, 16).ok().filter(|_| hex)?, at + 6))
        }
        _ if escaped.is_ascii_punctuation() => Some((u16::from(escaped), at + 2)),
        _ => None,
    }
}

/// Where the next alternative starts after `source[at]`, outside any group.
fn next_alternative(source: &[u16], mut at: usize) -> Option<usize> {
    let (mut depth, mut class) = (0, false);
    while let Some(&unit) = source.get(at) {
        at += 1;
        match u8::try_from(unit).unwrap_or(0) {
            b'\\' => at += 1,
            b']' => class = false,
            _ if class => {}
            b'[' => class = true,
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'|' if depth == 0 => return Some(at),
            _ => {}
        }
    }
    None
}

/// How to match with a plain `RegExp`: where its slots start, `lastIndex` being the first,
/// and what they hold.
struct Matcher {
    start: usize,
    last: f64,
    pattern: Val,
    global: bool,
    has_named: bool,
}

/// Adds the replacement text `with` for match `entry` (`[start, end, cap0_start, cap0_end, ...]`)
/// in `text` to `out`, its `$` patterns filled in (GetSubstitution); `names` are the pattern's.
fn substitute(with: &[u16], text: Units<'_>, entry: &[usize], names: &[(Box<[u16]>, usize)], out: &mut super::TextBuf) {
    let (m_start, m_end, caps) = (entry[0], entry[1], &entry[2..]);
    let cap_count = caps.len() / 2;
    let digit = |at: usize| with.get(at).and_then(|&unit| char::from_u32(unit.into())?.to_digit(10)).map(|digit| digit as usize);
    let mut at = 0;
    while let Some(dollar) = with[at..].iter().position(|&unit| unit == u16::from(b'$')) {
        out.push_units(&with[at..at + dollar]);
        at += dollar;
        let sign = with.get(at + 1).map_or(0, |&unit| u8::try_from(unit).unwrap_or(0));
        let part = match (sign, digit(at + 1)) {
            (b'$', _) => {
                out.push_byte(b'$');
                at += 2;
                continue;
            }
            (b'&', _) => Some((m_start..m_end, 2)),
            (b'`', _) => Some((0..m_start, 2)),
            (b'\'', _) => Some((m_end..text.len(), 2)),
            (b'<', _) if !names.is_empty() => with[at..].iter().position(|&unit| unit == u16::from(b'>')).map(|end| {
                // Of groups with one name, at most one took part.
                let name = &with[at + 2..at + end];
                let place = names.iter().filter(|known| *known.0 == *name).map(|known| known.1 * 2).find(|&i| caps[i] != usize::MAX);
                (place.map_or(0..0, |i| caps[i]..caps[i + 1]), end + 1)
            }),
            (_, Some(one)) => {
                let two = digit(at + 2).map(|next| one * 10 + next).filter(|&two| two <= cap_count);
                let (index, used) = two.map_or((one, 2), |two| (two, 3));
                index.checked_sub(1).filter(|&i| i < cap_count).map(|i| {
                    let (s, e) = (caps[i * 2], caps[i * 2 + 1]);
                    (if s == usize::MAX { 0..0 } else { s..e }, used)
                })
            }
            _ => None,
        };
        match part {
            Some((range, used)) => {
                out.push_part(text, range);
                at += used;
            }
            None => {
                out.push_byte(b'$');
                at += 1;
            }
        }
    }
    out.push_units(&with[at..]);
}

/// A match: where it is, and the engine's account of its groups when it may have any.
pub(crate) struct Found {
    pub(crate) range: std::ops::Range<usize>,
    groups: Option<regress::Match>,
    /// Its groups when the engine had no part in it.
    own: Box<[Option<std::ops::Range<usize>>]>,
}

impl Found {
    pub(crate) fn captures(&self) -> &[Option<std::ops::Range<usize>>] {
        self.groups.as_ref().map_or(&self.own, |found| &found.captures)
    }

    fn named_groups(&self) -> impl Iterator<Item = (&str, Option<std::ops::Range<usize>>)> {
        self.groups.iter().flat_map(|found| found.named_groups())
    }
}

impl From<regress::Match> for Found {
    fn from(found: regress::Match) -> Found {
        Found { range: found.range.clone(), groups: Some(found), own: Box::default() }
    }
}

/// The flags `regress` takes from a `RegExp`'s (`g`, `y` and `d` are the prelude's).
fn engine_flags(flags: &str) -> regress::Flags {
    let mut out = regress::Flags::default();
    for flag in flags.chars() {
        match flag {
            'i' => out.icase = true,
            'm' => out.multiline = true,
            's' => out.dot_all = true,
            'u' => out.unicode = true,
            'v' => out.unicode_sets = true,
            _ => {}
        }
    }
    out
}

/// Code points of a UTF-16 pattern; a lone surrogate stands for itself.
fn code_points(units: &[u16]) -> Vec<u32> {
    char::decode_utf16(units.iter().copied())
        .map(|unit| match unit {
            Ok(c) => u32::from(c),
            Err(lone) => u32::from(lone.unpaired_surrogate()),
        })
        .collect()
}

/// Compiles `source` with `flags`: the message of a `SyntaxError` when it is not a
/// pattern, worded as V8 words it.
pub(crate) fn compile(source: &[u16], flags: &str) -> Result<regress::Regex, String> {
    let points = code_points(source);
    regress::Regex::from_unicode(points.iter().copied(), engine_flags(flags))
        .map_err(|error| v8_message(source, flags, &error.text))
}

/// V8's words for what `regress` found wrong.
/// Whether the first character the parser rejects as an atom in `pattern` is a lone
/// `]`, `{` or `}` (V8's "Lone quantifier brackets") rather than a quantifier with
/// nothing before it ("Nothing to repeat").
fn lone_bracket_first(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    let mut in_class = false;
    // Whether the last thing read can be quantified.
    let mut atom = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
                atom = true;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => {
                in_class = false;
                atom = true;
            }
            _ if in_class => {}
            '*' | '+' | '?' if !atom => return false,
            '*' | '+' | '?' => atom = false,
            ']' | '}' => return true,
            '{' if !atom => return true,
            '(' | '|' | '^' => atom = false,
            _ => atom = true,
        }
    }
    false
}

fn v8_message(source: &[u16], flags: &str, text: &str) -> String {
    let unicode = flags.contains('u') || flags.contains('v');
    let pattern = String::from_utf16_lossy(source);
    let reason = match text {
        "Unbalanced parenthesis" => {
            if unbalanced_close(&pattern) {
                "Unmatched ')'"
            } else {
                "Unterminated group"
            }
        }
        "Unbalanced bracket" => {
            if unicode
                && pattern.trim_end_matches(']').len() < pattern.len()
                && !pattern.contains('[')
            {
                "Lone quantifier brackets"
            } else {
                "Unterminated character class"
            }
        }
        "Quantifier not allowed here" | "Invalid quantifier" => "Nothing to repeat",
        "Invalid braced quantifier" => {
            if unicode {
                "Incomplete quantifier"
            } else {
                "numbers out of order in {} quantifier"
            }
        }
        "Incomplete escape" | "Unterminated escape" => "\\ at end of pattern",
        "Invalid character range" => "Range out of order in character class",
        "Duplicate capture group name" => "Duplicate capture group name",
        "Invalid token at named capture group identifier" => "Invalid capture group name",
        "Invalid named backreference syntax" => "Invalid named reference",
        "Invalid property name"
        | "Invalid property escape"
        | "Invalid character at property escape start" => "Invalid property name",
        "Invalid unicode escape" => "Invalid Unicode escape",
        "Invalid character escape" => "Invalid escape",
        "Invalid group modifier" => "Invalid group",
        "Regular expression is too deeply nested" => "Maximum call stack size exceeded",
        "Unbalanced class set bracket" | "Unbalanced class set string disjunction" => {
            "Unterminated character class"
        }
        other if other.starts_with("Backreference to invalid named capture group") => {
            "Invalid named capture referenced"
        }
        "Invalid atom character" => {
            if unicode && lone_bracket_first(&pattern) {
                "Lone quantifier brackets"
            } else {
                "Nothing to repeat"
            }
        }
        other if other.starts_with("Unexpected char") => {
            if unicode {
                "Lone quantifier brackets"
            } else {
                "Unexpected character"
            }
        }
        other if other.contains("class set") => "Invalid set operation in character class",
        other => other,
    };
    format!("Invalid regular expression: /{pattern}/{flags}: {reason}")
}

/// Whether `pattern` closes a group it never opened (outside classes and escapes).
fn unbalanced_close(pattern: &str) -> bool {
    let mut depth = 0i32;
    let mut class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' if !class => class = true,
            ']' if class => class = false,
            '(' if !class => depth += 1,
            ')' if !class => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// A group's range as the prelude reads it.
fn span(range: Option<std::ops::Range<usize>>) -> [Val; 2] {
    match range {
        Some(range) => [Val::num(range.start as f64), Val::num(range.end as f64)],
        None => [Val::UNDEFINED, Val::UNDEFINED],
    }
}

impl Heap {
    /// `regexpCompile(source, flags)`: the compiled pattern's number, or the message of
    /// the `SyntaxError` it is.
    pub(crate) fn regexp_compile(
        &mut self,
        pool: Pool<'_>,
        source: Val,
        flags: Val,
    ) -> Result<Val, RunError> {
        match self.pattern(pool, source, flags)? {
            Ok(index) => Ok(Val::num(f64::from(index))),
            Err(message) => {
                let units: Vec<u16> = message.encode_utf16().collect();
                self.alloc_str(&units)
            }
        }
    }

    /// The compiled pattern for strings `source` and `flags`, or why it is not one.
    fn pattern(&mut self, pool: Pool<'_>, source: Val, flags: Val) -> Result<Result<u32, String>, RunError> {
        let (V::Str(s), V::Str(f)) = (source.unpack(), flags.unpack()) else {
            return Err(RunError::Fault(Fault::RegExpPattern));
        };
        let literal = !matches!(s, S::Heap { .. }) && !matches!(f, S::Heap { .. });
        let (sb, fb) = (source.raw_bits(), flags.raw_bits());
        if literal && !self.regexps.literals.is_empty() {
            let entry = self.regexps.literals[Regexps::literal_slot(sb, fb)];
            if entry.0 == sb && entry.1 == fb && entry.2 != u32::MAX {
                return Ok(Ok(entry.2));
            }
        }
        let (source, flags) = (super::units(pool, self, s).wide(), super::units(pool, self, f).wide());
        let index = match self.regexps.find(&source, &flags) {
            Ok(index) => index,
            Err(hash) => {
                let text = String::from_utf16_lossy(&flags);
                let regex = match compile(&source, &text) {
                    Ok(regex) => regex,
                    Err(message) => return Ok(Err(message)),
                };
                let has_named = source.windows(4).any(|w| {
                    w[0] == u16::from(b'(')
                        && w[1] == u16::from(b'?')
                        && w[2] == u16::from(b'<')
                        && w[3] != u16::from(b'=')
                        && w[3] != u16::from(b'!')
                });
                let pattern = Pattern {
                    regex,
                    unicode: text.contains(['u', 'v']),
                    global: text.contains('g'),
                    sticky_or_indices: text.contains(['y', 'd']),
                    has_named,
                    names: if has_named { group_names(&source, &text) } else { Some(Box::default()) },
                    groups_shape: super::NO_SHAPE,
                    starts: Starts::of(&source, &text),
                    sequence: Sequence::of(&source, &text),
                    source: (*source).into(),
                    flags: (*flags).into(),
                };
                let index = self.regexps.items.len() as u32;
                self.regexps.items.push(pattern);
                self.regexps.by_hash.insert(hash, index);
                index
            }
        };
        if literal {
            if self.regexps.literals.is_empty() {
                self.regexps.literals.resize(LITERAL_CACHE, (0, 0, u32::MAX));
            }
            self.regexps.literals[Regexps::literal_slot(sb, fb)] = (sb, fb, index);
        }
        Ok(Ok(index))
    }

    /// `regexpLiteral(made, source, flags)`: the value of a literal, with the structure of
    /// `made`, one as `new RegExp` gives it: `lastIndex`, then the compiled pattern, the
    /// source and the flags. The message of the `SyntaxError` if it is not a pattern.
    pub(crate) fn regexp_literal(&mut self, pool: Pool<'_>, made: Val, source: Val, flags: Val) -> Result<Val, RunError> {
        let compiled = self.regexp_compile(pool, source, flags)?;
        if !compiled.is_num() {
            return Ok(compiled);
        }
        let slots = [Val::num(0.0), compiled, source, flags];
        if let V::Object(made_index) = made.unpack()
            && let Some(made_rec) = self.objects.get(made_index).copied()
            && made_rec.proxy == super::NO_PROXY
            && self.shapes.len(made_rec.shape) == 4
            && let Some(object) = self.try_new_object_with(made_rec.shape, 4, super::NO_MADE_FUNC)
            && let V::Object(obj_index) = object.unpack()
        {
            let start = self.objects.items[obj_index as usize].start as usize;
            self.slots.data[start..start + 4].copy_from_slice(&slots);
            return Ok(object);
        }
        let object = self.new_object(slots.len())?;
        if !self.fill(object, made, &slots)? {
            return Err(RunError::Fault(Fault::ObjectRange));
        }
        Ok(object)
    }

    /// `new RegExp(source, flags)` for strings, into the new object `this`. False, with
    /// nothing done, when the prelude has to tell.
    pub(super) fn construct_regexp(&mut self, pool: Pool<'_>, this: Val, args: &[Val]) -> Result<bool, RunError> {
        let text = |i: usize| match args.get(i).map(|value| value.unpack()) {
            None | Some(V::Undefined) => Some(Val::str(crate::value::EMPTY)),
            Some(V::Str(_)) => args.get(i).copied(),
            _ => None,
        };
        let made = self.intrinsics[super::PLAIN_REGEXP];
        let (Some(source), Some(flags)) = (text(0), text(1)) else {
            return Ok(false);
        };
        if !self.made_like(this, made) {
            return Ok(false);
        }
        if let V::Str(flags) = flags.unpack() {
            let flags = super::units(pool, self, flags).wide();
            // `v` depends on the Node version.
            let known = |(i, flag): (usize, &u16)| {
                b"dgimsuy".iter().any(|&one| u16::from(one) == *flag) && !flags[..i].contains(flag)
            };
            if !flags.iter().enumerate().all(known) {
                return Ok(false);
            }
        }
        match self.pattern(pool, source, flags)? {
            Ok(index) => self.fill(this, made, &[Val::num(0.0), Val::num(f64::from(index)), source, flags]),
            Err(_) => Ok(false),
        }
    }

    /// Whether `regexp` has just what `new RegExp` gives it, as `made` does, and
    /// `RegExp.prototype` is as the prelude left it (`guard`): matching runs no code of the
    /// program's.
    pub(crate) fn regexp_plain(&self, regexp: Val, guard: Val, made: Val) -> bool {
        let (V::Object(regexp), V::Object(made)) = (regexp.unpack(), made.unpack()) else {
            return false;
        };
        let (Some(regexp), Some(made)) = (self.objects.get(regexp), self.objects.get(made)) else {
            return false;
        };
        regexp.shape == made.shape && regexp.proxy == super::NO_PROXY && self.untouched(guard).is_some()
    }

    /// Takes `Heap::regexp_text`, with `subject` widened for the engine in it if it is a
    /// one-byte string: at most once per string. The caller puts it back.
    fn widened(&mut self, pool: Pool<'_>, subject: Val) -> (u64, Vec<u16>) {
        let mut cache = std::mem::take(&mut self.regexp_text);
        if let V::Str(s) = subject.unpack() {
            let text = super::units(pool, self, s);
            if !matches!(text, Units::Two(_)) && cache.0 != subject.raw_bits() {
                cache.0 = subject.raw_bits();
                cache.1.clear();
                text.append_to(&mut cache.1);
            }
        }
        cache
    }

    /// Passes `each` the matches in string `subject` at or after `from`, in order, until
    /// it returns false, spending `steps`. `widened` is from `Heap::widened`. Returns the text.
    fn regexp_each<'a>(
        &'a self,
        pool: Pool<'a>,
        pattern: Val,
        subject: Val,
        from: usize,
        widened: &'a [u16],
        steps: &mut u64,
        mut each: impl FnMut(&[u16], Found) -> bool,
    ) -> Result<&'a [u16], RunError> {
        let index = pattern.as_num().filter(|&index| index >= 0.0);
        let Some(pattern) = index.and_then(|index| self.regexps.items.get(index as usize)) else {
            return Err(RunError::Fault(Fault::RegExpPattern));
        };
        let V::Str(s) = subject.unpack() else {
            return Err(RunError::Fault(Fault::RegExpPattern));
        };
        let text = match super::units(pool, self, s) {
            Units::Two(units) => units,
            Units::One(_) | Units::Short(_) => widened,
        };
        if from > text.len() {
            return Ok(text);
        }
        let (most, steps_now) = (self.buffers.most, *steps);
        // What the search left of the steps, or how it ran out.
        let mut spent = |left: u64, full: bool| {
            *steps = left;
            match left {
                0 if full => Err(RunError::HeapLimit),
                0 => Err(RunError::StepLimit),
                _ => Ok(()),
            }
        };
        if let Some(starts) = &pattern.starts {
            let mut left = steps_now;
            let mut from = from;
            while let Some(at) = starts.find(text, from) {
                let found = match starts.whole {
                    true => Found { range: at..at + 1, groups: None, own: Box::default() },
                    false => {
                        let mut search = pattern.regex.find_from_ucs2(text, at).limited(left, most);
                        let found = search.next();
                        left = search.steps_left();
                        spent(left, search.out_of_room())?;
                        match found {
                            Some(found) => found.into(),
                            None => break,
                        }
                    }
                };
                // Past it: a match is never empty, having one of `starts`.
                from = found.range.end;
                if !each(text, found) {
                    break;
                }
            }
        } else if pattern.unicode {
            let mut search = pattern.regex.find_from_utf16(text, from).limited(steps_now, most);
            search.all(|found| each(text, found.into()));
            spent(search.steps_left(), search.out_of_room())?;
        } else {
            let mut search = pattern.regex.find_from_ucs2(text, from).limited(steps_now, most);
            search.all(|found| each(text, found.into()));
            spent(search.steps_left(), search.out_of_room())?;
        }
        Ok(text)
    }

    /// What `subject.replace(pattern, ...)` replaces, or with `every` `replaceAll`: writes
    /// each match flat into `out` as `[start, end, cap0_start, cap0_end, ...]` (`usize::MAX`
    /// for a missing capture) and returns the capture count per match. `None`, with nothing
    /// done, when only the prelude can tell; so too for a pattern with named groups, unless
    /// `named`. For a pattern with `g`, `lastIndex` is 0 after it.
    pub(crate) fn replaced(
        &mut self,
        pool: Pool<'_>,
        subject: Val,
        pattern: Val,
        every: bool,
        named: bool,
        out: &mut Vec<usize>,
    ) -> Result<Option<usize>, RunError> {
        out.clear();
        let V::Str(text) = subject.unpack() else {
            return Ok(None);
        };
        if let V::Str(part) = pattern.unpack() {
            let (text, part) = (super::units(pool, self, text), super::units(pool, self, part));
            let mut from = 0;
            while from + part.len() <= text.len()
                && let Some(at) = text.find(part, from)
            {
                out.push(at);
                out.push(at + part.len());
                from = at + part.len().max(1);
                if !every {
                    break;
                }
            }
            return Ok(Some(0));
        }
        let Some(matcher) = self.matcher(pattern).filter(|matcher| matcher.global || !every) else {
            return Ok(None);
        };
        if matcher.has_named && self.names_of(matcher.pattern).is_none_or(|names| !named && !names.is_empty()) {
            return Ok(None);
        }
        let mut captures = 0usize;
        let mut last: Option<Found> = None;
        self.regexp_search(pool, matcher.pattern, subject, 0, |found| {
            if last.is_none() {
                captures = found.captures().len();
            }
            out.push(found.range.start);
            out.push(found.range.end);
            for group in found.captures() {
                match group {
                    Some(range) => {
                        out.push(range.start);
                        out.push(range.end);
                    }
                    None => {
                        out.push(usize::MAX);
                        out.push(usize::MAX);
                    }
                }
            }
            last = Some(found);
            matcher.global
        })?;
        if matcher.global {
            self.slots.data[matcher.start] = Val::num(0.0);
        }
        if let Some(found) = &last {
            self.remember_legacy(subject, found);
        }
        Ok(Some(captures))
    }

    /// Records `found`'s subject and group ranges for legacy `RegExp` static properties.
    fn remember_legacy(&mut self, subject: Val, found: &Found) {
        let mut captures = [NO_RANGE; 9];
        let mut last_paren = NO_RANGE;
        for (i, capture) in found.captures().iter().enumerate() {
            let range = match capture {
                Some(r) => (r.start as u32, r.end as u32),
                None => NO_RANGE,
            };
            if i < 9 {
                captures[i] = range;
            }
            last_paren = range;
        }
        self.regexp_legacy = RegExpLegacy {
            subject,
            input: subject,
            start: found.range.start as u32,
            end: found.range.end as u32,
            captures,
            last_paren,
        };
    }

    /// Reads a legacy `RegExp` static property, or sets `input` when `kind` is `-1`.
    /// `0`: input/`$_`, `1..=9`: `$1`..`$9`, `10`: lastMatch/`$&`, `11`: lastParen/`$+`,
    /// `12`: leftContext/`$``, `13`: rightContext/`$'`.
    pub(crate) fn regexp_legacy(&mut self, pool: Pool<'_>, kind: Val, input: Val) -> Result<Val, RunError> {
        let kind = kind.as_num().unwrap_or(0.0) as i32;
        if kind == -1 {
            if matches!(input.unpack(), V::Str(_)) {
                self.regexp_legacy.input = input;
            }
            return Ok(Val::UNDEFINED);
        }
        if kind == 0 {
            return Ok(self.regexp_legacy.input);
        }
        let V::Str(text) = self.regexp_legacy.subject.unpack() else {
            return Ok(Val::str(crate::value::EMPTY));
        };
        let (start, end) = match kind {
            1..=9 => self.regexp_legacy.captures[(kind - 1) as usize],
            10 => (self.regexp_legacy.start, self.regexp_legacy.end),
            11 => self.regexp_legacy.last_paren,
            12 => (0, self.regexp_legacy.start),
            13 => (self.regexp_legacy.end, super::units(pool, self, text).len() as u32),
            _ => NO_RANGE,
        };
        if start == u32::MAX {
            return Ok(Val::str(crate::value::EMPTY));
        }
        self.substring(pool, text, start as usize, end as usize)
    }

    /// Records legacy `RegExp` state from `regexpExec`'s `found` array and `subject` string.
    pub(crate) fn regexp_legacy_set(&mut self, subject: Val, found: Val) {
        if !matches!(subject.unpack(), V::Str(_)) {
            return;
        }
        let V::Array(index) = found.unpack() else {
            return;
        };
        let elems = self.elements(index);
        let Some(count) = elems.first().and_then(|v| v.as_num()).map(|n| n as usize) else {
            return;
        };
        if count == 0 || elems.len() < 1 + 2 * count {
            return;
        }
        let (Some(start), Some(end)) = (
            elems[1].as_num().map(|n| n as u32),
            elems[2].as_num().map(|n| n as u32),
        ) else {
            return;
        };
        let mut captures = [NO_RANGE; 9];
        let mut last_paren = NO_RANGE;
        for i in 1..count {
            let range = match (elems[1 + 2 * i].as_num(), elems[2 + 2 * i].as_num()) {
                (Some(s), Some(e)) => (s as u32, e as u32),
                _ => NO_RANGE,
            };
            if i <= 9 {
                captures[i - 1] = range;
            }
            last_paren = range;
        }
        self.regexp_legacy = RegExpLegacy {
            subject,
            input: subject,
            start,
            end,
            captures,
            last_paren,
        };
    }

    /// Passes `each` the matches in string `subject` at or after `from` until it returns false.
    fn regexp_search(&mut self, pool: Pool<'_>, pattern: Val, subject: Val, from: usize, mut each: impl FnMut(Found) -> bool) -> Result<(), RunError> {
        if let (V::Str(s), Some(index)) = (subject.unpack(), pattern.as_num().filter(|&index| index >= 0.0))
            && let Some(pattern) = self.regexps.items.get(index as usize)
            && let Some(sequence) = &pattern.sequence
        {
            let mut steps = self.steps;
            match super::units(pool, self, s).view() {
                View::One(text) => pattern.each(sequence, text, from, &mut steps, each),
                View::Two(text) => pattern.each(sequence, text, from, &mut steps, each),
            }
            self.steps = steps;
            return if steps == 0 { Err(RunError::StepLimit) } else { Ok(()) };
        }
        let cache = self.widened(pool, subject);
        let mut steps = self.steps;
        let searched = self.regexp_each(pool, pattern, subject, from, &cache.1, &mut steps, |_, found| each(found)).map(|_| ());
        self.steps = steps;
        self.regexp_text = cache;
        searched
    }

    /// The first match in string `subject` at or after `from`.
    fn regexp_first(&mut self, pool: Pool<'_>, pattern: Val, subject: Val, from: usize) -> Result<Option<Found>, RunError> {
        let mut first = None;
        self.regexp_search(pool, pattern, subject, from, |found| {
            first = Some(found);
            false
        })?;
        Ok(first)
    }

    /// The named groups of compiled `pattern`; `None` when only the engine can tell.
    fn names_of(&self, pattern: Val) -> Option<&[(Box<[u16]>, usize)]> {
        self.regexps.items.get(pattern.as_num()? as usize)?.names.as_deref()
    }

    /// How to match with `regexp`, if it is as `regexp_plain` tells and has no `y` or `d`.
    fn matcher(&self, regexp: Val) -> Option<Matcher> {
        // Its structure is that of a `RegExp` just made, so it is not frozen either.
        if !self.regexp_plain(regexp, self.intrinsics[super::REGEXP_GUARD], self.intrinsics[super::PLAIN_REGEXP]) {
            return None;
        }
        let V::Object(index) = regexp.unpack() else {
            return None;
        };
        let start = self.objects.get(index)?.start as usize;
        let [last, pattern, _, _] = self.slots.data[start..start + 4] else {
            return None;
        };
        let last = last.as_num()?;
        let compiled = self.regexps.items.get(pattern.as_num().filter(|&n| n >= 0.0)? as usize)?;
        (!compiled.sticky_or_indices).then(|| Matcher {
            start,
            last,
            pattern,
            global: compiled.global,
            has_named: compiled.has_named,
        })
    }

    /// `Heap::direct_call` for `replace` and `replaceAll` with a text.
    pub(super) fn replace_call(&mut self, pool: Pool<'_>, subject: Val, args: &[Val], every: bool) -> Result<Option<Val>, RunError> {
        let &[pattern, with, ..] = args else {
            return Ok(None);
        };
        let (V::Str(text), V::Str(with)) = (subject.unpack(), with.unpack()) else {
            return Ok(None);
        };
        let mut all = std::mem::take(&mut self.replace_matches);
        let captures = match self.replaced(pool, subject, pattern, every, true, &mut all) {
            Ok(Some(c)) => c,
            Ok(None) => {
                self.put_replace_matches(all);
                return Ok(None);
            }
            Err(error) => {
                self.put_replace_matches(all);
                return Err(error);
            }
        };
        if all.is_empty() {
            self.put_replace_matches(all);
            return Ok(Some(subject));
        }
        let stride = (captures + 1) * 2;
        let count = all.len() / stride;
        let (text_len, with_len, has_dollar) = {
            let (t, w) = (super::units(pool, self, text), super::units(pool, self, with));
            (t.len(), w.len(), w.find(Units::One(b"$"), 0).is_some())
        };
        let mut out = self.take_text_buf(text_len + count.saturating_mul(with_len));
        {
            let (t, w) = (super::units(pool, self, text), super::units(pool, self, with));
            // Widened once, only for `$` patterns.
            let patterns = has_dollar.then(|| w.wide());
            let names = if has_dollar { self.matcher(pattern).and_then(|matcher| self.names_of(matcher.pattern)).unwrap_or_default() } else { &[] };
            let mut next = 0;
            for entry in all.chunks_exact(stride) {
                out.push_part(t, next..entry[0]);
                match &patterns {
                    Some(patterns) => substitute(patterns, t, entry, names, &mut out),
                    None => out.push_str(w),
                }
                next = entry[1];
            }
            out.push_part(t, next..t.len());
        }
        self.put_replace_matches(all);
        out.finish(self).map(Some)
    }

    /// `Heap::direct_call` for `String.prototype.split` with a plain `RegExp` separator.
    pub(super) fn split_regexp(&mut self, pool: Pool<'_>, subject: Val, sep: Val, limit: u32) -> Result<Option<Val>, RunError> {
        let V::Str(text) = subject.unpack() else {
            return Ok(None);
        };
        let Some(Matcher { pattern, .. }) = self.matcher(sep) else {
            return Ok(None);
        };
        if !self.plain_species(
            sep,
            self.intrinsics[super::REGEXP_CLASS],
            self.intrinsics[super::REGEXP_SPECIES_GETTER],
        ) {
            return Ok(None);
        }
        if limit == 0 {
            return self.new_array(std::iter::empty()).map(Some);
        }
        let size = super::units(pool, self, text).len();
        if size == 0 {
            if let Some(found) = self.regexp_first(pool, pattern, subject, 0)? {
                self.remember_legacy(subject, &found);
                return self.new_array(std::iter::empty()).map(Some);
            }
            return self.new_array(std::iter::once(subject)).map(Some);
        }
        let limit = limit as usize;
        // Reuse `replace_matches` as flat `[start, end, ...]` pairs (`usize::MAX` for missing capture).
        let mut ranges = std::mem::take(&mut self.replace_matches);
        ranges.clear();
        let mut last_found: Option<Found> = None;
        let mut p = 0usize;
        let mut stopped = false;
        let searched = self.regexp_search(pool, pattern, subject, 0, |found| {
            let q = found.range.start;
            if q >= size {
                return false;
            }
            let e = found.range.end.min(size);
            if e == p {
                last_found = Some(found);
                return true;
            }
            ranges.push(p);
            ranges.push(q);
            if ranges.len() / 2 == limit {
                last_found = Some(found);
                stopped = true;
                return false;
            }
            p = e;
            let mut hit_limit = false;
            for group in found.captures() {
                match group {
                    Some(range) => {
                        ranges.push(range.start);
                        ranges.push(range.end);
                    }
                    None => {
                        ranges.push(usize::MAX);
                        ranges.push(usize::MAX);
                    }
                }
                if ranges.len() / 2 == limit {
                    hit_limit = true;
                    break;
                }
            }
            last_found = Some(found);
            if hit_limit {
                stopped = true;
                return false;
            }
            true
        });
        if let Err(error) = searched {
            self.put_replace_matches(ranges);
            return Err(error);
        }
        if let Some(found) = &last_found {
            self.remember_legacy(subject, found);
        }
        if !stopped {
            ranges.push(p);
            ranges.push(size);
        }
        let count = ranges.len() / 2;
        let out = self.new_array_reserving(std::iter::empty(), count);
        let out = match out {
            Ok(out) => out,
            Err(error) => {
                self.put_replace_matches(ranges);
                return Err(error);
            }
        };
        for pair in ranges.chunks_exact(2) {
            let item = if pair[0] == usize::MAX {
                Val::UNDEFINED
            } else {
                match self.substring(pool, text, pair[0], pair[1]) {
                    Ok(item) => item,
                    Err(error) => {
                        self.put_replace_matches(ranges);
                        return Err(error);
                    }
                }
            };
            if let Err(error) = self.push_item(out, item) {
                self.put_replace_matches(ranges);
                return Err(error);
            }
        }
        self.put_replace_matches(ranges);
        Ok(Some(out))
    }

    /// `Heap::direct_call` for `String.prototype.search` with a plain `RegExp`.
    pub(super) fn search_regexp(&mut self, pool: Pool<'_>, subject: Val, regexp: Val) -> Result<Option<Val>, RunError> {
        if !matches!(subject.unpack(), V::Str(_)) {
            return Ok(None);
        }
        let Some(Matcher { pattern, .. }) = self.matcher(regexp) else {
            return Ok(None);
        };
        let Some(found) = self.regexp_first(pool, pattern, subject, 0)? else {
            return Ok(Some(Val::num(-1.0)));
        };
        self.remember_legacy(subject, &found);
        Ok(Some(Val::num(found.range.start as f64)))
    }

    /// `Heap::direct_call` for `exec`, `test` and `match`.
    pub(super) fn regexp_call(&mut self, pool: Pool<'_>, direct: Direct, target: Val, args: &[Val]) -> Result<Option<Val>, RunError> {
        let first = args.first().copied().unwrap_or(Val::UNDEFINED);
        let test = direct == Direct::RegExpTest;
        let (regexp, subject) = if direct == Direct::StringMatch { (first, target) } else { (target, first) };
        let V::Str(text) = subject.unpack() else {
            return Ok(None);
        };
        let Some(Matcher { start, last, pattern, global, .. }) = self.matcher(regexp) else {
            return Ok(None);
        };
        if global && direct == Direct::StringMatch {
            let mut all = Vec::new();
            let mut last_found = None;
            self.regexp_search(pool, pattern, subject, 0, |found| {
                all.push(found.range.clone());
                last_found = Some(found);
                true
            })?;
            self.slots.data[start] = Val::num(0.0);
            if all.is_empty() {
                return Ok(Some(Val::NULL));
            }
            if let Some(found) = &last_found {
                self.remember_legacy(subject, found);
            }
            let mut items = Vec::with_capacity(all.len());
            for range in all {
                items.push(self.substring(pool, text, range.start, range.end)?);
            }
            return self.new_array(items.into_iter()).map(Some);
        }
        // ToLength, as far as it matters: a place past the end is past it however far.
        let from = if global { last as usize } else { 0 };
        let found = if from > super::units(pool, self, text).len() {
            None
        } else {
            self.regexp_first(pool, pattern, subject, from)?
        };
        let Some(found) = found else {
            if global {
                self.slots.data[start] = Val::num(0.0);
            }
            return Ok(Some(if test { Val::bool(false) } else { Val::NULL }));
        };
        self.remember_legacy(subject, &found);
        let matched = if test { Val::bool(true) } else { self.regexp_match(pool, pattern, subject, text, &found)? };
        if global {
            self.slots.data[start] = Val::num(found.range.end as f64);
        }
        Ok(Some(matched))
    }

    /// `matchAll` of string `subject` with a plain, global `regexp`: the iterator, which has a
    /// `RegExp` of its own.
    pub(super) fn match_all(&mut self, pool: Pool<'_>, subject: Val, regexp: Val) -> Result<Option<Val>, RunError> {
        let Some(Matcher { start, last, global: true, .. }) = self.matcher(regexp) else {
            return Ok(None);
        };
        if !matches!(subject.unpack(), V::Str(_))
            || !self.plain_species(regexp, self.intrinsics[super::REGEXP_CLASS], self.intrinsics[super::REGEXP_SPECIES_GETTER])
        {
            return Ok(None);
        }
        let mut slots = [Val::UNDEFINED; 4];
        slots.copy_from_slice(&self.slots.data[start..start + 4]);
        // ToLength.
        slots[0] = Val::num(if last >= 1.0 { last.trunc().min(9_007_199_254_740_991.0) } else { 0.0 });
        let V::Str(flags) = slots[3].unpack() else {
            return Ok(None);
        };
        let unicode = super::units(pool, self, flags).wide().iter().any(|&flag| flag == u16::from(b'u') || flag == u16::from(b'v'));
        let own = self.new_object(slots.len())?;
        let out = self.new_object(3)?;
        let state = Val::num(if unicode { 3.0 } else { 2.0 });
        if !self.fill(own, self.intrinsics[super::PLAIN_REGEXP], &slots)?
            || !self.fill(out, self.intrinsics[super::PLAIN_MATCH_ITERATOR], &[own, subject, state])?
        {
            return Ok(None);
        }
        Ok(Some(out))
    }

    /// `next` of a `matchAll` iterator whose `RegExp` is still plain. Its slots are those of
    /// the prelude's `RegExpStringIterator`.
    pub(super) fn match_iterator_next(&mut self, pool: Pool<'_>, target: Val) -> Result<Option<Val>, RunError> {
        let (V::Object(index), V::Object(made)) = (target.unpack(), self.intrinsics[super::PLAIN_MATCH_ITERATOR].unpack()) else {
            return Ok(None);
        };
        let (rec, shape) = (self.object(index)?, self.object(made)?.shape);
        if rec.shape != shape || rec.proxy != super::NO_PROXY {
            return Ok(None);
        }
        let start = rec.start as usize;
        let [regexp, subject, state] = self.slots.data[start..start + 3] else {
            return Ok(None);
        };
        let state = state.as_num().unwrap_or(0.0);
        if state == 0.0 {
            return self.new_iterator_result(pool, Val::UNDEFINED, true).map(Some);
        }
        let Some(matched) = self.regexp_call(pool, Direct::RegExpExec, regexp, &[subject])? else {
            return Ok(None);
        };
        let done = matched == Val::NULL;
        if done || state == 1.0 {
            self.slots.data[start + 2] = Val::num(0.0);
        } else if let (V::Array(items), V::Str(text), V::Object(regexp)) = (matched.unpack(), subject.unpack(), regexp.unpack())
            && let Some(V::Str(whole)) = self.elements(items).first().map(|item| item.unpack())
            && super::units(pool, self, whole).len() == 0
        {
            // AdvanceStringIndex, past an empty match.
            let last = self.object(regexp)?.start as usize;
            let at = self.slots.data[last].as_num().unwrap_or(0.0);
            let text = super::units(pool, self, text);
            let unit = |i: usize| text.get(i).unwrap_or(0);
            let pair = state == 3.0 && (0xD800..0xDC00).contains(&unit(at as usize)) && (0xDC00..0xE000).contains(&unit(at as usize + 1));
            self.slots.data[last] = Val::num(at + if pair { 2.0 } else { 1.0 });
        }
        self.new_iterator_result(pool, if done { Val::UNDEFINED } else { matched }, done).map(Some)
    }

    /// The `groups` of `found`, a match of compiled `pattern`: `undefined` without a named one.
    fn named_captures(&mut self, pool: Pool<'_>, pattern: Val, text: S, found: &Found) -> Result<Val, RunError> {
        let place = pattern.as_num().unwrap_or(0.0) as usize;
        let Some((shape, count)) = self.regexps.items.get(place).map(|known| (known.groups_shape, known.names.as_ref().map(|names| names.len()))) else {
            return Err(RunError::Fault(Fault::RegExpPattern));
        };
        if count == Some(0) {
            return Ok(Val::UNDEFINED);
        }
        if shape != super::NO_SHAPE
            && let Some(count) = count
            && let Some(made) = self.try_new_object_with(shape, count as u32, super::NO_MADE_FUNC)
            && let V::Object(index) = made.unpack()
        {
            let start = self.object(index)?.start as usize;
            for i in 0..count {
                let group = self.regexps.items[place].names.as_ref().and_then(|names| found.captures().get(names[i].1)?.clone());
                self.slots.data[start + i] = match group {
                    Some(range) => self.substring(pool, text, range.start, range.end)?,
                    None => Val::UNDEFINED,
                };
            }
            return Ok(made);
        }
        let mut groups = Val::UNDEFINED;
        for (name, range) in found.named_groups() {
            if groups == Val::UNDEFINED {
                groups = self.new_object_proto(Val::NULL)?;
            }
            let units: Vec<u16> = name.encode_utf16().collect();
            let atom = self.atom(pool, &units);
            let value = match range {
                Some(range) => self.substring(pool, text, range.start, range.end)?,
                None => Val::UNDEFINED,
            };
            self.define(pool, groups, atom, value, crate::shape::DATA)?;
        }
        if let V::Object(index) = groups.unpack() {
            let shape = self.object(index)?.shape;
            if Some(self.shapes.len(shape) as usize) == count {
                self.regexps.items[place].groups_shape = shape;
            }
        }
        Ok(groups)
    }

    /// What `exec` returns for `found`: the match and its groups, with `index`, `input` and
    /// `groups`.
    fn regexp_match(&mut self, pool: Pool<'_>, pattern: Val, subject: Val, text: S, found: &Found) -> Result<Val, RunError> {
        let V::Array(made) = self.intrinsics[super::PLAIN_MATCH].unpack() else {
            return Err(RunError::Fault(Fault::ArrayRange));
        };
        let shape = self.object(self.array(made)?.props)?.shape;
        let named = [Val::num(found.range.start as f64), subject, self.named_captures(pool, pattern, text, found)?];
        if self.shapes.len(shape) as usize != named.len() {
            return Err(RunError::Fault(Fault::ObjectRange));
        }
        let mut items = Vec::with_capacity(found.captures().len() + 1);
        items.push(self.substring(pool, text, found.range.start, found.range.end)?);
        for group in found.captures() {
            items.push(match group {
                Some(range) => self.substring(pool, text, range.start, range.end)?,
                None => Val::UNDEFINED,
            });
        }
        let matched = self.new_array(items.into_iter())?;
        let props = self.new_object(named.len())?;
        if let (V::Array(matched), V::Object(props)) = (matched.unpack(), props.unpack()) {
            let rec = &mut self.objects.items[props as usize];
            rec.shape = shape;
            let start = rec.start as usize;
            self.slots.data[start..start + named.len()].copy_from_slice(&named);
            self.arrays.items[matched as usize].props = props;
        }
        Ok(matched)
    }

    /// `regexpExec(pattern, string, from)`: the first match at or after `from`, or
    /// `null`: `[count, start0, end0, ..., name, start, end, ...]`, the `count` groups'
    /// ranges (`undefined` for one that did not take part), then each named group's.
    pub(crate) fn regexp_exec(
        &mut self,
        pool: Pool<'_>,
        pattern: Val,
        subject: Val,
        from: Val,
    ) -> Result<Val, RunError> {
        let from = from.as_num().unwrap_or(0.0).max(0.0) as usize;
        let Some(found) = self.regexp_first(pool, pattern, subject, from)? else {
            return Ok(Val::NULL);
        };
        let count = found.captures().len() + 1;
        let mut out = vec![Val::num(count as f64)];
        out.extend(span(Some(found.range.clone())));
        for capture in found.captures() {
            out.extend(span(capture.clone()));
        }
        let named: Vec<(String, Option<std::ops::Range<usize>>)> = found
            .named_groups()
            .map(|(name, range)| (name.to_string(), range))
            .collect();
        for (name, group) in named {
            let units: Vec<u16> = name.encode_utf16().collect();
            out.push(self.alloc_str(&units)?);
            out.extend(span(group));
        }
        self.new_array(out.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The units `Starts` finds for `source`, without the padding, and `whole`.
    fn starts(source: &str, flags: &str) -> Option<(String, bool)> {
        let units: Vec<u16> = source.encode_utf16().collect();
        let found = Starts::of(&units, flags)?;
        let used = found.units.iter().skip(1).take_while(|&&unit| unit != found.units[0]).count() + 1;
        Some((String::from_utf16_lossy(&found.units[..used]), found.whole))
    }

    #[test]
    fn what_a_match_starts_with() {
        let some = |units: &str, whole| Some((units.to_string(), whole));
        assert_eq!(starts(r"[&><\u2028\u2029]", "g"), some("&><\u{2028}\u{2029}", true));
        assert_eq!(starts(r"<|css-([a-z]+)", "gm"), some("<c", false));
        assert_eq!(starts(r"\/+", ""), some("/", false));
        assert_eq!(starts("a", ""), some("a", true));
        assert_eq!(starts(r"[a-c\]-]x|y(z|[|)])|w", ""), some("abc]-yw", false));
        for none in ["", "(?:)", "a*", "a?b", "a{0}b", "^", "^a|b", "^a*", "[^a]", r"\d", r"[\d]", "[]", ".", "a|", "a|b*", "[a-z]", "(a)", r"\b", "a|(?=b)"] {
            assert_eq!(starts(none, ""), None, "{none}");
        }
        let then = |source: &str| {
            let units: Vec<u16> = source.encode_utf16().collect();
            let found = Starts::of(&units, "").expect("starts are known");
            found.alternatives.iter().map(|one| String::from_utf16_lossy(&one.then)).collect::<Vec<_>>()
        };
        assert_eq!(then(r"<|css-([a-z]+)|ab+c|d+e|fgh?|[xy]z\.\w|k\n{2}"), ["", "ss-", "b", "", "g", "z.", ""]);
        assert_eq!(starts("^a", ""), some("a", true));
        assert_eq!(starts("^[ab]c", "g"), some("ab", false));
        assert_eq!(starts("^a", "m"), None);
        let text: Vec<u16> = "ba".encode_utf16().collect();
        let anchored = Starts::of(&text[1..], "").map(|starts| Starts { anchored: true, ..starts }).expect("starts are known");
        assert_eq!((anchored.find(&text, 0), anchored.find(&text, 1), anchored.find(&text[1..], 0)), (None, None, Some(0)));
        assert_eq!(starts("a", "i"), None);
        assert_eq!(starts("a", "u"), None);
        // A pair is found wherever it is, among many of each of its characters.
        let css: Vec<u16> = "css-([a-z]+)".encode_utf16().collect();
        let css = Starts::of(&css, "g").expect("starts are known");
        assert_eq!(css.pair, Some((u16::from(b'c'), u16::from(b'-'), 3)));
        for before in 0..100 {
            let text: Vec<u16> = "c--s".chars().cycle().take(before).chain("css-a css-".chars()).map(|c| c as u16).collect();
            assert_eq!((css.find(&text, 0), css.find(&text, before + 1)), (Some(before), Some(before + 6)));
            assert_eq!((css.find(&text, before + 7), css.find(&text[..before + 3], 0), css.find(&text, text.len())), (None, None, None));
        }
    }
}

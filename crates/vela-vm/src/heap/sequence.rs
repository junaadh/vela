//! Patterns that are no more than characters in a row, in groups with or without names, such as `/\/+$/`, `/^\/*/` and
//! `/\/:(\w+)/g`: no choice, no lookaround, nothing repeated but single characters. Matching
//! one takes no memory, reads a string of one-byte units as it is, and gives what the
//! engine would.

use crate::value::is_whitespace;
use std::ops::Range;

/// The most characters, repeated or not, of a pattern.
const MOST: usize = 24;

/// The units one place of a pattern matches.
#[derive(Clone, Copy)]
struct Set {
    ascii: u128,
    others: Others,
}

/// Which of the units from 128 on match.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Others {
    No,
    All,
    /// `.`: not the line ends.
    NotLines,
    /// `\s` and `\S`.
    Space,
    NotSpace,
}

impl Others {
    /// Those in either, in a class: `.` is not one.
    fn or(self, other: Others) -> Others {
        match (self, other) {
            (a, b) if a == b => a,
            (Others::No, b) => b,
            (a, Others::No) => a,
            _ => Others::All,
        }
    }
}

impl Set {
    const EMPTY: Set = Set { ascii: 0, others: Others::No };

    #[inline(always)]
    fn has(&self, unit: u16) -> bool {
        match unit {
            0..128 => self.ascii >> unit & 1 != 0,
            _ => match self.others {
                Others::No => false,
                Others::All => true,
                Others::NotLines => unit != 0x2028 && unit != 0x2029,
                Others::Space => is_whitespace(unit),
                Others::NotSpace => !is_whitespace(unit),
            },
        }
    }

    fn add(&mut self, low: u8, high: u8) {
        for unit in low..=high {
            self.ascii |= 1 << unit;
        }
    }

    /// With the other case of every letter in it.
    fn any_case(mut self) -> Set {
        for (upper, lower) in (b'A'..=b'Z').zip(b'a'..=b'z') {
            let both = 1 << upper | 1 << lower;
            if self.ascii & both != 0 {
                self.ascii |= both;
            }
        }
        self
    }

    fn negated(self) -> Set {
        let others = match self.others {
            Others::No => Others::All,
            Others::All | Others::NotLines => Others::No,
            Others::Space => Others::NotSpace,
            Others::NotSpace => Others::Space,
        };
        Set { ascii: !self.ascii, others }
    }

    /// `\d`, `\w`, `\s` and their opposites.
    fn class(name: u8) -> Option<Set> {
        let mut set = Set::EMPTY;
        match name {
            b'd' | b'D' => set.add(b'0', b'9'),
            b'w' | b'W' => {
                set.add(b'0', b'9');
                set.add(b'A', b'Z');
                set.add(b'a', b'z');
                set.add(b'_', b'_');
            }
            b's' | b'S' => {
                set.add(b'\t', b'\r');
                set.add(b' ', b' ');
                set.others = Others::Space;
            }
            _ => return None,
        }
        Some(if name.is_ascii_uppercase() { set.negated() } else { set })
    }
}

#[derive(Clone, Copy)]
struct Place {
    set: Set,
    /// Whether it may match nothing (`*`, `?`).
    absent: bool,
    /// Whether it may match more than once (`*`, `+`).
    many: bool,
}

pub(super) struct Sequence {
    places: Vec<Place>,
    /// Each group: the places from its first to before its second.
    groups: Vec<(usize, usize)>,
    /// `^` and `$`.
    from_start: bool,
    to_end: bool,
}

/// Where each place of a match starts, and where the last ends.
pub(super) type Ends = [usize; MOST + 1];
pub(super) const NO_ENDS: Ends = [0; MOST + 1];

impl Sequence {
    /// Pattern `source`, if it is one.
    pub(super) fn of(source: &[u16], flags: &str) -> Option<Sequence> {
        if flags.contains(['u', 'v', 'm']) {
            return None;
        }
        let source: Vec<u8> = source.iter().map(|&unit| u8::try_from(unit).ok().filter(u8::is_ascii)).collect::<Option<_>>()?;
        let (any_case, all) = (flags.contains('i'), flags.contains('s'));
        let mut out = Sequence { places: Vec::new(), groups: Vec::new(), from_start: false, to_end: false };
        let mut open = Vec::new();
        let mut at = 0;
        if source.first() == Some(&b'^') {
            out.from_start = true;
            at = 1;
        }
        if at == source.len() {
            return None;
        }
        while let Some(&byte) = source.get(at) {
            at += 1;
            let mut set = match byte {
                b'(' => {
                    // `(?<name>` is a group as any other: its name is the pattern's.
                    if source.get(at) == Some(&b'?') {
                        if source.get(at + 1) != Some(&b'<') || matches!(source.get(at + 2), Some(b'=' | b'!')) {
                            return None;
                        }
                        let name = source[at + 2..].iter().position(|&byte| byte == b'>' || byte == b'\\')?;
                        if source[at + 2 + name] != b'>' {
                            return None;
                        }
                        at += name + 3;
                    }
                    open.push(out.groups.len());
                    out.groups.push((out.places.len(), 0));
                    continue;
                }
                b')' => {
                    out.groups[open.pop()?].1 = out.places.len();
                    // A repeated group is the engine's.
                    if source.get(at).is_some_and(|next| b"*+?{".contains(next)) {
                        return None;
                    }
                    continue;
                }
                b'$' if at == source.len() => {
                    out.to_end = true;
                    break;
                }
                b'.' if all => Set::EMPTY.negated(),
                b'.' => {
                    let mut ends = Set::EMPTY;
                    ends.add(b'\n', b'\n');
                    ends.add(b'\r', b'\r');
                    Set { others: Others::NotLines, ..ends.negated() }
                }
                b'[' => class(&source, &mut at, any_case)?,
                b'\\' => escape(&source, &mut at)?,
                b'^' | b'$' | b'|' | b'*' | b'+' | b'?' | b'{' | b'}' | b']' => return None,
                _ => one(byte),
            };
            if any_case && byte != b'[' {
                set = set.any_case();
            }
            let (absent, many) = match source.get(at) {
                Some(b'*') => (true, true),
                Some(b'+') => (false, true),
                Some(b'?') => (true, false),
                _ => (false, false),
            };
            if absent || many {
                at += 1;
            }
            // `{2}`, and `*?`, which takes as little as it can.
            if source.get(at).is_some_and(|next| b"*+?{".contains(next)) || out.places.len() == MOST {
                return None;
            }
            out.places.push(Place { set, absent, many });
        }
        open.is_empty().then_some(out)
    }

    /// Where the first match at or after `from` is. `ends` is for `captures`. Spends `steps`,
    /// and finds nothing once none is left.
    pub(super) fn find<T: Copy + Into<u16>>(&self, text: &[T], from: usize, ends: &mut Ends, steps: &mut u64) -> Option<Range<usize>> {
        if self.from_start {
            return if from == 0 { self.match_at(text, 0, ends, steps).ok() } else { None };
        }
        let first = self.places.first().filter(|place| !place.absent);
        let mut start = from;
        while start <= text.len() {
            if let Some(place) = first {
                start += text[start..].iter().position(|&unit| place.set.has(unit.into()))?;
            }
            match self.match_at(text, start, ends, steps) {
                Ok(found) => return Some(found),
                Err(_) if *steps == 0 => return None,
                Err(next) => start = next,
            }
        }
        None
    }

    /// The match that starts at `from` and no later, with its groups: what `y` asks for.
    pub(super) fn at<T: Copy + Into<u16>>(&self, text: &[T], from: usize, steps: &mut u64) -> Option<(Range<usize>, Box<[Option<Range<usize>>]>)> {
        if from > text.len() || (self.from_start && from != 0) {
            return None;
        }
        let mut ends = NO_ENDS;
        let range = self.match_at(text, from, &mut ends, steps).ok()?;
        Some((range, self.captures(&ends)))
    }

    /// The match that starts at `start`, if one does: each place takes as much as it can,
    /// and gives back one at a time when what follows does not match. Else the next start
    /// worth trying: where a first place that repeats (`a*b`) ran over several units, one
    /// inside the run can only end where this one could, and what follows failed there.
    #[inline]
    pub(super) fn match_at<T: Copy + Into<u16>>(&self, text: &[T], start: usize, ends: &mut Ends, steps: &mut u64) -> Result<Range<usize>, usize> {
        ends[0] = start;
        let mut at = 0;
        let mut next = start + 1;
        loop {
            if *steps == 0 {
                return Err(next);
            }
            let mut fits = true;
            while let Some(place) = self.places.get(at) {
                let from = ends[at];
                let room = if place.many { text.len() } else { text.len().min(from + 1) };
                let taken = text[from..room].iter().take_while(|&&unit| place.set.has(unit.into())).count();
                *steps = steps.saturating_sub(taken as u64 + 1);
                if taken == 0 && !place.absent {
                    fits = false;
                    break;
                }
                // The first place is matched once: what is given back comes after it.
                if at == 0 && place.many {
                    next = next.max(from + taken + 1);
                }
                at += 1;
                ends[at] = from + taken;
            }
            if fits && (!self.to_end || ends[at] == text.len()) {
                return Ok(start..ends[at]);
            }
            loop {
                let Some(before) = at.checked_sub(1) else {
                    return Err(next);
                };
                let least = ends[before] + usize::from(!self.places[before].absent);
                if ends[at] > least {
                    ends[at] -= 1;
                    break;
                }
                at = before;
            }
        }
    }

    /// The groups of the match `ends` is from.
    pub(super) fn captures(&self, ends: &Ends) -> Box<[Option<Range<usize>>]> {
        if self.groups.is_empty() {
            return Box::default();
        }
        self.groups.iter().map(|&(first, last)| Some(ends[first]..ends[last])).collect()
    }
}

fn one(byte: u8) -> Set {
    let mut set = Set::EMPTY;
    set.add(byte, byte);
    set
}

/// What the escape whose letter is at `at` matches: `at` is then after it.
fn escape(source: &[u8], at: &mut usize) -> Option<Set> {
    let byte = *source.get(*at)?;
    *at += 1;
    match byte {
        b'n' => Some(one(b'\n')),
        b'r' => Some(one(b'\r')),
        b't' => Some(one(b'\t')),
        _ if byte.is_ascii_punctuation() && byte != b'_' => Some(one(byte)),
        _ => Set::class(byte),
    }
}

/// The class whose `[` is before `at`: `at` is then after its `]`.
fn class(source: &[u8], at: &mut usize, any_case: bool) -> Option<Set> {
    let negated = source.get(*at) == Some(&b'^');
    *at += usize::from(negated);
    let mut set = Set::EMPTY;
    // What one character or escape matches, and that one if it is a single one.
    let next = |at: &mut usize| -> Option<(Set, Option<u8>)> {
        let byte = *source.get(*at)?;
        *at += 1;
        let found = if byte == b'\\' { escape(source, at)? } else { one(byte) };
        let single = (found.ascii.count_ones() == 1 && found.others == Others::No).then(|| found.ascii.trailing_zeros() as u8);
        Some((found, single))
    };
    while *source.get(*at)? != b']' {
        let (found, low) = next(at)?;
        if source.get(*at) == Some(&b'-') && source.get(*at + 1) != Some(&b']') {
            *at += 1;
            let (low, (_, high)) = (low?, next(at)?);
            let high = high.filter(|&high| high >= low)?;
            set.add(low, high);
            continue;
        }
        set.ascii |= found.ascii;
        set.others = set.others.or(found.others);
    }
    *at += 1;
    if any_case {
        set = set.any_case();
    }
    Some(if negated { set.negated() } else { set })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Matched = Option<(Range<usize>, Vec<Option<Range<usize>>>)>;

    /// The first match from each place on, with its groups.
    fn all<T: Copy + Into<u16>>(sequence: &Sequence, text: &[T]) -> Vec<Matched> {
        let mut ends = NO_ENDS;
        (0..=text.len()).map(|from| sequence.find(text, from, &mut ends, &mut u64::MAX).map(|range| (range, sequence.captures(&ends).into_vec()))).collect()
    }

    #[test]
    fn matches_what_the_engine_does() {
        let mut seed = 7u32;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % below
        };
        let sets = ["a", "b", "/", "K", "\\/", "\\w", "\\d", "\\W", "\\D", ".", "[ab]", "[^a/]", "[a-c1-]", "[\\w-]", "[^\\W1]", "\\*", "[\\]/]", "\\n", "[A-Z]", "[^k]", "\\s", "\\S", "[\\s\\S]", "[^\\s]", "[\\s\\d]", "[^\\S\\n]", " "];
        let units: Vec<u16> = "abBA/kK1*]-\n_ \t\u{a0}\u{feff}\u{3000}\u{85}\u{e9}\u{2028}\u{212a}\u{17f}s".encode_utf16().collect();
        let (mut taken, mut found) = (0, 0);
        for _ in 0..30_000 {
            let mut source = String::from(if next(4) == 0 { "^" } else { "" });
            let mut open = 0;
            for _ in 0..1 + next(5) {
                if next(5) == 0 {
                    // Named ones too, each name its own.
                    if next(3) == 0 {
                        source += &format!("(?<g{}>", source.len());
                    } else {
                        source.push('(');
                    }
                    open += 1;
                }
                source += sets[next(sets.len())];
                source += ["", "", "*", "+", "?"][next(5)];
                if open > 0 && next(2) == 0 {
                    source.push(')');
                    open -= 1;
                }
            }
            source += &")".repeat(open);
            source += if next(3) == 0 { "$" } else { "" };
            let flags = ["", "i", "g", "s"][next(4)];
            let wide: Vec<u16> = source.encode_utf16().collect();
            let Some(sequence) = Sequence::of(&wide, flags) else { continue };
            let engine = regress::v8::compile(&wide, flags).expect("a pattern this takes is one");
            let mut text: Vec<u16> = (0..next(9)).map(|_| units[next(units.len())]).collect();
            if flags == "i" {
                // The Kelvin sign and the long s are no `k` and `s` (Node's answer, as here: see
                // `replacing_and_equality.cjs`), but the engine takes them for those, and so
                // has `k` and `s` in `\W`.
                text.retain(|unit| !"kKsS\u{212a}\u{17f}".encode_utf16().any(|other| other == *unit));
            }
            let expected: Vec<Matched> =
                (0..=text.len()).map(|from| engine.find_from_ucs2(&text, from).next().map(|found| (found.range, found.captures))).collect();
            assert_eq!(all(&sequence, &text), expected, "/{source}/{flags} on {text:?}");
            if let Some(narrow) = text.iter().map(|&unit| u8::try_from(unit).ok()).collect::<Option<Vec<u8>>>() {
                assert_eq!(all(&sequence, &narrow), expected, "/{source}/{flags} on {narrow:?}");
            }
            taken += 1;
            found += usize::from(expected[0].is_some());
        }
        assert!(taken > 25_000 && found > 5_000, "{taken} {found}");
    }

    #[test]
    fn leaves_the_rest_to_the_engine() {
        for source in ["", "^", "a|b", "(?:a)", "(a)+", "a{2}", "a*?", "a+?", "(?=a)", "(?<=a)", "(?<!a)", "\\1", "\\b", "a^", "$a", "[b-a]", "[\\w-z]", "(a", "a)", "a**", "\\u{41}", "\\x41", "\\cA", "\\k", "{", "]", "\u{e9}", "[", "\\"] {
            let wide: Vec<u16> = source.encode_utf16().collect();
            assert!(Sequence::of(&wide, "").is_none(), "{source}");
        }
        let wide: Vec<u16> = "a+".encode_utf16().collect();
        for flags in ["u", "v", "m", "gm"] {
            assert!(Sequence::of(&wide, flags).is_none(), "{flags}");
        }
    }
}

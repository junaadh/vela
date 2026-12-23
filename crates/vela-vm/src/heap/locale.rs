//! What `Intl` and the `toLocale` methods do for every value: comparing texts in a locale's
//! order and writing numbers with their digits grouped. The rest is internal/intl's.

use super::Heap;
use crate::RunError;
use crate::value::{Pool, V, Val, View, units};
use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
use icu_collator::preferences::{CollationCaseFirst, CollationNumericOrdering};
use icu_collator::provider::{
    Baked, CollationDiacriticsV1, CollationJamoV1, CollationMetadataV1, CollationReorderingV1, CollationRootV1,
    CollationSpecialPrimariesV1, CollationTailoringV1,
};
use icu_collator::{Collator, CollatorPreferences};
use icu_normalizer::provider::{Baked as BakedForms, NormalizerNfdDataV1, NormalizerNfdTablesV1};
use icu_provider::{DataError, DataErrorKind, DataMarker, DataProvider, DataRequest, DataResponse};
use icu_segmenter::options::{SentenceBreakInvariantOptions, WordBreakInvariantOptions};
use icu_segmenter::{GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter};
use std::cmp::Ordering;

/// How [Heap::number_format] rounds, by the numbers of internal/intl/number_format.ts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// Halves away from zero.
    HalfUp,
    /// Halves to the even digit.
    HalfEven,
    /// Towards zero.
    Down,
}

/// The collators made so far, by what they are asked with (see [Asked]).
#[derive(Default)]
pub(crate) struct Collators(Vec<Option<Collator>>);

/// Unicode's own order, the one en-US has: what other languages change of it, megabytes for
/// the Chinese ones, is not linked in.
struct RootOrder;

macro_rules! provide {
    ($($from:ident: $($marker:ident)*;)*) => {$($(
        impl DataProvider<$marker> for RootOrder {
            fn load(&self, request: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                $from.load(request)
            }
        }
    )*)*};
}

provide! {
    Baked: CollationSpecialPrimariesV1 CollationRootV1 CollationDiacriticsV1 CollationJamoV1 CollationMetadataV1 CollationReorderingV1;
    BakedForms: NormalizerNfdDataV1 NormalizerNfdTablesV1;
}

impl DataProvider<CollationTailoringV1> for RootOrder {
    fn load(&self, request: DataRequest) -> Result<DataResponse<CollationTailoringV1>, DataError> {
        Err(DataErrorKind::IdentifierNotFound.with_req(CollationTailoringV1::INFO, request))
    }
}

/// A collator's options as the one number internal/intl/collator.ts makes of them.
#[derive(Clone, Copy)]
struct Asked(usize);

impl Asked {
    const COUNT: usize = 48;

    /// 0 variant, 1 accent, 2 case, 3 base.
    fn sensitivity(self) -> usize {
        self.0 % 4
    }

    /// 0 no, 1 upper, 2 lower.
    fn case_first(self) -> usize {
        self.0 / 4 % 3
    }

    fn numeric(self) -> bool {
        self.0 / 12 % 2 == 1
    }

    fn ignore_punctuation(self) -> bool {
        self.0 / 24 == 1
    }

    fn collator(self) -> Option<Collator> {
        let mut preferences = CollatorPreferences::default();
        preferences.case_first = match self.case_first() {
            0 => None,
            1 => Some(CollationCaseFirst::Upper),
            _ => Some(CollationCaseFirst::Lower),
        };
        preferences.numeric_ordering = self.numeric().then_some(CollationNumericOrdering::True);
        let mut options = CollatorOptions::default();
        options.strength = Some(match self.sensitivity() {
            0 => Strength::Tertiary,
            1 => Strength::Secondary,
            _ => Strength::Primary,
        });
        options.case_level = (self.sensitivity() == 2).then_some(CaseLevel::On);
        options.alternate_handling = self.ignore_punctuation().then_some(AlternateHandling::Shifted);
        Collator::try_new_unstable(&RootOrder, preferences, options).ok()
    }
}

/// Where each ASCII character sorts, letters whatever their case; 0 for those that count for
/// nothing and the units past ASCII.
const PRIMARY: [u8; 256] = {
    let order = b"\t\n\x0b\x0c\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789";
    let mut table = [0; 256];
    let mut at = 0;
    while at < order.len() {
        table[order[at] as usize] = at as u8 + 1;
        at += 1;
    }
    let mut letter = 0;
    while letter < 26 {
        table[b'a' as usize + letter] = (order.len() + letter) as u8 + 1;
        table[b'A' as usize + letter] = (order.len() + letter) as u8 + 1;
        letter += 1;
    }
    table
};

/// The order of two ASCII texts, where telling takes no more than [PRIMARY] and letter case.
fn compare_ascii(a: &[u8], b: &[u8], asked: Asked) -> Option<Ordering> {
    if asked.ignore_punctuation() {
        return None;
    }
    let mut case = Ordering::Equal;
    for (&x, &y) in a.iter().zip(b) {
        let (first, second) = (PRIMARY[usize::from(x)], PRIMARY[usize::from(y)]);
        if x == y {
            if first == 0 {
                return None;
            }
            continue;
        }
        if first == 0 || second == 0 || asked.numeric() && (x.is_ascii_digit() || y.is_ascii_digit()) {
            return None;
        }
        if first != second {
            return Some(first.cmp(&second));
        }
        // One letter in both cases: the small one is first, should nothing else differ.
        case = case.then(y.cmp(&x));
    }
    if a.len() != b.len() {
        let rest = if a.len() > b.len() { &a[b.len()..] } else { &b[a.len()..] };
        let counts = PRIMARY[usize::from(rest[0])] != 0 && !(asked.numeric() && rest[0].is_ascii_digit());
        return counts.then(|| a.len().cmp(&b.len()));
    }
    match asked.sensitivity() {
        1 | 3 => Some(Ordering::Equal),
        _ if case != Ordering::Equal && asked.case_first() == 1 => Some(case.reverse()),
        _ => Some(case),
    }
}

impl Heap {
    /// Where the segments of `text` end, for `Intl.Segmenter`: characters as people see them
    /// (`kind` 0), words (1) or sentences (2). Each end is doubled, plus one for a word that
    /// is letters, digits or the like.
    pub(crate) fn segment_ends(&mut self, pool: Pool<'_>, text: Val, kind: usize) -> Result<Val, RunError> {
        let V::Str(text) = text.unpack() else { return self.new_array(std::iter::empty()) };
        fn plain(ends: impl Iterator<Item = usize>) -> Vec<usize> {
            ends.map(|end| end * 2).collect()
        }
        let text = units(pool, self, text);
        let ends = match (kind, text.view()) {
            (0, View::One(text)) => plain(GraphemeClusterSegmenter::new().segment_latin1(text)),
            (0, View::Two(text)) => plain(GraphemeClusterSegmenter::new().segment_utf16(text)),
            (1, view) => {
                #[cfg(not(target_family = "wasm"))]
                let words = WordSegmenter::new_dictionary(WordBreakInvariantOptions::default());
                // The dictionaries (Chinese, Japanese, Thai, ...) are two megabytes.
                #[cfg(target_family = "wasm")]
                let words = WordSegmenter::new_for_non_complex_scripts(WordBreakInvariantOptions::default());
                // The library goes by a word's last character, V8 by any: a mark may end one.
                let mut start = 0;
                let mut end = |end: usize, like: bool, lettered: &dyn Fn(std::ops::Range<usize>) -> bool| {
                    let like = like || lettered(start..end);
                    start = end;
                    end * 2 + usize::from(like)
                };
                let counts = |c: char| c.is_alphabetic() || c.is_ascii_digit();
                match view {
                    View::One(text) => {
                        let lettered = |at: std::ops::Range<usize>| text[at].iter().any(|&unit| counts(unit.into()));
                        words.segment_latin1(text).iter_with_word_type().map(|(at, kind)| end(at, kind.is_word_like(), &lettered)).collect()
                    }
                    View::Two(text) => {
                        let lettered = |at: std::ops::Range<usize>| {
                            char::decode_utf16(text[at].iter().copied()).any(|c| c.is_ok_and(counts))
                        };
                        words.segment_utf16(text).iter_with_word_type().map(|(at, kind)| end(at, kind.is_word_like(), &lettered)).collect()
                    }
                }
            }
            (_, View::One(text)) => plain(SentenceSegmenter::new(SentenceBreakInvariantOptions::default()).segment_latin1(text)),
            (_, View::Two(text)) => plain(SentenceSegmenter::new(SentenceBreakInvariantOptions::default()).segment_utf16(text)),
        };
        // The first boundary is the start.
        self.new_array(ends.into_iter().skip(1).map(|end| Val::num(end as f64)))
    }

    /// `-1`, `0` or `1` as text `a` sorts before, with or after `b` in en-US. `asked` is the
    /// collator's options, 0 for the usual ones.
    pub(crate) fn collate(&mut self, pool: Pool<'_>, a: Val, b: Val, asked: usize) -> Result<Val, RunError> {
        let asked = Asked(asked % Asked::COUNT);
        if a == b {
            return Ok(Val::int(0));
        }
        if let (V::Str(x), V::Str(y)) = (a.unpack(), b.unpack()) {
            let (x, y) = (units(pool, self, x), units(pool, self, y));
            if let (View::One(x), View::One(y)) = (x.view(), y.view())
                && let Some(order) = compare_ascii(x, y, asked)
            {
                return Ok(Val::int(order as i32));
            }
        }
        let (x, y) = (self.to_units(pool, a)?, self.to_units(pool, b)?);
        let made = &mut self.collators.0;
        if made.is_empty() {
            made.resize_with(Asked::COUNT, || None);
        }
        if made[asked.0].is_none() {
            made[asked.0] = asked.collator();
        }
        let order = match &made[asked.0] {
            Some(collator) => collator.as_borrowed().compare_utf16(&x, &y),
            None => x.cmp(&y),
        };
        Ok(Val::int(order as i32))
    }

    /// `n` rounded to at most `most` places after the point and written with at least `least`,
    /// of at least `whole_digits` before the point, thousands apart by commas if `grouped`, between the texts `around`, a minus before both.
    /// As a percentage it is `percent` places further on. `undefined` for NaN and infinities.
    pub(crate) fn number_format(&mut self, pool: Pool<'_>, n: f64, [least, most, percent, whole_digits]: [usize; 4], grouped: bool, rounding: Rounding, around: [Val; 2]) -> Result<Val, RunError> {
        if !n.is_finite() {
            return Ok(Val::UNDEFINED);
        }
        // The shortest digits that mean `n`, and how many of them are before the point.
        let mut buffer = ryu_js::Buffer::new();
        let text = buffer.format(n.abs()).as_bytes();
        let (mantissa, exponent) = match text.iter().position(|&byte| byte == b'e') {
            Some(at) => {
                let digits = std::str::from_utf8(&text[at + 1..]).unwrap_or("0");
                (&text[..at], digits.trim_start_matches('+').parse::<i64>().unwrap_or(0))
            }
            None => (text, 0),
        };
        let whole = mantissa.iter().position(|&byte| byte == b'.').unwrap_or(mantissa.len());
        let mut digits: Vec<u8> = mantissa.iter().filter(|&&byte| byte != b'.').map(|byte| byte - b'0').collect();
        let mut point = whole as i64 + exponent + percent as i64;
        if point < 0 {
            digits.splice(0..0, std::iter::repeat_n(0, -point as usize));
            point = 0;
        }
        let point = point as usize;
        if digits.len() < point {
            digits.resize(point, 0);
        }
        let mut point = point;
        if digits.len() > point + most {
            let half = digits[point + most] == 5 && digits[point + most + 1..].iter().all(|&digit| digit == 0);
            let odd = (point + most).checked_sub(1).is_some_and(|last| digits[last] % 2 == 1);
            let up = match rounding {
                Rounding::Down => false,
                Rounding::HalfEven if half => odd,
                _ => digits[point + most] >= 5,
            };
            digits.truncate(point + most);
            if up {
                let mut at = digits.len();
                loop {
                    if at == 0 {
                        digits.insert(0, 1);
                        point += 1;
                        break;
                    }
                    at -= 1;
                    if digits[at] < 9 {
                        digits[at] += 1;
                        break;
                    }
                    digits[at] = 0;
                }
            }
        }
        while digits.len() > point + least && digits.last() == Some(&0) {
            digits.pop();
        }
        if digits.len() < point + least {
            digits.resize(point + least, 0);
        }
        if point < whole_digits {
            digits.splice(0..0, std::iter::repeat_n(0, whole_digits - point));
            point = whole_digits;
        }
        let zeros = digits[..point - whole_digits].iter().take_while(|&&digit| digit == 0).count();
        let (before, after) = (&digits[zeros..point], &digits[point..]);
        let [prefix, suffix] = around;
        let mut out: Vec<u16> = Vec::with_capacity(digits.len() * 2 + 4);
        if n.is_sign_negative() {
            out.push(u16::from(b'-'));
        }
        if prefix != Val::UNDEFINED {
            out.extend_from_slice(&self.to_units(pool, prefix)?);
        }
        let digit = |&digit: &u8| u16::from(b'0' + digit);
        for (at, value) in before.iter().enumerate() {
            if grouped && at > 0 && (before.len() - at) % 3 == 0 {
                out.push(u16::from(b','));
            }
            out.push(digit(value));
        }
        if !after.is_empty() {
            out.push(u16::from(b'.'));
            out.extend(after.iter().map(digit));
        }
        if suffix != Val::UNDEFINED {
            out.extend_from_slice(&self.to_units(pool, suffix)?);
        }
        self.alloc_str(&out)
    }
}

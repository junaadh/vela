//! Bytecode instructions for a compiled regex

#[cfg(not(feature = "std"))]
use alloc::{boxed::Box, vec::Vec};

use crate::api;
use crate::bytesearch::{AsciiBitmap, ByteArraySet, ByteBitmap};
use crate::types::{BracketContents, CaptureGroupID, LoopID};
extern crate memchr;
use memchr::memmem;

type JumpTarget = u32;

/// The maximum size of a byte sequence instruction.
pub const MAX_BYTE_SEQ_LENGTH: usize = 16;

/// The maximum size of an array-type-charset instruction.
/// This also happens to be the maximum number of characters in case-insensitive
/// equivalence classes.
pub const MAX_CHAR_SET_LENGTH: usize = 4;

#[derive(Debug, Clone)]
pub struct LoopFields {
    pub loop_id: LoopID,
    pub min_iters: usize,
    pub max_iters: usize,
    pub greedy: bool,
    pub exit: JumpTarget,
}

#[derive(Debug, Clone)]
/// The list of bytecode instructions.
pub enum Insn {
    /// The match was successful.
    Goal,

    /// Match a single char.
    Char(u32),

    /// Match the start of a line (if multiline); emitted by '^'
    StartOfLine {
        multiline: bool,
    },

    /// Match the end of a line; emitted by '$'
    EndOfLine {
        multiline: bool,
    },

    /// Match any character except a line terminator; emitted by '.' only when
    /// the dot_all flag is set to true.
    MatchAny,

    /// Match any character except a line terminator; emitted by '.'
    MatchAnyExceptLineTerminator,

    /// Enter a loop from "outside".
    EnterLoop(LoopFields),

    /// Re-enter a loop.
    LoopAgain {
        begin: JumpTarget,
    },

    /// The next instruction is a "1Char" instruction which always matches one
    /// character. Attempt to match it [min, max] times.
    Loop1CharBody {
        min_iters: usize,
        max_iters: usize,
        greedy: bool,
    },

    /// Set the IP to a new value.
    Jump {
        target: JumpTarget,
    },

    /// The next instruction is the primary branch.
    /// If it fails to match, jump to secondary.
    Alt {
        secondary: JumpTarget,
    },

    /// Enter a capture group.
    BeginCaptureGroup(CaptureGroupID),

    /// Exit a capture group.
    EndCaptureGroup(CaptureGroupID),

    /// Clear a capture group.
    ResetCaptureGroup(CaptureGroupID),

    /// Perform a backreference match.
    BackRef {
        group: u32,
        icase: bool,
    },

    /// Match the next character against the bracket contents, stored at the given index in the CompiledRegex.
    Bracket(usize),

    /// A simple bitmap bracket for ASCII.
    /// It contains a bitmap of the range [0, 127].
    AsciiBracket(AsciiBitmap),

    /// Perform a lookahead assertion.
    Lookahead {
        negate: bool,
        start_group: CaptureGroupID,
        end_group: CaptureGroupID,
        continuation: JumpTarget,
    },

    /// Perform a lookbehind assertion.
    Lookbehind {
        negate: bool,
        start_group: CaptureGroupID,
        end_group: CaptureGroupID,
        continuation: JumpTarget,
    },

    /// \w or \W word boundaries.
    WordBoundary {
        invert: bool,
    },

    /// \w or \W word boundaries in Unicode case-insensitive mode.
    /// This considers characters that fold to ASCII word chars as word chars,
    /// per ES9 21.2.2.6.1.
    WordBoundaryUnicodeICase {
        invert: bool,
    },

    /// Match any of the contained chars
    /// There is no length field; characters are simply duplicated as necessary.
    CharSet([u32; MAX_CHAR_SET_LENGTH]),

    /// Match the next byte against some possibilities.
    ByteSet2(ByteArraySet<[u8; 2]>),
    ByteSet3(ByteArraySet<[u8; 3]>),
    ByteSet4(ByteArraySet<[u8; 4]>),

    /// Match a sequence of literal bytes.
    ByteSeq1([u8; 1]),
    ByteSeq2([u8; 2]),
    ByteSeq3([u8; 3]),
    ByteSeq4([u8; 4]),
    ByteSeq5([u8; 5]),
    ByteSeq6([u8; 6]),
    ByteSeq7([u8; 7]),
    ByteSeq8([u8; 8]),
    ByteSeq9([u8; 9]),
    ByteSeq10([u8; 10]),
    ByteSeq11([u8; 11]),
    ByteSeq12([u8; 12]),
    ByteSeq13([u8; 13]),
    ByteSeq14([u8; 14]),
    ByteSeq15([u8; 15]),
    ByteSeq16([u8; 16]),

    /// An instruction that always fails, which may be produced in weird cases
    /// like an inverted bracket which matches everything.
    JustFail,
}

/// The peeled prefix start predicate.
/// This is a fast way of locating the first potential match.
#[derive(Debug, Clone)]
pub enum StartPredicate {
    /// May match an arbitrary sequence.
    Arbitrary,

    /// Look for the first instance of any of the given bytes.
    ByteSet1([u8; 1]),
    ByteSet2([u8; 2]),
    ByteSet3([u8; 3]),

    /// Look for a byte sequence.
    ByteSeq(Box<memmem::Finder<'static>>),

    /// Look for a byte which matches the bitmap.
    ByteBracket(ByteBitmap),

    /// The regex is anchored to the start of the line/string.
    /// This avoids string searching entirely and only tries matching at the beginning.
    StartAnchored,

    /// Vela: the code units a match may start with, and whether only at the start.
    #[cfg(feature = "utf16")]
    Units(Box<StartUnits>),
}

/// Vela: where in a string of code units a match can start.
#[cfg(feature = "utf16")]
#[derive(Debug, Clone)]
pub struct StartUnits {
    /// A bit for each unit below 256 that may start one.
    pub low: [u64; 4],
    /// Whether one from 256 on may.
    pub others: bool,
    /// Whether a match can only be at the start of the string.
    pub anchored: bool,
    /// Whether a match can only be at the start of a line.
    pub lines: bool,
    /// The units, when they are one to three, all below 256.
    few: Option<[u16; 3]>,
}

#[cfg(feature = "utf16")]
impl StartUnits {
    pub const NONE: StartUnits = StartUnits { low: [0; 4], others: false, anchored: false, lines: false, few: None };
    /// No unit is ruled out, and the match may take none at all.
    pub const ANY: StartUnits = StartUnits { low: [!0; 4], others: true, anchored: false, lines: false, few: None };

    /// Adds the code points from `first` to `last`, as the units they start with.
    pub fn add(&mut self, first: u32, last: u32) {
        for c in first..=last.min(255) {
            self.low[(c / 64) as usize] |= 1 << (c % 64);
        }
        // One past the BMP starts with a surrogate, which is one of the others too.
        self.others |= last > 255;
    }

    pub fn is_any(&self) -> bool {
        self.others && self.low == [!0; 4]
    }

    /// Picks the units out, if few.
    pub fn settle(&mut self) {
        let count: u32 = self.low.iter().map(|bits| bits.count_ones()).sum();
        if !self.others && (1..=3).contains(&count) {
            let mut units = (0..256).filter(|&unit| self.contains(unit));
            if let Some(first) = units.next() {
                let second = units.next().unwrap_or(first);
                self.few = Some([first, second, units.next().unwrap_or(first)]);
            }
        }
    }

    #[inline(always)]
    fn contains(&self, unit: u16) -> bool {
        if unit < 256 {
            self.low[usize::from(unit / 64)] & (1 << (unit % 64)) != 0
        } else {
            self.others
        }
    }

    /// The first place at or after `from` where a match of `text` can start, `None` if there
    /// is none. A place past the end is left to the engine.
    pub fn find(&self, text: &[u16], from: usize) -> Option<usize> {
        let Some(rest) = text.get(from..) else { return Some(from) };
        if self.anchored {
            let possible = self.is_any() || rest.first().is_some_and(|&unit| self.contains(unit));
            return (from == 0 && possible).then_some(0);
        }
        if self.lines {
            return self.find_line(text, from);
        }
        let at = match self.few {
            Some([a, b, c]) => {
                after_first(rest, |unit| (unit == a) | (unit == b) | (unit == c))? - 1
            }
            None => rest.iter().position(|&unit| self.contains(unit))?,
        };
        Some(from + at)
    }

    /// `find` for a pattern that starts with a multiline `^`.
    fn find_line(&self, text: &[u16], mut from: usize) -> Option<usize> {
        let ends = |unit: u16| (unit == 0x0A) | (unit == 0x0D) | (unit == 0x2028) | (unit == 0x2029);
        // A match that may take nothing may be at the end too.
        let any = self.is_any();
        if from > 0 && !ends(text[from - 1]) {
            from = after_first(&text[from..], ends)? + from;
        }
        while !any && !text.get(from).is_some_and(|&unit| self.contains(unit)) {
            from = after_first(&text[from..], ends)? + from;
        }
        Some(from)
    }
}

/// The place after the first unit in `text` that `is` it.
#[inline(always)]
fn after_first(text: &[u16], is: impl Fn(u16) -> bool) -> Option<usize> {
    // Blocks without a branch inside, which the compiler makes vector code of.
    let skipped = text
        .chunks_exact(16)
        .take_while(|chunk| !chunk.iter().fold(false, |found, &unit| found | is(unit)))
        .count()
        * 16;
    Some(skipped + text[skipped..].iter().position(|&unit| is(unit))? + 1)
}

/// Vela: a bracket, with the answers for the code points below 256.
#[derive(Debug, Clone)]
pub struct Bracket {
    contents: BracketContents,
    low: [u64; 4],
}

impl Bracket {
    pub fn new(contents: BracketContents) -> Bracket {
        let mut low = [0; 4];
        for cp in 0..256 {
            if contents.cps.contains(cp) != contents.invert {
                low[cp as usize / 64] |= 1 << (cp % 64);
            }
        }
        Bracket { contents, low }
    }

    /// Whether it matches `cp`.
    #[inline(always)]
    pub fn contains(&self, cp: u32) -> bool {
        match self.low.get(cp as usize / 64) {
            Some(bits) => bits >> (cp % 64) & 1 != 0,
            None => self.contents.cps.contains(cp) != self.contents.invert,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompiledRegex {
    // Sequence of instructions.
    pub insns: Vec<Insn>,

    // The bracket contents, indexed by the value of the `Bracket` instruction.
    pub brackets: Vec<Bracket>,

    // Predicate to rapidly find the first potential match.
    pub start_pred: StartPredicate,

    // Vela: whether there is a backreference, which could see a group that matching went back into.
    pub backrefs: bool,

    // Number of loops, used to populate loop data.
    pub loops: u32,

    // Number of capture groups, used to populate capture group data.
    pub groups: u32,

    // A list of capture group names. This is either:
    //   - Empty, if there were no named capture groups.
    //   - A list of names with length `groups`, corresponding to the capture
    //     group names in order. Groups without names have an empty string.
    pub group_names: Box<[Box<str>]>,

    // Flags controlling matching.
    pub flags: api::Flags,
}

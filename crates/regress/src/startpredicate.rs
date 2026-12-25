//! Support for quickly finding potential match locations.
#[cfg(not(feature = "utf16"))]
use crate::bytesearch::ByteBitmap;
#[cfg(not(feature = "utf16"))]
use crate::codepointset;
use crate::insn::StartPredicate;
// Vela: matching over UTF-16 looks for code units, not for UTF-8 bytes.
#[cfg(feature = "utf16")]
use crate::insn::StartUnits;
use crate::ir;
use crate::ir::Node;
#[cfg(not(feature = "utf16"))]
use crate::util::{add_utf8_first_bytes_to_bitmap, utf8_first_byte};
#[cfg(not(feature = "std"))]
use alloc::{boxed::Box, vec::Vec};
#[cfg(not(feature = "utf16"))]
use memchr::memmem;

/// Check if a node is anchored to the start of the line/string.
/// Returns true if the node begins with a StartOfLine anchor.
/// Vela: with `lines`, whether it can only match at the start of a line.
fn is_start_anchored(n: &Node, lines: bool) -> bool {
    match n {
        Node::Anchor {
            anchor_type: ir::AnchorType::StartOfLine,
            multiline,
        } => lines || !multiline,
        Node::Cat(nodes) => {
            // For concatenation, check if the first node is start-anchored
            nodes.first().is_some_and(|node| is_start_anchored(node, lines))
        }
        Node::CaptureGroup { contents, .. } => is_start_anchored(contents, lines),
        // For alternation, both arms must be start-anchored
        Node::Alt(left, right) => is_start_anchored(left, lines) && is_start_anchored(right, lines),
        // Other nodes are not anchored
        _ => false,
    }
}

/// Convert the code point set to a first-byte bitmap.
/// That is, make a list of all of the possible first bytes of every contained
/// code point, and store that in a bitmap.
#[cfg(not(feature = "utf16"))]
fn cps_to_first_byte_bitmap(input: &codepointset::CodePointSet) -> Box<ByteBitmap> {
    let mut bitmap = Box::<ByteBitmap>::default();
    for iv in input.intervals() {
        add_utf8_first_bytes_to_bitmap(*iv, &mut bitmap);
    }
    bitmap
}

/// The "IR" for a start predicate.
#[cfg(not(feature = "utf16"))]
enum AbstractStartPredicate {
    /// No predicate.
    Arbitrary,

    /// Sequence of non-empty bytes.
    Sequence(Vec<u8>),

    /// Set of bytes.
    Set(Box<ByteBitmap>),
}

#[cfg(not(feature = "utf16"))]
impl AbstractStartPredicate {
    /// \return the disjunction of two predicates.
    /// That is, a predicate that matches x OR y.
    fn disjunction(x: Self, y: Self) -> Self {
        match (x, y) {
            (Self::Arbitrary, _) => Self::Arbitrary,
            (_, Self::Arbitrary) => Self::Arbitrary,

            (Self::Sequence(s1), Self::Sequence(s2)) => {
                // Compute the length of the shared prefix.
                let shared_len = s1.iter().zip(s2.iter()).take_while(|(a, b)| a == b).count();
                debug_assert!(s1[..shared_len] == s2[..shared_len]);
                if shared_len > 0 {
                    // Use the shared prefix.
                    Self::Sequence(s1[..shared_len].to_vec())
                } else {
                    // Use a set of their first byte.
                    Self::Set(Box::new(ByteBitmap::new(&[s1[0], s2[0]])))
                }
            }

            (Self::Set(mut s1), Self::Set(s2)) => {
                s1.bitor(s2.as_ref());
                Self::Set(s1)
            }

            (Self::Set(mut s1), Self::Sequence(s2)) => {
                // Add first byte to set.
                s1.set(s2[0]);
                Self::Set(s1)
            }

            (Self::Sequence(s1), Self::Set(mut s2)) => {
                s2.set(s1[0]);
                Self::Set(s2)
            }
        }
    }

    /// Resolve ourselves to a concrete start predicate.
    fn resolve_to_insn(self) -> StartPredicate {
        match self {
            Self::Arbitrary => StartPredicate::Arbitrary,
            Self::Sequence(vals) => match vals.len() {
                0 => StartPredicate::Arbitrary,
                1 => StartPredicate::ByteSet1([vals[0]]),
                _ => StartPredicate::ByteSeq(Box::new(memmem::Finder::new(&vals).into_owned())),
            },
            Self::Set(bm) => match bm.count_bits() {
                0 => StartPredicate::Arbitrary,
                1 => StartPredicate::ByteSet1(bm.as_array()),
                2 => StartPredicate::ByteSet2(bm.as_array()),
                3 => StartPredicate::ByteSet3(bm.as_array()),
                _ => StartPredicate::ByteBracket(*bm),
            },
        }
    }
}

/// Vela: what a predicate is made of, so one walk serves bytes and code units.
trait Predicate: Sized {
    /// Anything may start a match.
    fn arbitrary() -> Self;
    /// That of a node with no others in it; None if it is zero-width.
    fn leaf(n: &Node) -> Option<Self>;
    /// That of x OR y.
    fn either(x: Self, y: Self) -> Self;
}

/// Compute any start-predicate for a node..
/// If this returns None, then the instruction is conceptually zero-width (e.g.
/// lookahead assertion) and does not contribute to the predicate.
/// If this returns an arbitrary one, then there is no predicate.
fn compute_start_predicate<P: Predicate>(n: &Node) -> Option<P> {
    match n {
        // Cats return the first non-None value, if any.
        Node::Cat(nodes) => nodes.iter().filter_map(compute_start_predicate::<P>).next(),

        // Capture groups delegate to their contents.
        Node::CaptureGroup { contents, .. } => compute_start_predicate(contents),

        // Zero-width assertions are one of the few instructions that impose no start predicate.
        Node::LookaroundAssertion { .. } => None,

        Node::Loop { loopee, quant, .. } => {
            // TODO: we could try to join two predicates if the loop were optional.
            if quant.min > 0 {
                compute_start_predicate(loopee)
            } else {
                Some(P::arbitrary())
            }
        }

        Node::Loop1CharBody { loopee, quant } => {
            // TODO: we could try to join two predicates if the loop were optional.
            if quant.min > 0 {
                compute_start_predicate(loopee)
            } else {
                Some(P::arbitrary())
            }
        }

        // This one is interesting - we compute the disjunction of the predicates of our two arms.
        Node::Alt(left, right) => {
            if let (Some(x), Some(y)) = (
                compute_start_predicate(left),
                compute_start_predicate(right),
            ) {
                Some(P::either(x, y))
            } else {
                // This indicates that one of our branches could match the empty string.
                Some(P::arbitrary())
            }
        }

        _ => P::leaf(n),
    }
}

#[cfg(not(feature = "utf16"))]
impl Predicate for AbstractStartPredicate {
    fn arbitrary() -> Self {
        Self::Arbitrary
    }

    fn either(x: Self, y: Self) -> Self {
        Self::disjunction(x, y)
    }

    fn leaf(n: &Node) -> Option<Self> {
        let arbitrary = Some(Self::Arbitrary);
        match n {
            Node::ByteSequence(bytevec) => Some(Self::Sequence(bytevec.clone())),
            Node::ByteSet(bytes) => Some(Self::Set(Box::new(ByteBitmap::new(bytes)))),

            Node::CharSet(chars) => {
                // Pick the first bytes out.
                let bytes = chars
                    .iter()
                    .map(|&c| utf8_first_byte(c))
                    .collect::<Vec<_>>();
                Some(Self::Set(Box::new(ByteBitmap::new(&bytes))))
            }

            // Brackets get a bitmap.
            Node::Bracket(bc) => {
                // If our bracket is inverted, construct the set of code points not contained.
                let storage;
                let cps = if bc.invert {
                    storage = bc.cps.inverted();
                    &storage
                } else {
                    &bc.cps
                };
                let bitmap = cps_to_first_byte_bitmap(cps);
                Some(Self::Set(bitmap))
            }

            // Empty, Goal, BackRef: nothing known. StringSets come from TC39 "sequence
            // properties" and are very rare. Most chars have been optimized to ByteSeq or
            // AnyBytes2 (TODO: icase through a bitmap of de-folded first bytes). MatchAny is
            // too common to do a fast prefix search for. TODO: exploit some anchors.
            _ => arbitrary,
        }
    }
}

/// Vela: the code units a match may start with. Folding has been done by now: a case
/// insensitive character is a set of its cases, and a bracket holds them all.
#[cfg(feature = "utf16")]
impl Predicate for StartUnits {
    fn arbitrary() -> Self {
        StartUnits::ANY
    }

    fn either(mut x: Self, y: Self) -> Self {
        x.low.iter_mut().zip(y.low).for_each(|(a, b)| *a |= b);
        x.others |= y.others;
        x
    }

    fn leaf(n: &Node) -> Option<Self> {
        let mut units = StartUnits::NONE;
        match n {
            Node::Char { c } => units.add(*c, *c),
            Node::CharSet(chars) => chars.iter().for_each(|&c| units.add(c, c)),
            Node::ByteSet(bytes) => bytes.iter().for_each(|&b| units.add(b.into(), b.into())),
            Node::Bracket(bc) => {
                let storage;
                let cps = if bc.invert {
                    storage = bc.cps.inverted();
                    &storage
                } else {
                    &bc.cps
                };
                cps.intervals().iter().for_each(|iv| units.add(iv.first, iv.last));
            }
            // These take no character: what follows says where a match starts.
            Node::Anchor { .. } | Node::WordBoundary { .. } => return None,
            _ => return Some(StartUnits::ANY),
        }
        Some(units)
    }
}

/// \return the start predicate for a Regex.
#[cfg(not(feature = "utf16"))]
pub fn predicate_for_re(re: &ir::Regex) -> StartPredicate {
    // Check if the regex is anchored to the start - if so, we can optimize
    // by avoiding string searching entirely. However, only do this when
    // multiline mode is disabled, since in multiline mode ^ can match
    // at the beginning of any line, not just the string start.
    if is_start_anchored(&re.node, false) && !re.flags.multiline {
        return StartPredicate::StartAnchored;
    }

    compute_start_predicate::<AbstractStartPredicate>(&re.node)
        .unwrap_or(AbstractStartPredicate::Arbitrary)
        .resolve_to_insn()
}

/// Vela: \return the start predicate for a Regex matched over code units.
#[cfg(feature = "utf16")]
pub fn predicate_for_re(re: &ir::Regex) -> StartPredicate {
    // `is_start_anchored` looks at each anchor's own `multiline`, which a group may change.
    let anchored = is_start_anchored(&re.node, false);
    let mut units = compute_start_predicate(&re.node).unwrap_or(StartUnits::ANY);
    units.anchored = anchored;
    units.lines = !anchored && is_start_anchored(&re.node, true);
    if !anchored && !units.lines && units.is_any() {
        return StartPredicate::Arbitrary;
    }
    units.settle();
    StartPredicate::Units(Box::new(units))
}

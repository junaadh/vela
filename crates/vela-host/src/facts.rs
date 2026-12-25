//! What a program's start needs to know of the text of a source module. The build of the crate
//! that has Node's library finds it (its build.rs includes this file), as reading those
//! megabytes at every start costs.

use std::hash::Hasher;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceFacts {
    /// It names `ArrayBuffer` or a typed array, which the prelude defines.
    pub buffers: bool,
    /// Another text has another.
    pub fingerprint: u64,
}

impl SourceFacts {
    pub fn of(text: &str) -> Self {
        let mut hasher = std::hash::DefaultHasher::new();
        hasher.write(text.as_bytes());
        Self { buffers: mentions_buffers(text), fingerprint: hasher.finish() }
    }
}

/// Whether TypeScript type text names `ArrayBuffer` or a typed array, which the prelude
/// defines.
pub(crate) fn mentions_buffers(ts: &str) -> bool {
    // Words are runs of ASCII letters and digits. Every word that qualifies holds
    // "Array", so only the words around its matches are looked at: a substring search,
    // not a walk over every word of Node's library.
    let bytes = ts.as_bytes();
    ts.match_indices("Array").any(|(at, _)| {
        let start = bytes[..at].iter().rposition(|b| !b.is_ascii_alphanumeric()).map_or(0, |i| i + 1);
        let end = bytes[at..].iter().position(|b| !b.is_ascii_alphanumeric()).map_or(bytes.len(), |i| at + i);
        let word = &ts[start..end];
        word == "ArrayBuffer" || (word.len() > 5 && word.ends_with("Array") && word != "ReadonlyArray")
    })
}

#[cfg(test)]
mod mentions_tests {
    use super::mentions_buffers;

    #[test]
    fn finds_the_words_that_name_buffers() {
        // The words split out the long way, as the search must agree with.
        let slow = |ts: &str| {
            ts.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| word == "ArrayBuffer" || (word.len() > 5 && word.ends_with("Array") && word != "ReadonlyArray"))
        };
        for text in [
            "",
            "Array<T>",
            "x: Uint8Array",
            "ArrayBuffer",
            "ArrayBufferLike",
            "ReadonlyArray<number>",
            "Array.isArray(x)",
            "éUint8Array",
            "MyArrayThing, Array",
            "SharedArrayBuffer",
            "ReadonlyArray ReadonlyArray Float64Array",
        ] {
            assert_eq!(mentions_buffers(text), slow(text), "{text}");
        }
    }
}

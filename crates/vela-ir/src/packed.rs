//! Texts built into Vela that few programs read: its library's sources.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::OnceLock;

/// A compressed text, unpacked once, when it is first read.
pub struct Packed {
    bytes: &'static [u8],
    len: usize,
    unpack: fn(&[u8], usize) -> Option<Vec<u8>>,
    text: OnceLock<Box<str>>,
}

impl Packed {
    /// A text of `len` bytes, which `unpack` gives of `bytes` and `len`.
    pub const fn new(bytes: &'static [u8], len: usize, unpack: fn(&[u8], usize) -> Option<Vec<u8>>) -> Self {
        Self { bytes, len, unpack, text: OnceLock::new() }
    }

    /// The text's length in bytes. The text is not read.
    pub fn size(&self) -> usize {
        self.len
    }
}

impl Deref for Packed {
    type Target = str;

    fn deref(&self) -> &str {
        self.text.get_or_init(|| {
            let text = (self.unpack)(self.bytes, self.len).filter(|text| text.len() == self.len);
            text.and_then(|text| String::from_utf8(text).ok()).expect("a text that Vela's build packed").into_boxed_str()
        })
    }
}

/// The source of a module that the host gives.
#[derive(Clone)]
pub enum HostText {
    Given(Cow<'static, str>),
    Packed(&'static Packed),
}

impl Deref for HostText {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            HostText::Given(text) => text,
            HostText::Packed(text) => text,
        }
    }
}

impl std::fmt::Debug for HostText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let size = match self {
            HostText::Given(text) => text.len(),
            HostText::Packed(text) => text.size(),
        };
        write!(f, "HostText({size} bytes)")
    }
}

impl<T: Into<Cow<'static, str>>> From<T> for HostText {
    fn from(text: T) -> Self {
        HostText::Given(text.into())
    }
}

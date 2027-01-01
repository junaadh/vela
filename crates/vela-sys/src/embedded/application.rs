//! What an application is made of, and its bytes: an index, and then what the index is of, so
//! that reading it touches no more than the index.

/// The first bytes. The number is the format's.
const MAGIC: &[u8; 8] = b"VELASEA4";
const DAMAGED: &str = "the application in this executable is damaged";

/// How an application starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// Node's: the main script's text, a CommonJS one.
    #[default]
    Script = 0,
    /// Node's: the main script's text, an ES module.
    Module = 1,
    /// Vela's: the main file is one of the files.
    Program = 2,
}

/// What may add to the options an application was made with (Node's `execArgvExtension`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Extension {
    None = 0,
    /// `NODE_OPTIONS`.
    #[default]
    Env = 1,
    /// `--node-options=` on the command line.
    Cli = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File<'a> {
    Content(&'a [u8]),
    /// To another path in the tree.
    Link(&'a str),
    /// One with nothing in it; the others are known by what they hold.
    Folder,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Application<'a> {
    pub kind: Kind,
    pub extension: Extension,
    /// Whether it does not say that Node's feature is experimental.
    pub quiet: bool,
    /// Whether the files are mounted.
    pub mounts: bool,
    /// Whether it runs without the interpreter's dispatch loop, in code that was all made ahead.
    pub only: bool,
    /// The main script's path as it was given; a [Kind::Program]'s in the tree.
    pub main: &'a str,
    /// The text of a main script; a program's is a file.
    pub source: &'a [u8],
    pub options: Vec<&'a str>,
    /// What `getAsset` gives.
    pub assets: Vec<(&'a str, &'a [u8])>,
    pub files: Vec<(&'a str, File<'a>)>,
    /// The compiled code of the files, for this build of Vela.
    pub code: &'a [u8],
    /// The machine code of its loops, if it was made with that.
    pub native: &'a [u8],
    /// The machine code of its WebAssembly modules: the hash of each one's bytes, and its code.
    pub wasm: Vec<(&'a [u8], &'a [u8])>,
}

struct Writer<'a> {
    index: Vec<u8>,
    contents: Vec<&'a [u8]>,
    /// The bytes of `contents`.
    length: u64,
}

impl<'a> Writer<'a> {
    fn number(&mut self, value: usize) {
        self.index.extend_from_slice(&(value as u32).to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len());
        self.index.extend_from_slice(text.as_bytes());
    }

    /// Contents start at a multiple of 16, for whoever reads numbers from them.
    fn content(&mut self, bytes: &'a [u8]) {
        self.index.extend_from_slice(&self.length.to_le_bytes());
        self.index.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        let padding = bytes.len().next_multiple_of(16) - bytes.len();
        self.contents.push(bytes);
        self.contents.push(&[0; 16][..padding]);
        self.length += (bytes.len() + padding) as u64;
    }
}

struct Reader<'a> {
    index: &'a [u8],
    contents: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.index.split_at_checked(length)?;
        self.index = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn number(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn place(&mut self) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(self.take(8)?.try_into().ok()?)).ok()
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = self.number()?;
        std::str::from_utf8(self.take(length)?).ok()
    }

    fn content(&mut self) -> Option<&'a [u8]> {
        let (start, length) = (self.place()?, self.place()?);
        self.contents.get(start..start.checked_add(length)?)
    }

    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.number()?;
        // No more room than there are bytes left: the count may be damaged.
        let mut items = Vec::with_capacity(count.min(self.index.len()));
        for _ in 0..count {
            items.push(item(self)?);
        }
        Some(items)
    }
}

impl<'a> Application<'a> {
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Writer { index: Vec::new(), contents: Vec::new(), length: 0 };
        out.index.extend_from_slice(&[self.kind as u8, self.extension as u8, u8::from(self.quiet), u8::from(self.mounts), u8::from(self.only)]);
        out.text(self.main);
        out.content(self.source);
        out.content(self.code);
        out.content(self.native);
        out.number(self.wasm.len());
        for (of, code) in &self.wasm {
            out.content(of);
            out.content(code);
        }
        out.number(self.options.len());
        for option in &self.options {
            out.text(option);
        }
        out.number(self.assets.len());
        for (key, content) in &self.assets {
            out.text(key);
            out.content(content);
        }
        out.number(self.files.len());
        for (path, file) in &self.files {
            out.text(path);
            match file {
                File::Content(content) => {
                    out.index.push(0);
                    out.content(content);
                }
                File::Link(to) => {
                    out.index.push(1);
                    out.text(to);
                }
                File::Folder => out.index.push(2),
            }
        }
        let Writer { mut index, contents, length } = out;
        index.resize(index.len().next_multiple_of(16), 0);
        let mut bytes = Vec::with_capacity(16 + index.len() + length as usize);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(index.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&index);
        for content in contents {
            bytes.extend_from_slice(content);
        }
        bytes
    }

    pub fn read(bytes: &'a [u8]) -> Result<Self, &'static str> {
        Self::parse(bytes).ok_or(DAMAGED)
    }

    fn parse(bytes: &'a [u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let (length, rest) = rest.split_at_checked(8)?;
        let length = usize::try_from(u64::from_le_bytes(length.try_into().ok()?)).ok()?;
        let (index, contents) = rest.split_at_checked(length)?;
        let mut from = Reader { index, contents };
        let kind = match from.byte()? {
            0 => Kind::Script,
            1 => Kind::Module,
            2 => Kind::Program,
            _ => return None,
        };
        let extension = match from.byte()? {
            0 => Extension::None,
            1 => Extension::Env,
            2 => Extension::Cli,
            _ => return None,
        };
        let (quiet, mounts, only) = (from.byte()? != 0, from.byte()? != 0, from.byte()? != 0);
        Some(Self {
            kind,
            extension,
            quiet,
            mounts,
            only,
            main: from.text()?,
            source: from.content()?,
            code: from.content()?,
            native: from.content()?,
            wasm: from.list(|from| Some((from.content()?, from.content()?)))?,
            options: from.list(Reader::text)?,
            assets: from.list(|from| Some((from.text()?, from.content()?)))?,
            files: from.list(|from| {
                let path = from.text()?;
                let file = match from.byte()? {
                    0 => File::Content(from.content()?),
                    1 => File::Link(from.text()?),
                    2 => File::Folder,
                    _ => return None,
                };
                Some((path, file))
            })?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Application<'static> {
        Application {
            kind: Kind::Program,
            extension: Extension::Cli,
            quiet: true,
            mounts: true,
            only: true,
            main: "src/main.ts",
            source: b"",
            options: vec!["--no-warnings", ""],
            assets: vec![("a\0b", b"\0\xff\xfe"), ("empty", b"")],
            files: vec![("src/main.ts", File::Content(b"0;")), ("src/link", File::Link("src/main.ts")), ("empty", File::Folder)],
            code: b"some code of an odd length",
            native: b"machine code",
            wasm: vec![(b"a hash", b"its code")],
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let sample = sample();
        let bytes = sample.bytes();
        let back = Application::read(&bytes).unwrap();
        assert_eq!(back, sample);
        let offset = back.code.as_ptr().addr() - bytes.as_ptr().addr();
        assert!(offset.is_multiple_of(16));
    }

    /// Cut or changed anywhere, it is refused or read as something else, and never panics.
    #[test]
    fn damage_is_no_panic() {
        let bytes = sample().bytes();
        for length in 0..bytes.len() {
            let _ = Application::read(&bytes[..length]);
        }
        for at in 0..bytes.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut damaged = bytes.clone();
                damaged[at] = value;
                let _ = Application::read(&damaged);
            }
        }
        assert_eq!(Application::read(b"VELASEA1"), Err(DAMAGED));
    }
}

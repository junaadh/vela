//! Compiled functions as an object file, Mach-O or ELF, for the system linker.
//!
//! The code is what `vela-jit` gives: it runs anywhere and names nothing, so it goes in as it
//! is. The one thing the linker fills in is the addresses in the table ([vela_sys::native_table]),
//! which is how the running program finds the code again.

use object::write::{Error, MachOBuildVersion, Object, Relocation, StandardSection, Symbol, SymbolId, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind, SymbolFlags, SymbolKind, SymbolScope, macho};
use std::collections::HashSet;
use vela_sys::native_table::{ALIGNED, ENTRY, HEADER, MAGIC, VERSION};

/// The one symbol of an object that others see.
pub const TABLE: &str = "vela_native_table";

/// What an object is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    MacArm64,
    MacX86_64,
    LinuxArm64,
    LinuxX86_64,
}

impl Target {
    /// That of this program, which is what `Codegen` makes code for.
    pub fn host() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => Some(Self::MacArm64),
            ("macos", "x86_64") => Some(Self::MacX86_64),
            ("linux", "aarch64") => Some(Self::LinuxArm64),
            ("linux", "x86_64") => Some(Self::LinuxX86_64),
            _ => None,
        }
    }

    fn object(self) -> Object<'static> {
        let format = match self {
            Self::MacArm64 | Self::MacX86_64 => BinaryFormat::MachO,
            Self::LinuxArm64 | Self::LinuxX86_64 => BinaryFormat::Elf,
        };
        let architecture = match self {
            Self::MacArm64 | Self::LinuxArm64 => Architecture::Aarch64,
            Self::MacX86_64 | Self::LinuxX86_64 => Architecture::X86_64,
        };
        let mut object = Object::new(format, architecture, Endianness::Little);
        if format == BinaryFormat::MachO {
            // Without it the linker warns that the object says no platform.
            let mut version = MachOBuildVersion::default();
            version.platform = macho::PLATFORM_MACOS;
            version.minos = macho::Version::new(11, 0, 0);
            version.sdk = version.minos;
            object.set_macho_build_version(version);
            // So that `-dead_strip` drops what nothing refers to, symbol by symbol.
            object.set_subsections_via_symbols();
        } else {
            // Without it the GNU linker makes the stack executable.
            object.add_section(Vec::new(), b".note.GNU-stack".to_vec(), SectionKind::Other);
        }
        object
    }
}

/// The stamp in what `vela_jit::Archive::build` made, which does not give it by itself.
pub fn stamp_of(archive: &[u8]) -> Option<&[u8]> {
    let rest = archive.strip_prefix(b"VELAAOT1")?;
    let (len, rest) = rest.split_at_checked(4)?;
    rest.get(..u32::from_le_bytes(len.try_into().ok()?) as usize)
}

struct Function {
    symbol: String,
    key: Vec<u8>,
    code: Vec<u8>,
}

/// Puts functions into an object file.
pub struct Writer {
    target: Target,
    stamp: Vec<u8>,
    stubs: Vec<u8>,
    functions: Vec<Function>,
    keys: HashSet<Vec<u8>>,
    symbols: HashSet<String>,
}

impl Writer {
    /// `stamp`: what the code depends on beside its region ([stamp_of]). `stubs`: what
    /// `Codegen::stubs` gave.
    pub fn new(target: Target, stamp: &[u8], stubs: &[u8]) -> Self {
        Self { target, stamp: stamp.to_vec(), stubs: stubs.to_vec(), functions: Vec::new(), keys: HashSet::new(), symbols: HashSet::new() }
    }

    /// Adds the code of the region with `key`, under a symbol made of `name` and the key.
    /// `false` when one with that key is there already: the two are the same code.
    pub fn add(&mut self, name: &str, key: &[u8], code: &[u8]) -> bool {
        if !self.keys.insert(key.to_vec()) {
            return false;
        }
        let symbol = symbol(name, key);
        let mut unique = symbol.clone();
        for n in 2.. {
            if self.symbols.insert(unique.clone()) {
                break;
            }
            unique = format!("{symbol}_{n}");
        }
        self.functions.push(Function { symbol: unique, key: key.to_vec(), code: code.to_vec() });
        true
    }

    /// How many functions it has.
    pub fn len(&self) -> usize {
        self.functions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// The bytes of the object file.
    pub fn finish(self) -> Result<Vec<u8>, Error> {
        let mut object = self.target.object();
        let text = object.section_id(StandardSection::Text);
        let code = |object: &mut Object, name: &str, bytes: &[u8]| {
            let symbol = object.add_symbol(local(name, SymbolKind::Text));
            object.add_symbol_data(symbol, text, bytes, ALIGNED as u64);
            symbol
        };
        let stubs = code(&mut object, "vela_stubs", &self.stubs);
        let symbols: Vec<SymbolId> = self.functions.iter().map(|function| code(&mut object, &function.symbol, &function.code)).collect();

        let count = self.functions.len();
        let entries = (HEADER + self.stamp.len()).next_multiple_of(8);
        let mut key_at = entries + count * ENTRY;
        let total = key_at + self.functions.iter().map(|function| function.key.len()).sum::<usize>();
        let word = |n: usize| u32::try_from(n).expect("a table is far below 4 GiB").to_le_bytes();

        let mut table = Vec::with_capacity(total);
        table.extend(MAGIC);
        table.extend(VERSION.to_le_bytes());
        for n in [count, total, self.stamp.len(), self.stubs.len(), 0] {
            table.extend(word(n));
        }
        // Where the linker puts an address.
        let mut addresses = vec![(table.len(), stubs)];
        table.extend([0; 8]);
        table.extend(&self.stamp);
        table.resize(entries, 0);
        for (function, symbol) in self.functions.iter().zip(symbols) {
            addresses.push((table.len(), symbol));
            table.extend([0; 8]);
            for n in [function.code.len(), key_at, function.key.len(), 0] {
                table.extend(word(n));
            }
            key_at += function.key.len();
        }
        for function in &self.functions {
            table.extend(&function.key);
        }

        // Constant, but for what the loader writes: the addresses, moved to where the program is.
        let data = object.section_id(StandardSection::ReadOnlyDataWithRel);
        let symbol = object.add_symbol(Symbol { scope: SymbolScope::Dynamic, ..local(TABLE, SymbolKind::Data) });
        let start = object.add_symbol_data(symbol, data, &table, 8);
        let flags = RelocationFlags::Generic { kind: RelocationKind::Absolute, encoding: RelocationEncoding::Generic, size: 64 };
        for (at, symbol) in addresses {
            object.add_relocation(data, Relocation { offset: start + at as u64, symbol, addend: 0, flags })?;
        }
        object.write()
    }
}

fn local(name: &str, kind: SymbolKind) -> Symbol {
    Symbol {
        name: name.as_bytes().to_vec(),
        value: 0,
        size: 0,
        kind,
        scope: SymbolScope::Compilation,
        weak: false,
        section: SymbolSection::Undefined,
        flags: SymbolFlags::None,
    }
}

/// `vela_fn_<name>_<hash of the key>`, the same from one build to the next.
fn symbol(name: &str, key: &[u8]) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(64).collect();
    // FNV-1a, which is fixed, unlike the standard library's.
    let hash = key.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("vela_fn_{name}_{hash:016x}")
}

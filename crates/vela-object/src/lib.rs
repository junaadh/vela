//! Compiled functions as an object file, Mach-O or ELF, for the system linker.
//!
//! The code is what `vela-jit` gives: it runs anywhere and names nothing, so it goes in as it
//! is. The one thing the linker fills in is the addresses in the table ([vela_sys::native_table]),
//! which is how the running program finds the code again.

use object::write::{Error, MachOBuildVersion, Object, Relocation, StandardSection, Symbol, SymbolId, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, RelocationEncoding, RelocationFlags, RelocationKind, SectionKind, SymbolFlags, SymbolKind, SymbolScope, macho};
use std::collections::HashSet;
use vela_sys::native_table::{ALIGNED, ENTRY, HEADER, MAGIC, NAME, VERSION};

/// The one symbol of an object that others see.
pub use vela_sys::native_table::TABLE;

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

struct Function {
    symbol: String,
    found_by: [u8; NAME],
    code: Vec<u8>,
}

/// Puts functions into an object file.
pub struct Writer {
    target: Target,
    stamp: Vec<u8>,
    stubs: Vec<u8>,
    functions: Vec<Function>,
    found: HashSet<[u8; NAME]>,
    symbols: HashSet<String>,
}

impl Writer {
    /// `stamp`: what the code depends on beside its region (`vela_jit::stamp`). `stubs`: what
    /// `Codegen::stubs` gave.
    pub fn new(target: Target, stamp: &[u8], stubs: &[u8]) -> Self {
        Self { target, stamp: stamp.to_vec(), stubs: stubs.to_vec(), functions: Vec::new(), found: HashSet::new(), symbols: HashSet::new() }
    }

    /// Adds the code of the region that is found by `found_by` (`vela_jit::name_of`), under a
    /// symbol made of `name` and that. `false` when it is there already.
    pub fn add(&mut self, name: &str, found_by: [u8; NAME], code: &[u8]) -> bool {
        if !self.found.insert(found_by) {
            return false;
        }
        let symbol = symbol(name, found_by);
        let mut unique = symbol.clone();
        for n in 2.. {
            if self.symbols.insert(unique.clone()) {
                break;
            }
            unique = format!("{symbol}_{n}");
        }
        self.functions.push(Function { symbol: unique, found_by, code: code.to_vec() });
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
        let total = entries + count * ENTRY;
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
            for n in [function.code.len(), 0] {
                table.extend(word(n));
            }
            table.extend(function.found_by);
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
fn symbol(name: &str, found_by: [u8; NAME]) -> String {
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(64).collect();
    let hash = u64::from_le_bytes(std::array::from_fn(|at| found_by[at]));
    format!("vela_fn_{name}_{hash:016x}")
}

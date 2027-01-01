//! Where an application is in an executable, and how it gets there.
//!
//! A Mach-O file has a segment for it, made empty when Vela is linked. The segment is the last
//! before the link data, which moves back as it grows, and the file is signed again, so it is one
//! that `codesign` takes. The system maps it with the program. Other formats let bytes follow the
//! program: there the application comes last, then its length and a mark, and it is mapped when the
//! program starts.

/// SHA-256, which the caller has: this crate has no cryptography.
pub type Sha256 = fn(&[u8]) -> [u8; 32];

/// What the segment holds in a `vela` that is no application.
const EMPTY: [u8; 16] = *b"VELA-SEA-NOTHING";
/// The last bytes of a file with an application after the program.
const MARK: [u8; 16] = *b"\0VELA-SEA-AT-END";
const SEGMENT: &str = "__VELA";
const SECTION: &str = "__sea";
/// An application after a program starts at a multiple of this, as its contents do in it.
const ALIGNED: usize = 16;
/// Segments start at a multiple of this: the largest page of a Mac.
const PAGE: usize = 16384;

#[cfg(target_os = "macos")]
mod place {
    #[used]
    #[unsafe(link_section = "__VELA,__sea")]
    static NOTHING: [u8; 16] = super::EMPTY;

    unsafe extern "C" {
        fn getsectiondata(header: *const libc::c_void, segment: *const libc::c_char, section: *const libc::c_char, size: *mut libc::c_ulong) -> *const u8;
        fn _dyld_get_image_header(index: u32) -> *const libc::c_void;
    }

    pub fn payload() -> Option<&'static [u8]> {
        let mut size = 0;
        // SAFETY: image 0 is the main executable, which is never unloaded; the names end with 0.
        let start = unsafe {
            let header = _dyld_get_image_header(0);
            if header.is_null() {
                return None;
            }
            getsectiondata(header, c"__VELA".as_ptr(), c"__sea".as_ptr(), &mut size)
        };
        if start.is_null() {
            return None;
        }
        // SAFETY: the section is mapped, whole, for as long as the process runs, and nothing writes to it.
        let bytes = unsafe { std::slice::from_raw_parts(start, size as usize) };
        (bytes != super::EMPTY).then_some(bytes)
    }
}

#[cfg(not(target_os = "macos"))]
mod place {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    use std::os::fd::AsRawFd;

    /// This name is of the file that runs, also when another has been put in its place.
    #[cfg(target_os = "linux")]
    fn program() -> Option<File> {
        File::open("/proc/self/exe").ok()
    }

    #[cfg(not(target_os = "linux"))]
    fn program() -> Option<File> {
        File::open(std::env::current_exe().ok()?).ok()
    }

    pub fn payload() -> Option<&'static [u8]> {
        let mut program = program()?;
        let mut end = [0; 24];
        let last = program.seek(SeekFrom::End(-24)).ok()?;
        program.read_exact(&mut end).ok()?;
        let length = u64::from_le_bytes(end[..8].try_into().ok()?);
        if end[8..] != super::MARK {
            return None;
        }
        let start = last.checked_sub(length)?;
        if let Some(bytes) = mapped(&program, start, usize::try_from(length).ok()?) {
            return Some(bytes);
        }
        program.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        program.take(length).read_to_end(&mut bytes).ok()?;
        Some(bytes.leak())
    }

    /// The bytes of `program` from `start` on, of which the system reads what is used. `None` where
    /// it cannot, or where they would not be as aligned as [super::append] has them.
    fn mapped(program: &File, start: u64, length: usize) -> Option<&'static [u8]> {
        // SAFETY: it only reads a configuration value.
        let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok().filter(|&page| page > 0)?;
        let before = (start % page) as usize;
        if !start.is_multiple_of(super::ALIGNED as u64) {
            return None;
        }
        let size = length.checked_add(before)?;
        let from = libc::off_t::try_from(start - before as u64).ok()?;
        // SAFETY: a new private mapping, which replaces none.
        let memory = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ, libc::MAP_PRIVATE, program.as_raw_fd(), from) };
        if memory == libc::MAP_FAILED {
            return None;
        }
        // SAFETY: the file has these bytes, they stay mapped for as long as the process runs, and the
        // system lets nobody write to a program that is running.
        Some(unsafe { std::slice::from_raw_parts(memory.cast::<u8>().add(before), length) })
    }
}

/// The bytes of the application in this executable, if it has one.
pub fn payload() -> Option<&'static [u8]> {
    place::payload()
}

/// `executable`, a `vela`, with the application `payload` in it. `name` is what its signature calls
/// it. The error is Node's text where it has one.
pub fn attach(executable: Vec<u8>, payload: &[u8], name: &str, sha256: Sha256) -> Result<Vec<u8>, String> {
    match executable.get(..4) {
        Some([0xcf, 0xfa, 0xed, 0xfe]) => MachO { bytes: executable }.attach(payload, name, sha256),
        Some([0x7f, b'E', b'L', b'F']) => append(executable, payload, "ELF"),
        Some([b'M', b'Z', ..]) => append(executable, payload, "PE"),
        _ => Err("Executable must be a supported format: ELF, PE, or Mach-O".into()),
    }
}

fn append(mut executable: Vec<u8>, payload: &[u8], format: &str) -> Result<Vec<u8>, String> {
    if executable.ends_with(&MARK) {
        return Err(format!("the {format} executable already has an application"));
    }
    executable.resize(executable.len().next_multiple_of(ALIGNED), 0);
    executable.extend_from_slice(payload);
    executable.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    executable.extend_from_slice(&MARK);
    Ok(executable)
}

const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_DYLD_INFO: u32 = 0x22;
const LC_DYLD_INFO_ONLY: u32 = 0x8000_0022;
/// Commands that are a place in the link data and a length: split info, function starts, data in
/// code, library signatures, linker hints, exports, chained fixups.
const LINK_DATA: [u32; 7] = [0x1e, 0x26, 0x29, 0x2b, 0x2e, 0x8000_0033, 0x8000_0034];

/// A 64-bit Mach-O file, whose numbers are little-endian.
struct MachO {
    bytes: Vec<u8>,
}

/// A segment's command, and what the command says.
#[derive(Clone, Copy)]
struct Segment {
    at: usize,
    address: u64,
    offset: usize,
    size: usize,
}

const BROKEN: &str = "Failed to parse Mach-O binary";

impl MachO {
    fn u32(&self, at: usize) -> Result<u32, String> {
        let bytes = self.bytes.get(at..at + 4).ok_or(BROKEN)?;
        Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| BROKEN)?))
    }

    fn u64(&self, at: usize) -> Result<u64, String> {
        Ok(u64::from(self.u32(at)?) | u64::from(self.u32(at + 4)?) << 32)
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> Result<(), String> {
        self.bytes.get_mut(at..at + bytes.len()).ok_or(BROKEN)?.copy_from_slice(bytes);
        Ok(())
    }

    /// Adds `by` to the place in the file at `at`, unless there is none.
    fn shift(&mut self, at: usize, by: usize) -> Result<(), String> {
        let place = self.u32(at)?;
        if place == 0 {
            return Ok(());
        }
        let moved = u32::try_from(place as usize + by).map_err(|_| "the executable would be larger than 4 GB")?;
        self.put(at, &moved.to_le_bytes())
    }

    fn commands(&self) -> Result<Vec<(u32, usize)>, String> {
        let mut at = 32;
        let mut commands = Vec::new();
        for _ in 0..self.u32(16)? {
            let size = self.u32(at + 4)? as usize;
            if size < 8 {
                return Err(BROKEN.into());
            }
            commands.push((self.u32(at)?, at));
            at += size;
        }
        Ok(commands)
    }

    fn segment(&self, commands: &[(u32, usize)], name: &str) -> Result<Option<Segment>, String> {
        for &(command, at) in commands {
            if command == LC_SEGMENT_64 && named(self.bytes.get(at + 8..at + 24), name) {
                let (address, offset, size) = (self.u64(at + 24)?, self.u64(at + 40)?, self.u64(at + 48)?);
                let place = |value: u64| usize::try_from(value).map_err(|_| String::from(BROKEN));
                return Ok(Some(Segment { at, address, offset: place(offset)?, size: place(size)? }));
            }
        }
        Ok(None)
    }

    fn attach(mut self, payload: &[u8], name: &str, sha256: Sha256) -> Result<Vec<u8>, String> {
        let commands = self.commands()?;
        let own = self.segment(&commands, SEGMENT)?.ok_or("the executable is no vela that can hold an application")?;
        let link = self.segment(&commands, "__LINKEDIT")?.ok_or(BROKEN)?;
        // Its one section comes after the segment's command.
        let section = own.at + 72;
        if !named(self.bytes.get(section..section + 16), SECTION) || own.offset + own.size != link.offset {
            return Err(BROKEN.into());
        }
        let place = self.u32(section + 48)? as usize;
        if self.bytes.get(place..place + EMPTY.len()) != Some(&EMPTY) || self.u64(section + 40)? != EMPTY.len() as u64 {
            return Err(format!("Segment/section {SEGMENT}/{SECTION} already exists in the Mach-O executable"));
        }
        let size = (place - own.offset + payload.len()).next_multiple_of(PAGE).max(own.size);
        let more = size - own.size;
        self.put(section + 40, &(payload.len() as u64).to_le_bytes())?;
        self.put(own.at + 32, &(size as u64).to_le_bytes())?;
        self.put(own.at + 48, &(size as u64).to_le_bytes())?;
        // Read only, now and later.
        self.put(own.at + 56, &[1, 0, 0, 0, 1, 0, 0, 0])?;
        self.put(link.at + 24, &(link.address + more as u64).to_le_bytes())?;
        self.put(link.at + 40, &((link.offset + more) as u64).to_le_bytes())?;
        for &(command, at) in &commands {
            let places: &[usize] = match command {
                LC_SYMTAB => &[8, 16],
                LC_DYSYMTAB => &[32, 40, 48, 56, 64, 72],
                LC_DYLD_INFO | LC_DYLD_INFO_ONLY => &[8, 16, 24, 32, 40],
                LC_CODE_SIGNATURE => &[8],
                _ if LINK_DATA.contains(&command) => &[8],
                _ => &[],
            };
            for place in places {
                self.shift(at + place, more)?;
            }
        }
        let rest = self.bytes.split_off(link.offset);
        self.bytes.truncate(place);
        self.bytes.reserve(size + rest.len());
        self.bytes.extend_from_slice(payload);
        self.bytes.resize(own.offset + size, 0);
        self.bytes.extend_from_slice(&rest);
        if let Some(&(_, at)) = commands.iter().find(|(command, _)| *command == LC_CODE_SIGNATURE) {
            self.sign(at, name, sha256)?;
        }
        Ok(self.bytes)
    }

    /// Signs it ad hoc in place of the signature that command `at` is of, as the linker does: a
    /// signature that says so is one `codesign` replaces unasked.
    fn sign(&mut self, at: usize, name: &str, sha256: Sha256) -> Result<(), String> {
        /// The linker's: SHA-256 of 4 KB pages.
        const HASHED: usize = 4096;
        const ADHOC_BY_LINKER: u32 = 0x2_0002;
        /// Of a `SuperBlob` with one blob, and of a `CodeDirectory` of version 0x20400.
        const OUTER: usize = 20;
        const HEAD: usize = 88;
        let commands = self.commands()?;
        let text = self.segment(&commands, "__TEXT")?.ok_or(BROKEN)?;
        let link = self.segment(&commands, "__LINKEDIT")?.ok_or(BROKEN)?;
        let start = self.u32(at + 8)? as usize;
        let pages = start.div_ceil(HASHED);
        let hashes = HEAD + name.len() + 1;
        let length = hashes + pages * 32;
        let size = (OUTER + length).next_multiple_of(16);
        let limit = u32::try_from(start).map_err(|_| BROKEN)?;
        self.put(at + 12, &(size as u32).to_le_bytes())?;
        let linked = start + size - link.offset;
        self.put(link.at + 48, &(linked as u64).to_le_bytes())?;
        self.put(link.at + 32, &(linked.next_multiple_of(PAGE) as u64).to_le_bytes())?;
        if start > self.bytes.len() {
            return Err(BROKEN.into());
        }
        self.bytes.truncate(start);
        let mut out = Vec::with_capacity(size);
        let mut number = |value: u32| out.extend_from_slice(&value.to_be_bytes());
        // The `SuperBlob`: a code directory, 20 bytes on.
        [0xfade_0cc0, (OUTER + length) as u32, 1, 0, OUTER as u32].into_iter().for_each(&mut number);
        let directory = [0xfade_0c02, length as u32, 0x2_0400, ADHOC_BY_LINKER, hashes as u32, HEAD as u32, 0, pages as u32, limit];
        directory.into_iter().for_each(&mut number);
        // The hash's size and kind, no platform, and the page's size as a power of two.
        number(u32::from_be_bytes([32, 2, 0, HASHED.ilog2() as u8]));
        // Spare, scatter, team, spare, and the limit in 64 bits where 32 are too few.
        [0; 6].into_iter().for_each(&mut number);
        for value in [text.offset as u64, text.size as u64, /* the main program */ 1] {
            number((value >> 32) as u32);
            number(value as u32);
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        for page in self.bytes.chunks(HASHED) {
            out.extend_from_slice(&sha256(page));
        }
        out.resize(size, 0);
        self.bytes.extend_from_slice(&out);
        Ok(())
    }
}

/// Whether a name of 16 bytes, filled up with 0, is `name`.
fn named(field: Option<&[u8]>, name: &str) -> bool {
    field.is_some_and(|field| field.strip_prefix(name.as_bytes()).is_some_and(|rest| rest.iter().all(|&byte| byte == 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_formats_hold_it_at_the_end() {
        let made = attach(b"\x7fELF and more".to_vec(), b"payload", "app", |_| [0; 32]).unwrap();
        assert!(made.starts_with(b"\x7fELF and more\0\0\0payload\x07\0\0\0\0\0\0\0") && made.ends_with(&MARK));
        assert_eq!(attach(made, b"payload", "app", |_| [0; 32]).unwrap_err(), "the ELF executable already has an application");
        assert_eq!(attach(b"#!/bin/sh".to_vec(), b"", "app", |_| [0; 32]).unwrap_err(), "Executable must be a supported format: ELF, PE, or Mach-O");
        assert_eq!(attach(b"\xcf\xfa\xed\xfe".to_vec(), b"", "app", |_| [0; 32]).unwrap_err(), BROKEN);
    }

    #[test]
    fn this_program_is_no_application() {
        assert_eq!(payload(), None);
    }
}

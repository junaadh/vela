//! The table of compiled functions in an object that `vela-object` wrote and the system linker
//! put into this process, under the symbol `vela_native_table`.
//!
//! All numbers are little endian, at these places:
//!
//! - the header ([HEADER] bytes): [MAGIC], [VERSION], the count, the size of the table, the
//!   sizes of the stamp and of the stubs (each 4 bytes after the magic), 4 bytes of nothing,
//!   and the address of the stubs;
//! - the stamp, padded to 8 bytes;
//! - for each function ([ENTRY] bytes): the address of its code, the size of the code, 4 bytes
//!   of nothing, and the [NAME] bytes it is found by.

/// The symbol the table has.
pub const TABLE: &str = "vela_native_table";
pub const MAGIC: [u8; 8] = *b"VELATBL2";
pub const VERSION: u32 = 2;
pub const HEADER: usize = 40;
pub const ENTRY: usize = 32;
/// How long what a function is found by is.
pub const NAME: usize = 16;
/// At what multiples code starts.
pub const ALIGNED: usize = 16;

/// The table, with every entry looked at.
#[derive(Clone, Copy)]
pub struct Table {
    stamp: &'static [u8],
    stubs: &'static [u8],
    entries: &'static [u8],
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// The code an address and a size in the table are of.
///
/// # Safety
///
/// As [Table::at].
unsafe fn code(bytes: &[u8], at: usize, len: usize) -> Option<&'static [u8]> {
    let address = u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?) as usize;
    if address == 0 || !address.is_multiple_of(ALIGNED) || len > isize::MAX as usize {
        return None;
    }
    // SAFETY: the linker put the address of `len` bytes of code there, which stay.
    Some(unsafe { std::slice::from_raw_parts(std::ptr::with_exposed_provenance(address), len) })
}

impl Table {
    /// The table at `table`. `None` when it is of another version or does not hold together.
    ///
    /// # Safety
    ///
    /// `table` is the address of `vela_native_table` in an object that `vela-object` wrote, linked
    /// into this process, which is not unloaded after this.
    pub unsafe fn at(table: *const u8) -> Option<Self> {
        if table.is_null() || !table.addr().is_multiple_of(8) {
            return None;
        }
        // SAFETY: a table has a header.
        let header = unsafe { std::slice::from_raw_parts(table, HEADER) };
        if header[..8] != MAGIC || word(header, 8)? != VERSION as usize {
            return None;
        }
        let (count, total) = (word(header, 12)?, word(header, 16)?);
        let (stamp_len, stubs_len) = (word(header, 20)?, word(header, 24)?);
        if total < HEADER {
            return None;
        }
        // SAFETY: the header says how large the table is.
        let bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(table, total) };
        let stamp = bytes.get(HEADER..HEADER.checked_add(stamp_len)?)?;
        let start = (HEADER + stamp_len).next_multiple_of(8);
        let entries = bytes.get(start..start.checked_add(count.checked_mul(ENTRY)?)?)?;
        // SAFETY: the caller's.
        let stubs = unsafe { code(bytes, 32, stubs_len) }?;
        for entry in entries.as_chunks::<ENTRY>().0 {
            // SAFETY: the caller's.
            unsafe { Self::entry(entry) }?;
        }
        Some(Self { stamp, stubs, entries })
    }

    /// # Safety
    ///
    /// As [Table::at], and `entry` is one of its entries.
    unsafe fn entry(entry: &[u8; ENTRY]) -> Option<([u8; NAME], &'static [u8])> {
        let name = entry[16..].try_into().ok()?;
        // SAFETY: the caller's.
        Some((name, unsafe { code(entry, 0, word(entry, 8)?) }?))
    }

    /// What the maker of the object said the code depends on.
    pub fn stamp(&self) -> &'static [u8] {
        self.stamp
    }

    /// What all functions share.
    pub fn stubs(&self) -> &'static [u8] {
        self.stubs
    }

    /// Where each stub is: the blob starts with an offset for each, and the first stub
    /// follows those, after zeros.
    pub fn stub_places(&self) -> Option<Vec<*const u8>> {
        let offset = |at: usize| Some(u64::from_le_bytes(self.stubs.get(at * 8..at * 8 + 8)?.try_into().ok()?) as usize);
        let first = offset(0)?;
        (0..first / 8)
            .map_while(|at| offset(at).filter(|&to| to >= first))
            .map(|to| self.stubs.get(to..).map(<[u8]>::as_ptr))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len() / ENTRY
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Each function's name and code.
    pub fn iter(&self) -> impl Iterator<Item = ([u8; NAME], &'static [u8])> + '_ {
        // SAFETY: `at`'s caller's, and it looked at each.
        self.entries.as_chunks::<ENTRY>().0.iter().filter_map(|entry| unsafe { Self::entry(entry) })
    }
}

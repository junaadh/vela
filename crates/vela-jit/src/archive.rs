//! Code made ahead of time, by the region it is of.

use crate::{Codegen, Processor};
use std::collections::{HashMap, HashSet};
use vela_vm::tier::{Region, bits, layout, layout_of_calls};

const MAGIC: &[u8; 8] = b"VELAAOT1";

/// What the code depends on beside its region: the processor, the system, and how values and
/// steps look (the version covers what the steps mean).
fn stamp() -> String {
    let values = [bits::INT_TOP, bits::NUM_MAX, bits::UNDEFINED, bits::NULL, bits::FALSE, bits::UNINIT, bits::CELL_TOP, bits::OBJECT_TOP, bits::HOLE];
    format!("{} {} {} {values:x?} {:?} {:?}", env!("CARGO_PKG_VERSION"), std::env::consts::ARCH, std::env::consts::OS, layout::ALL, layout_of_calls::ALL)
}

/// The code of a program's loops.
#[derive(Default)]
pub struct Archive {
    code: HashMap<&'static [u8], &'static [u8]>,
}

impl Archive {
    /// The archive of `regions`, for [Archive::read], and how many it has: those that are the
    /// same are one, and those there is no code for are left out.
    /// `None` on an architecture there is no code for.
    pub fn build<'a>(regions: impl IntoIterator<Item = &'a Region>) -> Option<(Vec<u8>, usize)> {
        let mut codegen = Codegen::new(Processor::Any)?;
        let mut seen = HashSet::new();
        let mut made = 0;
        let mut out = MAGIC.to_vec();
        let part = |out: &mut Vec<u8>, bytes: &[u8]| {
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
        };
        part(&mut out, stamp().as_bytes());
        // The key of no region.
        part(&mut out, &[]);
        part(&mut out, &codegen.stubs()?);
        for region in regions {
            let key = region.key();
            if !seen.contains(&key)
                && let Some(code) = codegen.compile(region, None)
            {
                part(&mut out, &key);
                part(&mut out, &code);
                made += 1;
            }
            seen.insert(key);
        }
        Some((out, made))
    }

    /// What [Archive::build] made. `None` for bytes that are no archive, or one for another
    /// Vela, processor or system: the program then runs without it.
    ///
    /// # Safety
    ///
    /// `bytes` are what `build` gave, unchanged: they hold code that is run as it is.
    pub unsafe fn read(bytes: &'static [u8]) -> Option<Self> {
        let mut rest = bytes.strip_prefix(MAGIC)?;
        let mut part = || {
            let (len, after) = rest.split_at_checked(4)?;
            let (part, after) = after.split_at_checked(u32::from_le_bytes(len.try_into().ok()?) as usize)?;
            rest = after;
            Some(part)
        };
        if part()? != stamp().as_bytes() {
            return None;
        }
        let mut code = HashMap::new();
        while let Some(key) = part() {
            code.insert(key, part()?);
        }
        rest.is_empty().then_some(Self { code })
    }

    /// How many loops and functions it has.
    pub fn len(&self) -> usize {
        self.code.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What functions share.
    pub(crate) fn stubs(&self) -> Option<&'static [u8]> {
        self.code.get(&[][..]).copied()
    }

    pub(crate) fn get(&self, region: &Region) -> Option<&'static [u8]> {
        self.code.get(&*region.key()).copied()
    }
}

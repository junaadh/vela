//! The functions of a C library, and calls of them. The machine code of a call is by the way its
//! signature says: an archive has it, or `foreign` makes it.

use crate::Archive;
#[cfg(feature = "compile")]
use crate::foreign::make;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use vela_ir::ffi::{Signature, Type};
use vela_sys::executable::Executable;
use vela_sys::library::{Library, in_process};
use vela_vm::{Quick, QuickCode};

/// The C function, and its arguments: a word each, a number in the low bits. It gives the result as
/// a word, integers with their sign and floating point in its bits.
type Thunk = unsafe extern "C" fn(*const c_void, *const u64) -> u64;

/// All that the code of a call depends on: the types of the parameters, then that of the result.
/// Those that C passes as a word of 64 bits, and that only the body converts, are one.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Way(pub(crate) Vec<u8>);

impl Way {
    pub(crate) fn of(signature: &Signature) -> Self {
        let types = signature.parameters.iter().map(|parameter| &parameter.of).chain([&signature.result]);
        let byte = |of: &Type| match of {
            Type::Void => 0,
            Type::Bool => 1,
            Type::I8 => 2,
            Type::U8 => 3,
            Type::I16 => 4,
            Type::U16 => 5,
            Type::I32 => 6,
            Type::U32 => 7,
            Type::F32 => 8,
            Type::F64 => 9,
            Type::Isize => 10,
            Type::Usize => 11,
            Type::I64 | Type::U64 | Type::Text { .. } | Type::View { .. } | Type::Pointer { .. } => 12,
        };
        Self(types.map(byte).collect())
    }
}

/// Where the code of a way can run.
#[derive(Clone, Copy)]
pub(crate) struct Code {
    /// A [Thunk].
    pub(crate) thunk: *const u8,
    /// A [QuickCode], for a signature of numbers and booleans alone.
    pub(crate) quick: Option<*const u8>,
}

/// Without a compiler there is only what an archive has.
#[cfg(not(feature = "compile"))]
fn make(missing: &[(&Way, &Signature)], _codes: &mut HashMap<Way, Code>) -> Result<Executable, String> {
    let names: Vec<&str> = missing.iter().map(|(_, signature)| signature.name.as_str()).collect();
    Err(format!("{} cannot be called: the machine code for it was not made when this executable was built", names.join(", ")))
}

struct Function {
    address: NonNull<c_void>,
    thunk: Thunk,
    quick: Option<QuickCode>,
    parameters: usize,
}

/// The functions of a C library, to call.
pub struct Functions {
    functions: Box<[Function]>,
    /// Keeps the code where it is.
    _code: Vec<Arc<Executable>>,
}

impl Functions {
    /// Those of `signatures` in the library at `path`, in order, called with the code that `archive`
    /// has for them. The error is a text for the program.
    ///
    /// # Safety
    ///
    /// Each function in the library has the type its signature says, and the library may be loaded.
    pub unsafe fn load(path: &str, signatures: &[Signature], archive: Option<&Archive>) -> Result<Self, String> {
        // SAFETY: the caller's.
        let library = unsafe { Library::open(path) }?;
        // SAFETY: the caller's.
        unsafe { Self::found(path, signatures, archive, |name| library.symbol(name)) }
    }

    /// Those of `signatures` that were linked into this executable.
    ///
    /// # Safety
    ///
    /// Each function has the type its signature says.
    pub unsafe fn linked(signatures: &[Signature], archive: Option<&Archive>) -> Result<Self, String> {
        // SAFETY: the caller's.
        unsafe { Self::found("the executable", signatures, archive, in_process) }
    }

    /// # Safety
    ///
    /// What `symbol` gives for a signature's name is a function of that type.
    unsafe fn found(place: &str, signatures: &[Signature], archive: Option<&Archive>, symbol: impl Fn(&str) -> Option<NonNull<c_void>>) -> Result<Self, String> {
        let mut found = Vec::with_capacity(signatures.len());
        for signature in signatures {
            let address = symbol(&signature.name).ok_or_else(|| format!("{place} has no function {}", signature.name))?;
            found.push((address, Way::of(signature), signature.parameters.len()));
        }
        // Those that are called the same way share their code.
        let mut codes: HashMap<Way, Code> = HashMap::new();
        let mut missing: Vec<(&Way, &Signature)> = Vec::new();
        let mut kept = Vec::new();
        for ((_, way, _), signature) in found.iter().zip(signatures) {
            if codes.contains_key(way) || missing.iter().any(|(other, _)| *other == way) {
                continue;
            }
            if let Some((code, memory)) = archive.and_then(|archive| archive.call(way)) {
                codes.insert(way.clone(), code);
                kept.extend(memory);
            } else {
                missing.push((way, signature));
            }
        }
        if !missing.is_empty() {
            kept.push(Arc::new(make(&missing, &mut codes)?));
        }
        let functions = found
            .iter()
            .map(|(address, way, parameters)| {
                let Code { thunk, quick } = codes[way];
                // SAFETY: `Codegen` made functions of these types for this way, now or for the archive,
                // which are at these places for as long as `_code` is kept, or the executable runs.
                unsafe {
                    Function {
                        address: *address,
                        thunk: std::mem::transmute::<*const u8, Thunk>(thunk),
                        quick: quick.map(|quick| std::mem::transmute::<*const u8, QuickCode>(quick)),
                        parameters: *parameters,
                    }
                }
            })
            .collect();
        Ok(Self { functions, _code: kept })
    }

    /// What does a call of function `at` with numbers and booleans alone, if its signature has no more.
    ///
    /// # Safety
    ///
    /// `self` is kept for as long as that is used, and the function does not call JavaScript.
    pub unsafe fn quick(&self, at: usize) -> Option<Quick> {
        let function = &self.functions[at];
        // SAFETY: `foreign_quick` wrote it as asked; the rest is the caller's.
        function.quick.map(|code| unsafe { Quick::new(code, function.address.as_ptr()) })
    }

    /// Calls function `at`, with a word for each parameter.
    ///
    /// # Safety
    ///
    /// The words are what C takes for the parameters' types: a pointer among them is good for what the
    /// function does with it.
    ///
    /// # Panics
    ///
    /// With fewer words than there are parameters.
    pub unsafe fn call(&self, at: usize, words: &[u64]) -> u64 {
        let function = &self.functions[at];
        assert!(words.len() >= function.parameters, "an argument is missing");
        // SAFETY: the thunk is for this function's signature and reads that many words; the rest is the caller's.
        unsafe { (function.thunk)(function.address.as_ptr(), words.as_ptr()) }
    }
}

#[cfg(all(test, feature = "compile"))]
mod tests {
    use super::*;
    use vela_ir::ffi::Parameter;

    #[test]
    fn an_archive_has_the_code_for_the_calls_it_was_made_with() {
        let signature = |name: &str, of: Type| Signature { name: name.into(), parameters: vec![Parameter { name: "value".into(), of: of.clone() }], result: of, line: 1 };
        let signatures = [signature("abs", Type::I32)];
        let (bytes, count) = Archive::build_with([], &[], &signatures).expect("there is code for this processor");
        // SAFETY: `build_with` made it.
        let archive = unsafe { Archive::read(bytes.leak()) }.expect("it is of this build");
        assert_eq!(count, 0);
        assert!(archive.call(&Way::of(&signatures[0])).is_some());
        assert!(archive.call(&Way::of(&signature("fabs", Type::F64))).is_none());
        // SAFETY: C's `abs` is of that type.
        let functions = unsafe { Functions::linked(&signatures, Some(&archive)) }.expect("abs is linked in");
        // SAFETY: a word for the integer, which is all it takes.
        assert_eq!(unsafe { functions.call(0, &[-7_i64 as u64]) }, 7);
    }
}

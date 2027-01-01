//! Calls of C functions: for each signature a small function that takes its arguments from memory and
//! passes them as the system's C compiler would.

use crate::{ALIGNED, Codegen, Processor};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F32, F64, I8, I16, I32, I64};
use cranelift_codegen::ir::{AbiParam, Block, InstBuilder, MemFlagsData, Signature as Convention, TrapCode, Type as Machine, Value};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::FunctionBuilder;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use vela_ir::ffi::{Signature, Type};
use vela_sys::executable::Executable;
use vela_sys::library::{Library, in_process};
use vela_vm::Quick;
use vela_vm::tier::bits;

/// The C function, and its arguments: a word each, a number in the low bits. It gives the result as
/// a word, integers with their sign and floating point in its bits.
type Thunk = unsafe extern "C" fn(*const c_void, *const u64) -> u64;

/// How C passes it. Integers narrower than a register are extended by who gives them on Apple's
/// systems, and by who takes them elsewhere.
fn passed(of: &Type) -> Option<AbiParam> {
    Some(match of {
        Type::Void => return None,
        Type::Bool | Type::U8 => AbiParam::new(I8).uext(),
        Type::I8 => AbiParam::new(I8).sext(),
        Type::I16 => AbiParam::new(I16).sext(),
        Type::U16 => AbiParam::new(I16).uext(),
        Type::I32 => AbiParam::new(I32).sext(),
        Type::U32 => AbiParam::new(I32).uext(),
        Type::F32 => AbiParam::new(F32),
        Type::F64 => AbiParam::new(F64),
        Type::I64 | Type::U64 | Type::Isize | Type::Usize | Type::Text { .. } | Type::View { .. } | Type::Pointer { .. } => AbiParam::new(I64),
    })
}

fn is_signed(of: &Type) -> bool {
    matches!(of, Type::I8 | Type::I16 | Type::I32)
}

/// How C calls a function of this signature.
fn convention(signature: &Signature, convention: CallConv) -> Convention {
    let mut callee = Convention::new(convention);
    callee.params.extend(signature.parameters.iter().filter_map(|parameter| passed(&parameter.of)));
    callee.returns.extend(passed(&signature.result));
    callee
}

/// Goes on where `holds` is true, and to `leave` where not.
fn go_on_if(b: &mut FunctionBuilder<'_>, holds: Value, leave: Block) {
    let on = b.create_block();
    b.ins().brif(holds, on, &[], leave, &[]);
    b.switch_to_block(on);
}

/// The argument whose bits are `value`, as C gets it; it goes to `leave` with one that only the body can
/// tell. `None` for a type that the body alone does.
fn taken(b: &mut FunctionBuilder<'_>, of: &Type, value: Value, leave: Block) -> Option<Value> {
    let (least, most, machine) = match of {
        Type::Bool => {
            let one = b.ins().iadd_imm_s(value, (bits::FALSE as i64).wrapping_neg());
            let is = b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, one, 1);
            go_on_if(b, is, leave);
            return Some(b.ins().ireduce(I8, one));
        }
        Type::F32 | Type::F64 => {
            let (int, other, done) = (b.create_block(), b.create_block(), b.create_block());
            let number = b.append_block_param(done, F64);
            let top = b.ins().ushr_imm_u(value, bits::INT_SHIFT);
            let is_int = b.ins().icmp_imm_u(IntCC::Equal, top, bits::INT_TOP as i64);
            b.ins().brif(is_int, int, &[], other, &[]);
            b.switch_to_block(int);
            let low = b.ins().ireduce(I32, value);
            let whole = b.ins().fcvt_from_sint(F64, low);
            b.ins().jump(done, &[whole.into()]);
            b.switch_to_block(other);
            let limit = b.ins().iconst(I64, bits::NUM_MAX as i64);
            let is_number = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, value, limit);
            go_on_if(b, is_number, leave);
            let own = b.ins().bitcast(F64, MemFlagsData::new(), value);
            b.ins().jump(done, &[own.into()]);
            b.switch_to_block(done);
            return Some(if matches!(of, Type::F32) { b.ins().fdemote(F32, number) } else { number });
        }
        Type::I8 => (i8::MIN.into(), i8::MAX.into(), I8),
        Type::U8 => (0, u8::MAX.into(), I8),
        Type::I16 => (i16::MIN.into(), i16::MAX.into(), I16),
        Type::U16 => (0, u16::MAX.into(), I16),
        Type::I32 => (i32::MIN.into(), i32::MAX.into(), I32),
        Type::U32 => (0, i32::MAX.into(), I32),
        Type::Isize => (i32::MIN.into(), i32::MAX.into(), I64),
        Type::Usize => (0, i32::MAX.into(), I64),
        _ => return None,
    };
    // A number in its other form may be whole too: the body does it.
    let top = b.ins().ushr_imm_u(value, bits::INT_SHIFT);
    let is_int = b.ins().icmp_imm_u(IntCC::Equal, top, bits::INT_TOP as i64);
    go_on_if(b, is_int, leave);
    let low = b.ins().ireduce(I32, value);
    let whole = b.ins().sextend(I64, low);
    if (least, most) != (i64::from(i32::MIN), i64::from(i32::MAX)) {
        // One comparison for both ends: less than the least is a large number.
        let above = b.ins().iadd_imm_s(whole, -least);
        let fits = b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, above, most - least);
        go_on_if(b, fits, leave);
    }
    Some(if machine == I64 { whole } else { b.ins().ireduce(machine, whole) })
}

/// The bits of the number `whole`, of 64 bits, which a float has exactly.
fn whole_bits(b: &mut FunctionBuilder<'_>, whole: Value) -> Value {
    let low = b.ins().ireduce(I32, whole);
    let back = b.ins().sextend(I64, low);
    let is_small = b.ins().icmp(IntCC::Equal, back, whole);
    let low = b.ins().uextend(I64, low);
    let top = b.ins().iconst(I64, (bits::INT_TOP << bits::INT_SHIFT) as i64);
    let int = b.ins().bor(low, top);
    let float = b.ins().fcvt_from_sint(F64, whole);
    let float = b.ins().bitcast(I64, MemFlagsData::new(), float);
    b.ins().select(is_small, int, float)
}

/// The bits of what C gave.
fn given(b: &mut FunctionBuilder<'_>, of: &Type, value: Option<Value>) -> Option<Value> {
    let Some(value) = value else { return Some(b.ins().iconst(I64, bits::UNDEFINED as i64)) };
    Some(match of {
        Type::Bool => {
            let one = b.ins().uextend(I64, value);
            b.ins().iadd_imm_s(one, bits::FALSE as i64)
        }
        Type::I8 | Type::I16 | Type::I32 => {
            let whole = b.ins().sextend(I64, value);
            whole_bits(b, whole)
        }
        Type::U8 | Type::U16 | Type::U32 => {
            let whole = b.ins().uextend(I64, value);
            whole_bits(b, whole)
        }
        Type::Isize | Type::Usize => {
            const SAFE: i64 = (1 << 53) - 1;
            let least = if matches!(of, Type::Isize) { -SAFE } else { 0 };
            let above = b.ins().iadd_imm_s(value, -least);
            let fits = b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, above, SAFE - least);
            let bits = whole_bits(b, value);
            let not = b.ins().iconst(I64, Quick::TOO_LARGE as i64);
            b.ins().select(fits, bits, not)
        }
        Type::F32 | Type::F64 => {
            let number = if matches!(of, Type::F32) { b.ins().fpromote(F64, value) } else { value };
            let own = b.ins().bitcast(I64, MemFlagsData::new(), number);
            // The interpreter is faster with the integer form. By bits: `-0` has none.
            let low = b.ins().fcvt_to_sint_sat(I32, number);
            let back = b.ins().fcvt_from_sint(F64, low);
            let back = b.ins().bitcast(I64, MemFlagsData::new(), back);
            let is_int = b.ins().icmp(IntCC::Equal, back, own);
            let low = b.ins().uextend(I64, low);
            let top = b.ins().iconst(I64, (bits::INT_TOP << bits::INT_SHIFT) as i64);
            let int = b.ins().bor(low, top);
            // C may give any NaN, and some have the bits of other values.
            let is_number = b.ins().fcmp(FloatCC::Equal, number, number);
            let nan = b.ins().iconst(I64, f64::NAN.to_bits() as i64);
            let float = b.ins().select(is_number, own, nan);
            b.ins().select(is_int, int, float)
        }
        _ => return None,
    })
}

impl Codegen {
    /// The code that does a call from JavaScript with numbers and booleans, as [vela_vm::QuickCode] says:
    /// its first argument is the C function. `None` when the signature has other types.
    pub fn foreign_quick(&mut self, signature: &Signature) -> Option<Vec<u8>> {
        self.context.clear();
        let system = self.isa.default_call_conv();
        let func = &mut self.context.func;
        func.signature = Convention::new(system);
        func.signature.params.extend([AbiParam::new(I64); 3]);
        func.signature.returns.push(AbiParam::new(I64));
        let mut b = FunctionBuilder::new(func, &mut self.builder);
        let (entry, leave) = (b.create_block(), b.create_block());
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let &[target, values, count] = b.block_params(entry) else { return None };
        let all_there = b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, count, signature.parameters.len() as i64);
        go_on_if(&mut b, all_there, leave);
        let args: Option<Vec<Value>> = signature
            .parameters
            .iter()
            .enumerate()
            .map(|(at, parameter)| {
                let value = b.ins().load(I64, MemFlagsData::trusted(), values, (at * 8) as i32);
                taken(&mut b, &parameter.of, value, leave)
            })
            .collect();
        let result = args.and_then(|args| {
            let callee = b.import_signature(convention(signature, system));
            let call = b.ins().call_indirect(callee, target, &args);
            let result = b.inst_results(call).first().copied();
            given(&mut b, &signature.result, result)
        });
        if let Some(result) = result {
            b.ins().return_(&[result]);
        } else {
            b.ins().trap(TrapCode::unwrap_user(1));
        }
        b.switch_to_block(leave);
        let not = b.ins().iconst(I64, Quick::NOT as i64);
        b.ins().return_(&[not]);
        b.seal_all_blocks();
        b.finalize(self.isa.frontend_config());
        // It was finished for the builder to be used again.
        result.and_then(|_| self.bytes())
    }

    /// The code that calls a C function with this signature, whose name is no part of it: a function
    /// `uint64_t (const void *function, const uint64_t *arguments)` that runs anywhere in memory.
    pub fn foreign(&mut self, signature: &Signature) -> Option<Vec<u8>> {
        self.context.clear();
        let system = self.isa.default_call_conv();
        let callee = convention(signature, system);
        let func = &mut self.context.func;
        func.signature = Convention::new(system);
        func.signature.params.extend([AbiParam::new(I64); 2]);
        func.signature.returns.push(AbiParam::new(I64));
        let mut b = FunctionBuilder::new(func, &mut self.builder);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let &[target, words] = b.block_params(entry) else { return None };
        let types: Vec<Machine> = callee.params.iter().map(|param| param.value_type).collect();
        let args: Vec<_> = types
            .into_iter()
            .enumerate()
            // Its low bytes are the first: all systems there is code for are little-endian.
            .map(|(at, of)| b.ins().load(of, MemFlagsData::trusted(), words, (at * 8) as i32))
            .collect();
        let callee = b.import_signature(callee);
        let call = b.ins().call_indirect(callee, target, &args);
        let result = match b.inst_results(call).first().copied() {
            None => b.ins().iconst(I64, 0),
            Some(value) => match b.func.dfg.value_type(value) {
                I64 => value,
                F64 => b.ins().bitcast(I64, MemFlagsData::new(), value),
                F32 => {
                    let bits = b.ins().bitcast(I32, MemFlagsData::new(), value);
                    b.ins().uextend(I64, bits)
                }
                _ if is_signed(&signature.result) => b.ins().sextend(I64, value),
                _ => b.ins().uextend(I64, value),
            },
        };
        b.ins().return_(&[result]);
        b.seal_all_blocks();
        b.finalize(self.isa.frontend_config());
        self.bytes()
    }
}

struct Function {
    address: NonNull<c_void>,
    thunk: Thunk,
    quick: Option<vela_vm::QuickCode>,
    parameters: usize,
}

/// The functions of a C library, to call.
pub struct Functions {
    functions: Box<[Function]>,
    _code: Option<Executable>,
}

impl Functions {
    /// Those of `signatures` in the library at `path`, in order. The error is a text for the program.
    ///
    /// # Safety
    ///
    /// Each function in the library has the type its signature says, and the library may be loaded.
    pub unsafe fn load(path: &str, signatures: &[Signature]) -> Result<Self, String> {
        // SAFETY: the caller's.
        let library = unsafe { Library::open(path) }?;
        // SAFETY: the caller's.
        unsafe { Self::found(path, signatures, |name| library.symbol(name)) }
    }

    /// Those of `signatures` that were linked into this executable.
    ///
    /// # Safety
    ///
    /// Each function has the type its signature says.
    pub unsafe fn linked(signatures: &[Signature]) -> Result<Self, String> {
        // SAFETY: the caller's.
        unsafe { Self::found("the executable", signatures, in_process) }
    }

    /// # Safety
    ///
    /// What `symbol` gives for a signature's name is a function of that type.
    unsafe fn found(place: &str, signatures: &[Signature], symbol: impl Fn(&str) -> Option<NonNull<c_void>>) -> Result<Self, String> {
        let mut codegen = Codegen::new(Processor::This).ok_or("C functions cannot be called on this processor")?;
        let mut code = Vec::new();
        let mut add = |bytes: Vec<u8>| {
            code.resize(code.len().next_multiple_of(ALIGNED), 0);
            code.extend(&bytes);
            code.len() - bytes.len()
        };
        // Those that are called the same way share their code.
        let mut starts = HashMap::new();
        let mut found = Vec::with_capacity(signatures.len());
        for signature in signatures {
            let address = symbol(&signature.name).ok_or_else(|| format!("{place} has no function {}", signature.name))?;
            let way = (signature.parameters.iter().map(|parameter| &parameter.of).collect::<Vec<_>>(), &signature.result);
            let places = match starts.get(&way) {
                Some(&places) => places,
                None => {
                    let thunk = codegen.foreign(signature).ok_or_else(|| format!("{} cannot be called", signature.name))?;
                    let places = (add(thunk), codegen.foreign_quick(signature).map(&mut add));
                    starts.insert(way, places);
                    places
                }
            };
            found.push((address, places, signature.parameters.len()));
        }
        if found.is_empty() {
            return Ok(Self { functions: Box::default(), _code: None });
        }
        let code = Executable::new(&code).map_err(|error| format!("no memory for code: {error}"))?;
        let functions = found
            .into_iter()
            // SAFETY: `foreign` and `foreign_quick` made functions of these types, which are at these
            // places for as long as `_code` is kept.
            .map(|(address, (thunk, quick), parameters)| unsafe {
                Function {
                    address,
                    thunk: std::mem::transmute::<*const u8, Thunk>(code.as_ptr().add(thunk)),
                    quick: quick.map(|quick| std::mem::transmute::<*const u8, vela_vm::QuickCode>(code.as_ptr().add(quick))),
                    parameters,
                }
            })
            .collect();
        Ok(Self { functions, _code: Some(code) })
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

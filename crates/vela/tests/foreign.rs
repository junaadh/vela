//! C functions called from JavaScript through `vela:foreign`: what C gets and gives for each type, and
//! what is refused. The library is made with the system's C compiler.
#![cfg(all(feature = "ffi", feature = "cli", any(target_os = "macos", target_os = "linux")))]

use std::path::Path;
use std::process::Command;
use vela_ir::ffi::{Element, Parameter, Signature, Type};

const C: &str = r#"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int32_t add(int32_t a, int32_t b) { return (int32_t)((uint32_t)a + (uint32_t)b); }
double half(double x) { return x / 2; }
float third(float x) { return x / 3; }
bool not_(bool x) { return !x; }
int8_t i8_(int8_t x) { return x; }
uint8_t u8_(uint8_t x) { return x; }
int16_t i16_(int16_t x) { return x; }
uint16_t u16_(uint16_t x) { return x; }
uint32_t u32_(uint32_t x) { return x; }
int64_t i64_(int64_t x) { return x; }
uint64_t u64_(uint64_t x) { return x; }
ptrdiff_t isize_(ptrdiff_t x) { return x; }
size_t usize_(size_t x) { return x; }
size_t huge(void) { return SIZE_MAX; }
// Its bits are those of a value that is no number.
double odd_nan(void) { union { uint64_t bits; double number; } odd = { 0xFFFFFFFFFFFFFFFF }; return odd.number; }
static int32_t calls = 0;
size_t counted(size_t x) { calls++; return x * 2; }
int32_t count(void) { return calls; }
// More than any system passes in registers, of all sizes.
const char *mixed(int8_t a, double b, uint16_t c, float d, int64_t e, bool f, uint8_t g, int32_t h, double i, int16_t j,
  uint8_t k, float l, uint64_t m, double n, double o, double p, float q, int8_t r, double s, uint16_t t) {
  static char out[400];
  snprintf(out, sizeof out, "%d %g %u %g %lld %d %u %d %g %d %u %g %llu %g %g %g %g %d %g %u", a, b, c, d, (long long)e, f, g, h, i, j,
    k, l, (unsigned long long)m, n, o, p, q, r, s, t);
  return out;
}
float sum(const float *values, size_t count) { float all = 0; for (size_t i = 0; i < count; i++) all += values[i]; return all; }
void twice(int32_t *values, size_t count) { for (size_t i = 0; i < count; i++) values[i] *= 2; }
bool is_null(const uint8_t *bytes) { return bytes == NULL; }
size_t bytes(const char *text) { return text == NULL ? 1000 : strlen(text); }
const char *same(const char *text) { return text; }
const char *nothing(void) { return NULL; }
typedef struct Counter { int32_t count; } Counter;
Counter *counter_new(int32_t from) { if (from < 0) return NULL; Counter *made = malloc(sizeof *made); made->count = from; return made; }
int32_t counter_next(Counter *counter) { return counter->count++; }
void counter_free(Counter *counter) { free(counter); }
"#;

fn signature(name: &str, parameters: &[(&str, Type)], result: Type) -> Signature {
    let parameters = parameters.iter().map(|(name, of)| Parameter { name: (*name).into(), of: of.clone() }).collect();
    Signature { name: name.into(), parameters, result, line: 1 }
}

fn signatures() -> Vec<Signature> {
    use Type::*;
    let counter = |nullable| Pointer { to: "Counter".into(), nullable };
    let view = |element| View { element, nullable: false };
    let text = Text { nullable: false };
    let mixed = [I8, F64, U16, F32, I64, Bool, U8, I32, F64, I16, U8, F32, U64, F64, F64, F64, F32, I8, F64, U16];
    let mixed: Vec<_> = mixed.into_iter().map(|of| ("x", of)).collect();
    vec![
        signature("add", &[("a", I32), ("b", I32)], I32),
        signature("half", &[("x", F64)], F64),
        signature("third", &[("x", F32)], F32),
        signature("not_", &[("x", Bool)], Bool),
        signature("i8_", &[("x", I8)], I8),
        signature("u8_", &[("x", U8)], U8),
        signature("i16_", &[("x", I16)], I16),
        signature("u16_", &[("x", U16)], U16),
        signature("u32_", &[("x", U32)], U32),
        signature("i64_", &[("x", I64)], I64),
        signature("u64_", &[("x", U64)], U64),
        signature("isize_", &[("x", Isize)], Isize),
        signature("usize_", &[("x", Usize)], Usize),
        signature("huge", &[], Usize),
        signature("odd_nan", &[], F64),
        signature("counted", &[("x", Usize)], Usize),
        signature("count", &[], I32),
        signature("mixed", &mixed, text.clone()),
        signature("sum", &[("values", view(Element::F32)), ("count", Usize)], F32),
        signature("twice", &[("values", view(Element::I32)), ("count", Usize)], Void),
        signature("is_null", &[("bytes", View { element: Element::U8, nullable: true })], Bool),
        signature("bytes", &[("text", Text { nullable: true })], Usize),
        signature("same", &[("text", text.clone())], text.clone()),
        signature("nothing", &[], text),
        signature("counter_new", &[("from", I32)], counter(true)),
        signature("counter_next", &[("counter", counter(false))], I32),
        signature("counter_free", &[("counter", counter(false))], Void),
    ]
}

/// What `program` prints, with the library's functions as `c`, and `refused` for what an error says.
fn prints(program: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let library = library(dir.path());
    let json = serde_json::to_string(&signatures()).unwrap();
    let program = format!(
        "import {{ load }} from 'vela:foreign';
const path = {library:?}, signatures = {json:?};
const c = load(path, signatures);
const refused = (call) => {{ try {{ console.log('gave', call()); }} catch (error) {{ console.log(error.name + ': ' + error.message); }} }};
{program}"
    );
    std::fs::write(dir.path().join("main.mjs"), program).unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_vela")).arg("main.mjs").current_dir(dir.path()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stderr), "");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), expected);
}

fn library(folder: &Path) -> String {
    std::fs::write(folder.join("lib.c"), C).unwrap();
    let library = folder.join("lib.so");
    let made = Command::new("cc").args(["-shared", "-fPIC", "-O1", "-o"]).arg(&library).arg(folder.join("lib.c")).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    library.to_str().unwrap().into()
}

#[test]
fn numbers_go_both_ways_whole() {
    prints(
        "console.log(c.add(2, 3), c.add(2147483647, 1), c.half(5), c.third(1) === Math.fround(1 / 3), c.not_(false), c.not_(true));
console.log(c.i8_(-128), c.i8_(127), c.u8_(255), c.i16_(-32768), c.u16_(65535), c.u32_(4294967295));
console.log(c.i64_(-(2n ** 63n)), c.u64_(2n ** 64n - 1n), c.isize_(-9007199254740991), c.usize_(9007199254740991));
console.log(c.half(NaN), c.half(-0), c.half(Infinity), c.add.name, c.add.length, c.add(1, 2, 3));",
        "5 -2147483648 2.5 true true false
-128 127 255 -32768 65535 4294967295
-9223372036854775808n 18446744073709551615n -9007199254740991 9007199254740991
NaN -0 Infinity add 2 3
",
    );
}

/// A call that machine code does and one that it leaves to the checks give the same, and neither calls
/// C twice.
#[test]
fn the_quick_way_and_the_checked_one_agree() {
    prints(
        "// Whole, and not in the form of an integer.
const float = (n) => new Float64Array([n])[0];
const same = (f, values) => values.every((n) => Object.is(f(n), n) && Object.is(f(float(n)), n));
console.log(same(c.i8_, [-128, -1, 0, 127]), same(c.u8_, [0, 255]), same(c.i16_, [-32768, 32767]), same(c.u16_, [0, 65535]));
console.log(same(c.u32_, [0, 2147483647, 2147483648, 4294967295]), same(c.usize_, [0, 4294967296, 9007199254740991]), same(c.isize_, [-2147483649, -1]));
console.log(c.i8_(-0), c.half(4), c.half(float(4)), c.third(-0), c.odd_nan(), typeof c.odd_nan(), c.odd_nan() === c.odd_nan());
for (const [f, n] of [[c.i8_, 128], [c.i8_, -129], [c.u8_, 256], [c.i16_, 32768], [c.u16_, -1], [c.u32_, -1], [c.usize_, -1], [c.usize_, NaN], [c.add, 0.5]]) refused(() => f(n, n));
refused(() => c.counted(2 ** 52));
console.log(c.count(), c.counted(5), c.count());
for (const value of [undefined, null, true, '1', 1n, {}, [], () => 1]) refused(() => c.half(value));
class Extra { add = c.add; static add = c.add; }
console.log(new Extra().add(1, 2), Extra.add(3, 4), c.add.call(null, 5, 6), c.add(...[7, 8]), Reflect.apply(c.add, 1, [9, 10]), [1, 2].map((n) => c.half(n)));",
        "true true true true
true true true
0 2 2 -0 NaN number false
RangeError: The \"x\" argument must be an integer >= -128 and <= 127. Received 128
RangeError: The \"x\" argument must be an integer >= -128 and <= 127. Received -129
RangeError: The \"x\" argument must be an integer >= 0 and <= 255. Received 256
RangeError: The \"x\" argument must be an integer >= -32768 and <= 32767. Received 32768
RangeError: The \"x\" argument must be an integer >= 0 and <= 65535. Received -1
RangeError: The \"x\" argument must be an integer >= 0 and <= 4294967295. Received -1
RangeError: The \"x\" argument must be an integer >= 0 and <= 9007199254740991. Received -1
RangeError: The \"x\" argument must be an integer >= 0 and <= 9007199254740991. Received NaN
RangeError: The \"a\" argument must be an integer >= -2147483648 and <= 2147483647. Received 0.5
RangeError: the result is past Number.MAX_SAFE_INTEGER
1 10 2
TypeError: The \"x\" argument must be of type number. Received undefined
TypeError: The \"x\" argument must be of type number. Received null
TypeError: The \"x\" argument must be of type number. Received type boolean (true)
TypeError: The \"x\" argument must be of type number. Received type string ('1')
TypeError: The \"x\" argument must be of type number. Received type bigint (1n)
TypeError: The \"x\" argument must be of type number. Received an instance of Object
TypeError: The \"x\" argument must be of type number. Received an instance of Array
TypeError: The \"x\" argument must be of type number. Received function \n3 7 11 15 19 [ 0.5, 1 ]
",
    );
}

/// From compiled code, which does a C call where it stands.
#[test]
fn a_hot_loop_calls_them() {
    prints(
        "const float = (n) => new Float64Array([n])[0];
function hot(i) { let sum = c.add(i, 1) + c.bytes('ab') + c.half.call(null, i) + c.add.bind(null, 1)(i); try { sum += c.counted(i === 40000 ? 2 ** 52 : c.i8_(i % 100 === 99 ? 200 : float(i % 100))); } catch (error) { sum += error.message.length; } return sum; }
let total = 0;
for (let i = 0; i < 50000; i++) total += hot(i);
console.log(total, c.count());",
        "3130022542 49500\n",
    );
}

#[test]
fn many_arguments_of_all_sizes_arrive() {
    prints(
        "console.log(c.mixed(-1, 2.5, 65535, 0.5, -5n, true, 200, -7, 8.5, -9, 10, 11.5, 2n ** 64n - 1n, 13, 14, 15, 16.5, -17, 18.25, 19));",
        "-1 2.5 65535 0.5 -5 1 200 -7 8.5 -9 10 11.5 18446744073709551615 13 14 15 16.5 -17 18.25 19\n",
    );
}

#[test]
fn texts_and_typed_arrays_are_lent_for_the_call() {
    prints(
        "console.log(c.bytes('héllo'), c.bytes(''), c.bytes(null), c.same('é€ ok'));
console.log(c.sum(new Float32Array([1, 2, 3.5]), 3), c.sum(new Float32Array(0), 0));
const all = new Int32Array([1, 2, 3, 4]);
c.twice(all.subarray(1, 3), 2);
console.log(all.join(), c.is_null(null), c.is_null(new Uint8Array(1)));
const big = new Int32Array(100000).fill(3);
c.twice(big, big.length);
console.log(big[99999]);",
        "6 0 1000 é€ ok\n6.5 0\n1,4,6,4 true false\n6\n",
    );
}

#[test]
fn a_pointer_can_only_be_passed_back() {
    prints(
        "const counter = c.counter_new(5);
console.log(c.counter_next(counter), c.counter_next(counter), Object.keys(counter).length, c.counter_new(-1));
c.counter_free(counter);
refused(() => c.counter_next({}));
refused(() => c.counter_next(null));
refused(() => c.counter_next(12));
// Another library's, though its type has the same name.
refused(() => load(path, signatures).counter_next(c.counter_new(1)));",
        "5 6 0 null
TypeError: The \"counter\" argument must be a Ptr<'Counter'>. Received an instance of Object
TypeError: The \"counter\" argument must be a Ptr<'Counter'>. Received null
TypeError: The \"counter\" argument must be a Ptr<'Counter'>. Received type number (12)
TypeError: The \"counter\" argument must be a Ptr<'Counter'>. Received an instance of Object
",
    );
}

#[test]
fn what_does_not_fit_is_refused_before_the_call() {
    prints(
        "refused(() => c.add(1));
refused(() => c.add(1.5, 2));
refused(() => c.add(2147483648, 2));
refused(() => c.u8_(-1));
refused(() => c.half('5'));
refused(() => c.not_(1));
refused(() => c.i64_(5));
refused(() => c.u64_(-1n));
refused(() => c.usize_(2 ** 53));
refused(() => c.same('a' + String.fromCharCode(0) + 'b'));
refused(() => c.same(null));
refused(() => c.sum(new Float64Array(1), 1));
refused(() => c.sum([1], 1));
refused(() => c.nothing());
refused(() => c.huge());
refused(() => new c.add(1, 2));",
        "TypeError: The \"b\" argument must be of type number. Received undefined
RangeError: The \"a\" argument must be an integer >= -2147483648 and <= 2147483647. Received 1.5
RangeError: The \"a\" argument must be an integer >= -2147483648 and <= 2147483647. Received 2147483648
RangeError: The \"x\" argument must be an integer >= 0 and <= 255. Received -1
TypeError: The \"x\" argument must be of type number. Received type string ('5')
TypeError: The \"x\" argument must be of type boolean. Received type number (1)
TypeError: The \"x\" argument must be of type bigint. Received type number (5)
RangeError: The \"x\" argument must be >= 0n and <= 18446744073709551615n. Received -1n
RangeError: The \"x\" argument must be an integer >= 0 and <= 9007199254740991. Received 9007199254740992
TypeError: The \"text\" argument must be a string without null bytes
TypeError: The \"text\" argument must be of type string. Received null
TypeError: The \"values\" argument must be an instance of Float32Array. Received an instance of Float64Array
TypeError: The \"values\" argument must be an instance of Float32Array. Received an instance of Array
TypeError: nothing returned a null pointer, which its type does not say
RangeError: the result is past Number.MAX_SAFE_INTEGER
TypeError: c.add is not a constructor
",
    );
}

#[test]
fn a_function_that_is_not_there_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let library = library(dir.path());
    let json = serde_json::to_string(&[signature("gone", &[], Type::Void)]).unwrap();
    let program = format!("import {{ load }} from 'vela:foreign';\ntry {{ load({library:?}, {json:?}); }} catch (error) {{ console.log(error.code, error.message.endsWith('has no function gone')); }}");
    std::fs::write(dir.path().join("main.mjs"), program).unwrap();
    let ran = Command::new(env!("CARGO_BIN_EXE_vela")).arg("main.mjs").current_dir(dir.path()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "ERR_DLOPEN_FAILED true\n");
}

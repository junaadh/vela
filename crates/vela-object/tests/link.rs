//! A program's functions, written to an object, linked by `cc`, loaded and run from there.
#![cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(target_os = "linux", any(target_arch = "aarch64", target_arch = "x86_64"))))]

use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use vela::{Jit, Limits, Rt, Value};
use vela_host::Registry;
use vela_jit::{Archive, Codegen, Processor, name_of};
use vela_object::{Target, Writer};
use vela_sys::native_table::Table;
use vela_vm::Vm;
use vela_vm::tier::{Asked, Compiler, Entry, Native, Region, Seen, When};

struct Made {
    object: Vec<u8>,
    /// What each region is found by and its code, as `Codegen` gave them.
    code: Vec<([u8; 16], Vec<u8>)>,
    stamp: Vec<u8>,
    stubs: Vec<u8>,
}

fn write(regions: &[Region]) -> Made {
    let mut codegen = Codegen::new(Processor::Any).unwrap();
    let stubs = codegen.stubs().unwrap();
    let stamp = vela_jit::stamp().into_bytes();
    let mut writer = Writer::new(Target::host().unwrap(), &stamp, &stubs);
    let mut code = Vec::new();
    for (at, region) in regions.iter().enumerate() {
        let key = name_of(region);
        let Some(bytes) = codegen.compile(region, None) else { continue };
        // Regions have no names to give.
        let name = format!("{}{at}", if region.function.is_some() { "function" } else { "loop" });
        if writer.add(&name, key, &bytes) {
            code.push((key, bytes));
        }
    }
    Made { object: writer.finish().unwrap(), code, stamp, stubs }
}

/// A shared library of the object alone, in `folder`.
fn link(folder: &Path, object: &[u8]) -> std::path::PathBuf {
    let (object_file, library) = (folder.join("code.o"), folder.join("code.so"));
    std::fs::write(&object_file, object).unwrap();
    let mut cc = Command::new("cc");
    cc.arg("-shared").arg("-o").arg(&library).arg(&object_file);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-dead_strip");
    }
    let output = cc.output().unwrap();
    assert!(output.status.success() && output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
    library
}

/// The table of `library`, which stays loaded.
fn load(library: &Path) -> Table {
    let path = CString::new(library.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a library that has nothing that runs when it is loaded.
    let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    assert!(!handle.is_null());
    // SAFETY: the handle is open, and the name ends in a zero.
    let table = unsafe { libc::dlsym(handle, c"vela_native_table".as_ptr()) };
    assert!(!table.is_null());
    // SAFETY: `vela-object` wrote it, and the library is never closed.
    unsafe { Table::at(table.cast()) }.expect("the table holds together")
}

/// Takes code from the table of a linked library and from nowhere else.
struct Linked {
    code: HashMap<[u8; 16], &'static [u8]>,
    stubs: &'static [*const u8],
    used: Arc<AtomicUsize>,
    done: Vec<(Asked, Region, Option<Native>)>,
}

// SAFETY: the addresses are of a library that is never closed, and nothing writes them.
unsafe impl Send for Linked {}

impl Linked {
    fn new(table: Table) -> Self {
        let stubs = table.stub_places().unwrap().leak();
        Self { code: table.iter().collect(), stubs, used: Arc::default(), done: Vec::new() }
    }
}

impl Compiler for Linked {
    fn compile(&mut self, region: &Region, _: &Seen) -> Option<Native> {
        let code = self.code.get(&name_of(region))?;
        self.used.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `Codegen` made a loop of this region, which is what has this type.
        let entry = unsafe { std::mem::transmute::<*const u8, Entry>(code.as_ptr()) };
        // SAFETY: as above, and the library stays.
        Some(unsafe { Native::new(entry, Box::new(())) })
    }

    fn has_ahead(&self) -> bool {
        true
    }

    fn ahead(&mut self, region: &Region) -> Option<Native> {
        let code = self.code.get(&name_of(region))?;
        self.used.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `Codegen` made the function and the stubs, and the library stays.
        Some(unsafe { Native::of_function(self.stubs.as_ptr(), code.as_ptr(), Box::new(())) })
    }

    fn ask(&mut self, asked: Asked, region: Region, _: bool) {
        let native = self.code.get(&name_of(&region)).map(|code| {
            self.used.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `Codegen` made the function and the stubs, and the library stays.
            unsafe { Native::of_function(self.stubs.as_ptr(), code.as_ptr(), Box::new(())) }
        });
        self.done.push((asked, region, native));
    }

    fn finished(&mut self) -> Option<(Asked, Region, Option<Native>)> {
        self.done.pop()
    }
}

const SOURCE: &str = "
function mix(a: number, b: number): number { return (a * 31 + b) % 1000003; }
function run(n: number) { let h = 0; for (let i = 0; i < n; i++) h = mix(h, i); return h; }
let all = 0;
for (let k = 0; k < 40; k++) all = mix(all, run(20000));
all";

/// What Node 26 gives for [SOURCE].
const EXPECTED: f64 = 901_202.0;

#[test]
fn functions_run_from_a_linked_object() {
    let rt = Rt::new();
    rt.set_jit(Jit::Off);
    let program = rt.load_source("mix.ts", SOURCE).unwrap();
    let made = write(&program.regions());
    let folder = tempfile::tempdir().unwrap();
    let table = load(&link(folder.path(), &made.object));

    assert_eq!(table.stamp(), made.stamp);
    assert_eq!(table.stubs(), made.stubs);
    assert_eq!(table.len(), made.code.len());
    assert!(!table.is_empty());
    for ((key, code), (given_key, given)) in table.iter().zip(&made.code) {
        assert_eq!((key, code), (*given_key, &given[..]));
        assert_eq!(code.as_ptr().addr() % 16, 0);
    }
    assert_eq!(table.stubs().as_ptr().addr() % 16, 0);
    let places = table.stub_places().unwrap();
    assert!(!places.is_empty() && places.iter().all(|place| place.addr() % 16 == 0));

    let interpreted = rt.call(&program, vela::ENTRY, &[]).unwrap();
    assert_eq!(interpreted, Value::Number(EXPECTED));
    let linked = Linked::new(table);
    let used = linked.used.clone();
    let mut vm = Vm::new();
    vm.set_compiler(Some(Box::new(linked)), When::Hot);
    let result = vm.call(&program, vela::ENTRY, &[], &Registry::default(), Limits::default()).unwrap();
    assert_eq!(result, interpreted);
    assert!(used.load(Ordering::Relaxed) > 0, "nothing came from the object");
    assert!(program.native_functions() > 0, "no function has code");
}

/// Sizes and times beside an archive of the same functions:
/// `VELA_OBJECT_OUT=<folder> cargo test --release -p vela-object --test link -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn measure() {
    let mut source = String::new();
    for i in 0..300 {
        source += &format!("function f{i}(a: number, b: number) {{ const o = {{ x: a + {i}, y: b }}; let s = 0; for (let j = 0; j < o.y; j++) s += o.x * j; return s > {i} ? s : mix(a, b); }}\n");
    }
    source += "function mix(a: number, b: number) { return a * 31 + b; }\nf0(1, 2)";
    let rt = Rt::new();
    rt.set_jit(Jit::Off);
    let regions = rt.load_source("many.ts", &source).unwrap().regions();

    let start = Instant::now();
    let (archive, archived) = Archive::build(&regions).unwrap();
    let archive_time = start.elapsed();
    let start = Instant::now();
    let made = write(&regions);
    let all_time = start.elapsed();
    // Writing alone, with the code made already.
    let start = Instant::now();
    let mut writer = Writer::new(Target::host().unwrap(), &made.stamp, &made.stubs);
    for (at, (key, code)) in made.code.iter().enumerate() {
        writer.add(&format!("f{at}"), *key, code);
    }
    let again = writer.finish().unwrap();
    let write_time = start.elapsed();

    let folder = std::env::var_os("VELA_OBJECT_OUT").map(std::path::PathBuf::from).expect("VELA_OBJECT_OUT");
    let start = Instant::now();
    let library = link(&folder, &made.object);
    let link_time = start.elapsed();
    let table = load(&library);
    let code: usize = made.code.iter().map(|(_, code)| code.len()).sum();
    let table_size = vela_sys::native_table::HEADER + made.stamp.len().next_multiple_of(8) + table.len() * vela_sys::native_table::ENTRY;
    println!("functions and loops: {} (archive {archived})", table.len());
    println!("object {} ({} under its own names), table {table_size}; code {code}, stubs {}", made.object.len(), again.len(), made.stubs.len());
    println!("linked library {}, archive {}", std::fs::metadata(&library).unwrap().len(), archive.len());
    println!("archive (compiles) {archive_time:?}; compile and write {all_time:?}; write alone {write_time:?}; link {link_time:?}");
}

//! A warmed-up runtime must not allocate while running numeric, call or closure code.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::Path;
use vela::{Options, Program, Rt, Value};

struct Counting;

thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

fn bump() {
    let _ = COUNT.try_with(|count| {
        if let Some(n) = count.get() {
            count.set(Some(n + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        bump();
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|count| count.set(Some(0)));
    f();
    COUNT.with(|count| count.replace(None)).unwrap()
}

/// Compiled by `rt`, which knows its host modules (`host` has no async functions, so
/// importing it needs no prelude).
fn program(rt: &Rt, source: &str) -> Program {
    rt.load_source(Path::new("alloc.ts"), source).unwrap()
}

#[test]
fn steady_state_execution_does_not_allocate() {
    let mut rt = Rt::new();
    rt.set_options(Options {
        use_type_evidence: true,
    });
    rt.module("host")
        .function("len", |s: &str| s.len() as f64)
        .unwrap();
    let cases = [
        (
            "numeric loop",
            "function run(n: number) { let s = 0; let i = 0; while (i < n) { s = s + i * 2; i = i + 1; } return s; } run(1000);",
            Value::Number(999_000.0),
            0,
        ),
        (
            "recursion",
            "function fib(n: number): number { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); } fib(15);",
            Value::Number(610.0),
            0,
        ),
        (
            "closures",
            "function run(n: number) { let t = 0; const f = (x: number) => x + 3; let i = 0; while (i < n) { let c = i; const g = () => c; t = f(t) + g(); i = i + 1; } return t; } run(100);",
            Value::Number(5250.0),
            0,
        ),
        (
            "host call",
            r#"import { len } from "host"; function run(n: number) { let t = 0; let i = 0; while (i < n) { t = t + len("héllo"); i = i + 1; } return t; } run(100);"#,
            Value::Number(600.0),
            0,
        ),
        (
            // The only allocation is boxing the returned string at the API boundary.
            "string concat",
            r#"function run(n: number) { let s = ""; let i = 0; while (i < n) { s = "item-" + i; i = i + 1; } return s; } run(100);"#,
            Value::from("item-99"),
            1,
        ),
    ];
    for (name, source, expected, budget) in cases {
        let program = program(&rt, source);
        let entry = vela_front::ENTRY;
        assert_eq!(rt.call(&program, entry, &[]).unwrap(), expected, "{name}");
        let mut result = None;
        let count = allocations(|| result = Some(rt.call(&program, entry, &[]).unwrap()));
        assert_eq!(result.unwrap(), expected, "{name}");
        assert_eq!(count, budget, "{name}: allocation count");
    }
}

//! Hot loops as machine code: they do what the interpreter does, whichever runs them.
#![cfg(all(feature = "jit", any(target_arch = "aarch64", target_arch = "x86_64"), unix))]

use std::path::Path;
use vela::{Jit, Limits, Rt, Value};

const ALL: [Jit; 3] = [Jit::Off, Jit::Hot, Jit::Always];

/// What `source` gives, or its error with the stack, and how many of its loops had code.
fn run(jit: Jit, source: &str, limits: Limits) -> (Result<Value, String>, usize) {
    let mut rt = Rt::new();
    rt.set_jit(jit);
    rt.set_limits(limits);
    let program = rt.load_source("loop.ts", source).unwrap();
    let result = rt.start(&program).and_then(|mut run| {
        run.run_until_idle()?;
        run.result()
    });
    (result.map_err(|error| error.to_string()), program.native_loops())
}

/// Runs `source` each way: the results are the same, and its loops have code but for `Off`.
#[track_caller]
fn same(source: &str) -> Result<Value, String> {
    let [off, hot, always] = ALL.map(|jit| run(jit, source, Limits::default()));
    assert_eq!(off.1, 0, "{source}");
    assert!(hot.1 > 0 && always.1 > 0, "no loop was compiled: {} and {} of {source}", hot.1, always.1);
    assert_eq!(off.0, hot.0, "{source}");
    assert_eq!(off.0, always.0, "{source}");
    off.0
}

#[test]
fn hot_loops_are_compiled() {
    let sum = "let s = 0; for (let i = 0; i < 300000; i++) s += i; s";
    assert_eq!(same(sum), Ok(Value::Number(44999850000.0)));
    // By a function's own variables, the module's, and captured ones.
    let kinds = "const N = 300000; let shared = 0;
        function f() { let kept = 0; const get = () => kept; for (let i = 0; i < N; i++) { shared += 0.5; kept = (kept + i) | 0; } return get(); }
        f() + shared";
    same(kinds).unwrap();
}

#[test]
fn a_loop_that_ends_soon_is_not() {
    let (result, loops) = run(Jit::Hot, "let s = 0; for (let i = 0; i < 1000; i++) s += i; s", Limits::default());
    assert_eq!((result, loops), (Ok(Value::Number(499500.0)), 0));
}

/// Sums that only bitwise operators read are not held to 32 bits, nor taken for floats.
#[test]
fn hashes_wrap_as_they_should() {
    same("let h = 0; for (let i = 0; i < 300000; i++) h = ((h << 5) - h + i) | 0; h").unwrap();
    same("let h = 7, last = 0; for (let i = 0; i < 300000; i++) { last = (h << 7) + h - i; h = last ^ (h >>> 3); } h + last").unwrap();
}

/// What code was made for changes while it runs: numbers that leave `i32`, then a string.
#[test]
fn values_may_change_kind() {
    same("let x = 1; for (let i = 0; i < 300000; i++) x = i < 200000 ? (x + 7) | 0 : x * 1.5 % 1000; x").unwrap();
    same("let x = 2147000000; for (let i = 0; i < 300000; i++) x += 100; x").unwrap();
    let string: Result<_, _> = same("let x: any = 0, n = 0; for (let i = 0; i < 300000; i++) { if (i === 250000) x = '1'; n += x === '1' ? 1 : x; x = x * 1; } n");
    string.unwrap();
}

#[test]
fn an_error_in_a_loop_is_where_it_was() {
    let read = "function f(n: number) { let s = 0; for (let i = 0; i < n; i++) { s += i;\n if (i > 250000) s += later; } let later = 1; return s; }\nf(300000)";
    assert!(same(read).unwrap_err().contains("before initialization"));
    same("let s: any = 0; for (let i = 0; i < 300000; i++) { if (i === 250000) s = 1n; s = s + i; } s").unwrap_err();
}

/// The step budget runs out at the same step.
#[test]
fn steps_are_counted_alike() {
    let source = "let s = 0; for (let i = 0; i < 40; i++) for (let j = 0; j < i; j++) s += j; s";
    for steps in (1..2000).step_by(37) {
        let limits = Limits { steps, ..Limits::default() };
        let [off, _, always] = ALL.map(|jit| run(jit, source, limits).0);
        assert_eq!(off, always, "{steps} steps");
    }
}

#[test]
fn a_compiled_loop_can_be_interrupted() {
    for jit in ALL {
        let mut rt = Rt::new();
        rt.set_jit(jit);
        rt.set_limits(Limits { steps: u64::MAX, ..Limits::default() });
        let program = rt.load_source("loop.ts", "let i = 0; for (;;) i = (i + 1) | 0;").unwrap();
        let interrupter = rt.interrupter();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                interrupter.interrupt();
            });
            assert!(rt.start(&program).is_err(), "{jit:?}");
        });
        assert_eq!(program.native_loops() > 0, jit != Jit::Off);
    }
}

/// Code made ahead of time is found by the loops it is of, where nothing else makes any.
#[test]
fn code_can_be_made_ahead_of_time() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("jit-ahead");
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("main.ts");
    std::fs::write(&main, "import { mean } from './mean.ts';\nconst N = 300000; let s = 0; for (let i = 0; i < N; i++) s += i % 7; s + mean(N)").unwrap();
    std::fs::write(dir.join("mean.ts"), "let calls = 0; export function mean(n: number) { let s = 0; for (let i = 0; i < n; i++) { s += i / 2; calls++; } return s / calls; }").unwrap();

    let (archive, loops) = Rt::new().embeddable_native(&[main.clone()]).unwrap();
    // `mean` has a copy for numbers and one for the rest.
    assert_eq!(loops, 3);
    let archive: &'static [u8] = archive.leak();
    let run = |jit, archive| {
        let rt = Rt::new();
        rt.set_jit(jit);
        // SAFETY: `embeddable_native` made it, or it is empty.
        unsafe { rt.embedded_native(jit, archive) };
        let program = rt.load(&main).unwrap();
        let mut run = rt.start(&program).unwrap();
        run.run_until_idle().unwrap();
        (run.result().unwrap(), program.native_loops())
    };
    let expected = run(Jit::Off, archive).0;
    assert_eq!(run(Jit::Ahead, archive), (expected.clone(), 2));
    assert_eq!(run(Jit::Ahead, &[]), (expected, 0));
}

/// Elements, lengths and own properties, read and written; then the arrays and objects change.
#[test]
fn loops_over_arrays_and_objects_are_compiled() {
    same("const a = [1, 2.5, 3]; let s = 0; for (let i = 0; i < 300000; i++) { s += a[i % a.length]; a[i % 3] = i; } s").unwrap();
    same("const a: number[] = []; for (let i = 0; i < 300000; i++) a[i] = i; let s = 0; for (const x of a) s += x; s").unwrap();
    same("const o = { n: 0, m: 1 }; for (let i = 0; i < 300000; i++) { o.n += o.m; o.m = i & 3; } o.n").unwrap();
    // A hole, another structure, a getter and a frozen array, once the code is there.
    let changes = "let a: any = [1, 2, 3, 4], o: any = { v: 1 }, s = 0, gets = 0;
        for (let i = 0; i < 400000; i++) {
          if (i === 150000) delete a[2];
          if (i === 200000) o = { w: 1, v: 2 };
          if (i === 250000) o = { get v() { gets++; return 3; } };
          if (i === 300000) a = Object.freeze([5, 6, 7, 8]);
          s += (a[i & 3] ?? 100) + o.v;
        }
        s + gets";
    same(changes).unwrap();
}

/// Against what Node gives: loops of numbers, and over arrays and objects of every kind.
#[cfg(all(feature = "cli", feature = "node"))]
#[test]
fn random_loops_give_what_node_gives() {
    let fixtures = [
        ("tests/fixtures/jit_loops.cjs", include_str!("fixtures/jit_loops.txt")),
        ("tests/fixtures/jit_heap.cjs", include_str!("fixtures/jit_heap.txt")),
    ];
    for (fixture, expected) in fixtures {
        for mode in ["0", "hot", "always"] {
            let mut vela = std::process::Command::new(env!("CARGO_BIN_EXE_vela"));
            let output = vela.args([fixture, "2", "400"]).env("VELA_JIT", mode).env("VELA_ERRORS", "node").output().unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{fixture} {mode}: {}", String::from_utf8_lossy(&output.stderr));
        }
    }
}

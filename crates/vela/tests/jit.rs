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
    // Three loops, as `mean` has a copy for numbers and one for the rest, and the functions.
    assert!(loops > 3, "{loops}");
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

/// As [same], for functions.
#[track_caller]
fn same_calls(source: &str) -> Result<Value, String> {
    let [off, hot, always] = ALL.map(|jit| {
        let rt = Rt::new();
        rt.set_jit(jit);
        let program = rt.load_source("calls.ts", source).unwrap();
        // Those compiled beside the program may be there the next time.
        let mut results: Vec<Result<Value, String>> = (0..3)
            .map(|_| {
                let result = rt.start(&program).and_then(|mut run| {
                    run.run_until_idle()?;
                    run.result()
                });
                result.map_err(|error| error.to_string())
            })
            .collect();
        results.dedup();
        assert_eq!(results.len(), 1, "{jit:?} {source}");
        (results.remove(0), program.native_functions())
    });
    assert_eq!(off.1, 0, "{source}");
    // The others' may still be made when the program is over.
    assert!(always.1 > 0, "no function was compiled: {source}");
    assert_eq!(off.0, hot.0, "{source}");
    assert_eq!(off.0, always.0, "{source}");
    off.0
}

#[test]
fn functions_are_compiled_with_their_calls() {
    let fib = same_calls("function fib(n: number): number { return n < 2 ? n : fib(n - 1) + fib(n - 2); } fib(24)");
    assert_eq!(fib, Ok(Value::Number(46368.0)));
    let methods = "class A { x = 1; add(n: number) { this.x += n; return this; } get twice() { return this.x * 2; } }
        class B extends A { add(n: number) { return super.add(n + 1); } }
        let s = 0; const all = [new A(), new B()]; for (let i = 0; i < 60000; i++) { const o = all[i & 1]; s += o.add(1).twice; if (i % 100 === 0) all[i & 1] = i & 128 ? new A() : new B(); } s";
    same_calls(methods).unwrap();
    // Fewer and more arguments than there are parameters.
    same_calls("const f = (a?: any, b?: any) => (b === undefined ? 1 : 2) + (a ?? 5); let s = 0; for (let i = 0; i < 60000; i++) s += (f as any)() + f(i) + (f as any)(i, 1, 2, 3); s").unwrap();
    same_calls("let n = 0; const inc = () => { n++; }, twice = (f: () => void) => { f(); f(); }; for (let i = 0; i < 60000; i++) twice(inc); n").unwrap();
}

/// `++` makes a number of a string, and an object is converted once: the call that does it returns to
/// an instruction that then runs again, which compiled code must not start over.
#[test]
fn compiled_code_converts_as_often_as_it_should() {
    let steps = same_calls("const next = (x: any) => { x++; return x; }; let s = ''; for (let i = 0; i < 20000; i++) s = typeof next(i & 1 ? '5' : i) + next('5'); let t = ''; for (let i: any = '0'; i < 3; i++) t += typeof i; s + t");
    assert_eq!(steps, Ok(Value::from("number6stringnumbernumber")));
    let converted = same_calls("let calls = 0; const o: any = { toString() { calls++; return 't'; }, valueOf() { calls++; return 2; } };
        const text = (o: any) => String(o) + `<${o}>`, sum = (o: any) => o * 2 + (o < 3 ? 1 : 0);
        for (let i = 0; i < 20000; i++) { text(o); sum(o); } calls");
    assert_eq!(converted, Ok(Value::Number(80000.0)));
    // Compiled while a trap of its first read runs, which is not to run twice; and a loop's test.
    let trapped = same_calls("let gets = 0; const p: any = new Proxy({}, { get() { gets++; let n = 0; for (let i = 0; i < 9; i++) n += i; return n; } });
        const read = (o: any) => o.a + o.b; read(p); read(p); let i = 0; while (p.x) if (++i === 10) break; gets");
    assert_eq!(trapped, Ok(Value::Number(14.0)));
}

/// Errors have the functions they came through, and end the calls they pass.
#[test]
fn errors_pass_through_compiled_calls() {
    let caught = "const inner = (i: number) => { if (i % 7 === 0) throw new Error('at ' + i); return i; };
        const outer = (i: number) => inner(i) + 1;
        let s = 0, stack = ''; for (let i = 1; i < 60000; i++) { try { s += outer(i); } catch (error: any) { s += error.message.length; stack = error.stack; } } s + stack";
    let Ok(Value::String(text)) = same_calls(caught) else { panic!("a string") };
    let text = String::from_utf16_lossy(&text);
    assert!(text.contains("at inner") && text.contains("at outer"), "{text}");
    same_calls("const inner = (o: any) => o.missing.x, outer = (o: any) => inner(o); let s = 0; for (let i = 0; i < 60000; i++) s += outer(i === 59000 ? {} : { missing: { x: 1 } }); s").unwrap_err();
}

/// The machine's stack is not what limits how deep calls go.
#[test]
fn compiled_calls_go_as_deep_as_others() {
    same_calls("const deep = (n: number): number => n === 0 ? 0 : 1 + deep(n - 1); let s = 0; for (let i = 0; i < 40; i++) s += deep(3000); s").unwrap();
    same_calls("let most = 0; const down = (n: number): number => { most = n; return down(n + 1) + 1; }; let name = ''; for (let i = 0; i < 6; i++) { try { down(0); } catch (error: any) { name = error.name; } } name + most").unwrap();
}

/// Values that only compiled code made are found by a collection.
#[test]
fn collections_see_what_compiled_calls_hold() {
    let source = "class Node { constructor(public left: any, public right: any, public text: string) {} }
        const make = (depth: number): any => depth === 0 ? null : new Node(make(depth - 1), make(depth - 1), 'n' + depth + 'x'.repeat(depth));
        const size = (node: any): number => node === null ? 0 : node.text.length + size(node.left) + size(node.right);
        const closures = (n: number) => { const list = []; for (let i = 0; i < n; i++) { let held = [i]; list.push(() => held[0]); } return list; };
        let s = 0; for (let i = 0; i < 40; i++) { s += size(make(12)); for (const f of closures(500)) s += f(); } s";
    same_calls(source).unwrap();
}

/// Against what Node gives: loops of numbers, those over arrays and objects of every kind,
/// functions that call each other, and one operation each on values of every kind.
#[cfg(all(feature = "cli", feature = "node"))]
#[test]
fn random_programs_give_what_node_gives() {
    let fixtures = [
        ("tests/fixtures/jit_loops.cjs", include_str!("fixtures/jit_loops.txt")),
        ("tests/fixtures/jit_heap.cjs", include_str!("fixtures/jit_heap.txt")),
        ("tests/fixtures/jit_calls.cjs", include_str!("fixtures/jit_calls.txt")),
        ("tests/fixtures/jit_values.cjs", include_str!("fixtures/jit_values.txt")),
        ("tests/fixtures/jit_spread.cjs", include_str!("fixtures/jit_spread.txt")),
        ("tests/fixtures/jit_generators.cjs", include_str!("fixtures/jit_generators.txt")),
        ("tests/fixtures/jit_library.cjs", include_str!("fixtures/jit_library.txt")),
        ("tests/fixtures/jit_shapes.cjs", include_str!("fixtures/jit_shapes.txt")),
        ("tests/fixtures/jit_new.cjs", include_str!("fixtures/jit_new.txt")),
        ("tests/fixtures/jit_math.cjs", include_str!("fixtures/jit_math.txt")),
        ("tests/fixtures/jit_bigint.cjs", include_str!("fixtures/jit_bigint.txt")),
        ("tests/fixtures/jit_host_runs.cjs", include_str!("fixtures/jit_host_runs.txt")),
        ("tests/fixtures/jit_tight.cjs", include_str!("fixtures/jit_tight.txt")),
        ("tests/fixtures/jit_direct.cjs", include_str!("fixtures/jit_direct.txt")),
        ("tests/fixtures/jit_typed.cjs", include_str!("fixtures/jit_typed.txt")),
        ("tests/fixtures/jit_typed_loops.mts", include_str!("fixtures/jit_typed_loops.txt")),
        ("tests/fixtures/jit_replaced.cjs", include_str!("fixtures/jit_replaced.txt")),
        ("tests/fixtures/jit_detach.cjs", include_str!("fixtures/jit_detach.txt")),
        ("tests/fixtures/jit_ranges.cjs", include_str!("fixtures/jit_ranges.txt")),
        ("tests/fixtures/jit_goes_over.cjs", include_str!("fixtures/jit_goes_over.txt")),
        ("tests/fixtures/jit_module_loops.cjs", include_str!("fixtures/jit_module_loops.txt")),
        ("tests/fixtures/jit_plain_arrays.cjs", include_str!("fixtures/jit_plain_arrays.txt")),
        ("tests/fixtures/jit_property_loops.cjs", include_str!("fixtures/jit_property_loops.txt")),
        ("tests/fixtures/jit_classes.cjs", include_str!("fixtures/jit_classes.txt")),
        ("tests/fixtures/jit_inline.cjs", include_str!("fixtures/jit_inline.txt")),
        ("tests/fixtures/jit_views.cjs", include_str!("fixtures/jit_views.txt")),
        ("tests/fixtures/jit_text.cjs", include_str!("fixtures/jit_text.txt")),
        ("tests/fixtures/jit_stays.cjs", include_str!("fixtures/jit_stays.txt")),
        ("tests/fixtures/jit_rests.cjs", include_str!("fixtures/jit_rests.txt")),
        ("tests/fixtures/jit_constants.cjs", include_str!("fixtures/jit_constants.txt")),
        ("tests/fixtures/jit_inside.cjs", include_str!("fixtures/jit_inside.txt")),
        ("tests/fixtures/jit_names.cjs", include_str!("fixtures/jit_names.txt")),
        ("tests/fixtures/jit_push_fraction.cjs", include_str!("fixtures/jit_push_fraction.txt")),
        ("tests/fixtures/jit_own_call.cjs", include_str!("fixtures/jit_own_call.txt")),
        ("tests/fixtures/jit_is_array.cjs", include_str!("fixtures/jit_is_array.txt")),
        ("tests/fixtures/jit_pop.cjs", include_str!("fixtures/jit_pop.txt")),
        ("tests/fixtures/jit_array_call.cjs", include_str!("fixtures/jit_array_call.txt")),
        ("tests/fixtures/jit_arguments_elements.cjs", include_str!("fixtures/jit_arguments_elements.txt")),
        ("tests/fixtures/jit_arguments_texts.cjs", include_str!("fixtures/jit_arguments_texts.txt")),
    ];
    for (fixture, expected) in fixtures {
        // Programs of functions do more each.
        let count = if fixture.contains("classes") { "40" } else if fixture.contains("calls") { "160" } else { "400" };
        let mut expected = expected.to_owned();
        // The last: without the dispatch loop, which ends the process where that is needed.
        for mode in ["0", "hot", "always", "only-strict"] {
            let mut vela = std::process::Command::new(env!("CARGO_BIN_EXE_vela"));
            // Cranelift looks at each function it is given: one that is made wrongly may still give what it should.
            let output = vela.args([fixture, "2", count]).env("VELA_JIT", mode).env("VELA_ERRORS", "node").env("VELA_JIT_VERIFY", "1").output().unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert!(!errors.contains("VELA_JIT_VERIFY"), "{fixture} {mode}: {errors}");
            // The system's `pow`, which Node asks too, has other last bits elsewhere than on the Mac the
            // file is of: there the other ways to run have to give what the interpreter does.
            if mode == "0" && fixture.contains("math") && !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                expected = String::from_utf8_lossy(&output.stdout).into_owned();
                assert!(expected.lines().count() > 30, "{}", String::from_utf8_lossy(&output.stderr));
            }
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{fixture} {mode}: {}", String::from_utf8_lossy(&output.stderr));
        }
    }
}

/// In a plain run, where nothing is guessed wrongly for tests: what a function knows after a call made in one that is
/// put in its place. The expected output is Node's.
#[cfg(all(feature = "cli", feature = "node"))]
#[test]
fn a_call_from_inside_changes_what_is_known() {
    let mut seen = String::new();
    for args in [&["jit_stale.cjs", "reads", "1000000"][..], &["jit_stale.cjs", "writes", "1000000"], &["jit_stale.cjs", "method", "1000000"], &["jit_after_inside.cjs", "3000000"]] {
        let mut vela = std::process::Command::new(env!("CARGO_BIN_EXE_vela"));
        let output = vela.current_dir("tests/fixtures").args(args).env("VELA_ERRORS", "node").output().unwrap();
        seen += &String::from_utf8_lossy(&output.stdout);
    }
    assert_eq!(seen, include_str!("fixtures/jit_stale.txt"));
}

/// A function that writes is done where it is called: the depth runs out and so do the steps at the
/// same place as with the call, with the same written.
#[test]
fn calls_done_in_place_count_as_calls() {
    // The second makes a call from in there, which stays one.
    for twice in ["twice(v) { this.n++; return v + v; }", "twice(v) { this.n++; const r = this.keep(v); this.n++; return r + v; } keep(v) { try { this.m++; } finally { this.n++; } return v; }"] {
        in_place_counts(twice);
    }
}

/// A loop that is the first instruction of its function, where calls of it look for its code. The expected output is
/// Node's.
#[cfg(all(feature = "cli", feature = "node"))]
#[test]
fn a_loop_can_be_where_its_function_begins() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_vela")).arg("tests/fixtures/jit_loop_first.cjs").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), include_str!("fixtures/jit_loop_first.txt"), "{output:?}");
}

fn in_place_counts(twice: &str) {
    let program = "class C { n = 0; m = 0; add(v) { this.n++; const r = this.twice(v); this.m++; return r; } TWICE }
        const c = new C();
        function run(k) { return c.add(k); }
        function down(d) { return d === 0 ? run(1) : down(d - 1) + run(2) - 4; }
        for (let i = 0; i < 20000; i++) run(i);
        let seen = '';
        for (let d = 50; d < 70; d++) { c.n = 0; c.m = 0; try { seen += down(d); } catch (e) { seen += e.constructor.name; } seen += ':' + c.n + ',' + c.m + ' '; }
        seen"
        .replace("TWICE", twice);
    for call_depth in 50..70 {
        let limits = Limits { call_depth, ..Limits::default() };
        let [off, _, always] = ALL.map(|jit| run(jit, &program, limits).0);
        assert_eq!(off, always, "{call_depth} calls");
    }
    let program = |calls: u32| {
        format!(
            "class C {{ n = 0; m = 0; add(v) {{ this.n++; const r = this.maths(v) + this.twice(v); this.n++; return r; }} maths(v) {{ this.n++; return Math.max(v, 0) + Math.abs(v); }} {twice} }}
            const c = new C();
            function run(k) {{ return c.add(k); }}
            let s = 0; for (let i = 0; i < {calls}; i++) {{ s += run(i); if (i % 3 === 0) s += run(i); }} s + c.n"
        )
    };
    // The fewest steps it ends in.
    let fewest = |jit, calls| {
        let (source, mut none, mut enough) = (program(calls), 0, 1_000_000);
        while enough - none > 1 {
            let steps = (none + enough) / 2;
            let ends = run(jit, &source, Limits { steps, ..Limits::default() }).0.is_ok();
            (none, enough) = if ends { (none, steps) } else { (steps, enough) };
        }
        enough
    };
    // Of the calls alone: what is run before them is counted otherwise in compiled code.
    let [off, _, always] = ALL.map(|jit| fewest(jit, 4000) - fewest(jit, 2000));
    assert_eq!(off, always, "steps");
}

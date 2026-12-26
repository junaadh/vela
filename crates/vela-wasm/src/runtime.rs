//! One runtime of a page: the program it ran last, what that did, and its callbacks.

use serde::Deserialize;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;
use vela::diagnostic::{self, Style};
use vela::{Cx, Error, ErrorKind, Function, Limits, Persistent, Program, Rt, Run, Throw};

/// What a program's code is shown as in reports.
const SCRIPT: &str = "script.ts";
/// Runs before every program: see `console.ts`. The compiler knows the name.
const SETUP: &str = "node:internal/bootstrap/node";

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// TypeScript modules that programs can import, by the exact specifier.
    modules: BTreeMap<String, String>,
    limits: Bounds,
}

/// What a program may use. Each run and each call has all of it again, but for the heap
/// and the callbacks, which are the program's.
#[derive(Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Bounds {
    steps: u64,
    heap_bytes: usize,
    call_depth: usize,
    effects: usize,
    effect_bytes: usize,
    callbacks: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self { modules: BTreeMap::new(), limits: Bounds::default() }
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            steps: 10_000_000,
            heap_bytes: 16 << 20,
            call_depth: 5_000,
            effects: 10_000,
            effect_bytes: 1 << 20,
            callbacks: 1_024,
        }
    }
}

/// What `vela:host` works on.
#[derive(Default)]
struct State {
    input: String,
    /// The effects so far, as the elements of a JSON array.
    effects: String,
    count: usize,
    bytes: usize,
    /// The id of the last callback, which no program had before: a call of one that is gone
    /// finds nothing.
    last_id: u32,
    /// `host.ts`'s functions that call a callback and forget one.
    entry: Option<(Persistent<Function>, Persistent<Function>)>,
    /// The limit the program went over. It ends the run, whatever the program caught.
    exceeded: Option<String>,
}

impl State {
    fn exceed(&mut self, message: String) -> Throw {
        let error = Throw::Error { kind: ErrorKind::RangeError, message: message.clone() };
        self.exceeded.get_or_insert(message);
        error
    }
}

/// How a run or a call ended.
#[derive(Clone, Copy)]
enum Outcome {
    Ok,
    /// The program does not compile.
    Compile,
    /// It threw, or went over a limit.
    Fault,
    /// The host asked for something that makes no sense.
    Error,
    /// The callback is gone.
    Stale,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Compile => "compile",
            Outcome::Fault => "fault",
            Outcome::Error => "error",
            Outcome::Stale => "stale",
        }
    }
}

#[derive(Clone, Copy)]
pub enum View {
    Ir,
    Bytecode,
    Lints,
}

const STYLE: Style = Style { color: true, errors: diagnostic::Errors::Detailed, quiet: false };

pub struct Runtime {
    rt: Rt,
    bounds: Bounds,
    state: Rc<RefCell<State>>,
    program: Option<Kept>,
}

struct Kept {
    program: Program,
    /// Its last top-level `await` settled, and how was reported.
    settled: bool,
}

impl Runtime {
    pub fn new(config: &str) -> Result<Self, Error> {
        let Config { modules, limits: bounds } = serde_json::from_str(config)?;
        let state = Rc::new(RefCell::new(State::default()));
        let mut rt = Rt::new();
        rt.set_limits(Limits { steps: bounds.steps, call_depth: bounds.call_depth, heap_bytes: bounds.heap_bytes });
        register(&mut rt, &state, bounds)?;
        rt.add_source("vela:host", include_str!("host.ts"));
        rt.add_source(SETUP, include_str!("console.ts"));
        for (name, text) in modules {
            rt.add_source(name, text);
        }
        Ok(Self { rt, bounds, state, program: None })
    }

    /// Runs `source` in a new realm: the program before it and its callbacks are gone.
    /// The result is JSON.
    pub fn run(&mut self, source: &str, input: &str) -> String {
        if let Err(message) = self.begin(input) {
            return self.finish(Outcome::Error, message);
        }
        self.drop_program();
        let compiled = match self.rt.compile_source(SCRIPT.as_ref(), source) {
            Ok(compiled) => compiled,
            Err(error) => {
                let report = self.lints() + &self.rt.render(&error, STYLE);
                return self.finish(Outcome::Compile, report);
            }
        };
        let lints = self.lints();
        let program = match self.rt.link(compiled) {
            Ok(program) => program,
            Err(error) => return self.finish(Outcome::Error, self.rt.render(&error, STYLE)),
        };
        let kept = self.program.insert(Kept { program, settled: false });
        let result = self.rt.start(&kept.program).and_then(|mut run| {
            let jobs = run.run_jobs();
            settle(&run, &mut kept.settled, jobs.map(|()| true))
        });
        self.end(result, lints)
    }

    /// Calls callback `id` of the program that ran last with `args`, a JSON array.
    pub fn dispatch(&mut self, id: u32, input: &str, args: &str) -> String {
        if let Err(message) = self.begin(input) {
            return self.finish(Outcome::Error, message);
        }
        if !matches!(serde_json::from_str(args), Ok(serde_json::Value::Array(_))) {
            return self.finish(Outcome::Error, "the arguments of a callback must be a JSON array".into());
        }
        let Some(kept) = &mut self.program else {
            return self.finish(Outcome::Stale, String::new());
        };
        let state = &self.state;
        let result = self.rt.resume(&kept.program).and_then(|mut run| {
            let call = run.enter(|cx| state.borrow().entry.as_ref().map(|(call, _)| call.get(cx)).transpose())??;
            let found = match call {
                Some(call) => run.call(call, (f64::from(id), args)),
                None => Ok(false),
            };
            settle(&run, &mut kept.settled, found)
        });
        self.end(result, String::new())
    }

    /// Forgets callback `id`.
    pub fn release(&mut self, id: u32) {
        let Some(kept) = &self.program else { return };
        let Ok(mut run) = self.rt.resume(&kept.program) else { return };
        let forget = run.enter(|cx| self.state.borrow().entry.as_ref().map(|(_, forget)| forget.get(cx)).transpose());
        if let Ok(Ok(Some(forget))) = forget {
            // It only deletes a key: nothing of the program's runs.
            let _ = run.call::<vela::JsValue>(forget, (f64::from(id),));
        }
    }

    /// What `source` compiles to, without the modules it imports: JSON.
    pub fn inspect(&mut self, source: &str, view: View) -> String {
        let (ok, text) = match self.listing(source, view) {
            Ok(text) => (true, text),
            Err(error) => (false, self.lints() + &self.rt.render(&error, STYLE)),
        };
        format!("{{\"ok\":{ok},\"text\":{}}}", quote(&text))
    }

    fn listing(&self, source: &str, view: View) -> Result<String, Error> {
        let mut compiled = self.rt.compile_source(SCRIPT.as_ref(), source)?;
        let lints = self.lints();
        let own = |function: &vela_ir::Function| function.file.ends_with(SCRIPT);
        Ok(match view {
            View::Lints => lints,
            View::Ir => {
                compiled.module.functions.retain(own);
                vela_ir::text::print(&compiled.module)
            }
            View::Bytecode => {
                let wanted: Vec<bool> = compiled.module.functions.iter().map(own).collect();
                let program = self.rt.link(compiled)?;
                let before = program.function_count() - wanted.len();
                program.disassemble_functions(&|index| index.checked_sub(before).is_some_and(|index| wanted[index]))
            }
        })
    }

    /// The reports of the last compile's lints.
    fn lints(&self) -> String {
        self.rt.take_diagnostics().iter().fold(String::new(), |mut out, lint| {
            let _ = writeln!(out, "{}\n", diagnostic::render_lint(lint, STYLE));
            out
        })
    }

    fn begin(&mut self, input: &str) -> Result<(), String> {
        let input = if input.is_empty() { "null" } else { input };
        if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(input) {
            return Err(format!("the input is not JSON: {error}"));
        }
        let mut state = self.state.borrow_mut();
        state.input = input.to_owned();
        state.effects.clear();
        (state.count, state.bytes, state.exceeded) = (0, 0, None);
        Ok(())
    }

    fn drop_program(&mut self) {
        let entry = self.state.borrow_mut().entry.take();
        if let Some(kept) = self.program.take() {
            drop(entry);
            // What was kept for the host is freed while the heap it is in is still there.
            let _ = self.rt.resume(&kept.program).and_then(|mut run| run.enter(|_| ()));
        }
    }

    fn end(&mut self, result: Result<bool, Error>, mut report: String) -> String {
        let exceeded = self.state.borrow_mut().exceeded.take();
        let outcome = match (result, exceeded) {
            (Ok(_), Some(limit)) => {
                report += &self.rt.render(&limit.into(), STYLE);
                Outcome::Fault
            }
            (Err(error), _) => {
                report += &self.rt.render(&error, STYLE);
                Outcome::Fault
            }
            (Ok(true), None) => Outcome::Ok,
            (Ok(false), None) => Outcome::Stale,
        };
        self.finish(outcome, report)
    }

    fn finish(&self, outcome: Outcome, report: String) -> String {
        let mut state = self.state.borrow_mut();
        let effects = std::mem::take(&mut state.effects);
        format!("{{\"outcome\":\"{}\",\"report\":{},\"effects\":[{effects}]}}", outcome.name(), quote(&report))
    }

    #[cfg(test)]
    fn callbacks_allowed(&self) -> usize {
        self.bounds.callbacks
    }
}

/// `result`, or once the last top-level `await` is over, the error that ended the program, if
/// one did. One that still waits is no error, as a callback can settle it.
fn settle(run: &Run<'_>, settled: &mut bool, result: Result<bool, Error>) -> Result<bool, Error> {
    if !*settled && !run.unsettled()? {
        *settled = true;
        if result.is_ok() {
            run.ended()?;
        }
    }
    result
}

fn quote(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The native half of `vela:host`: a source module's import of its own name, so programs
/// cannot reach it.
fn register(rt: &mut Rt, state: &Rc<RefCell<State>>, bounds: Bounds) -> Result<(), Error> {
    let [recording, reading, naming, starting] = std::array::from_fn(|_| state.clone());
    rt.module("vela:host")
        .function("record", move |name: String, args: String, callback: f64| -> Result<(), Throw> {
            let mut state = recording.borrow_mut();
            let bytes = state.bytes + name.len() + args.len();
            if state.count == bounds.effects {
                return Err(state.exceed(format!("effect limit exceeded: at most {} for each run", bounds.effects)));
            }
            if bytes > bounds.effect_bytes {
                return Err(state.exceed(format!("effect limit exceeded: at most {} bytes for each run", bounds.effect_bytes)));
            }
            (state.count, state.bytes) = (state.count + 1, bytes);
            let comma = if state.effects.is_empty() { "" } else { "," };
            let name = quote(&name);
            let _ = write!(state.effects, "{comma}{{\"fn\":{name},\"args\":{args}");
            if callback > 0.0 {
                let _ = write!(state.effects, ",\"callback\":{callback}");
            }
            state.effects.push('}');
            Ok(())
        })?
        .function("input", move || reading.borrow().input.clone())?
        .function("nextId", move |kept: f64| -> Result<f64, Throw> {
            let mut state = naming.borrow_mut();
            if kept >= bounds.callbacks as f64 {
                return Err(state.exceed(format!("callback limit exceeded: at most {} at once", bounds.callbacks)));
            }
            state.last_id += 1;
            Ok(f64::from(state.last_id))
        })?
        .function("ready", move |_: &mut Cx, call: Persistent<Function>, forget: Persistent<Function>| {
            starting.borrow_mut().entry = Some((call, forget));
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn runtime(config: Value) -> Runtime {
        Runtime::new(&config.to_string()).unwrap()
    }

    fn run(rt: &mut Runtime, source: &str) -> Value {
        serde_json::from_str(&rt.run(source, "")).unwrap()
    }

    fn call(rt: &mut Runtime, id: &Value, args: Value) -> Value {
        serde_json::from_str(&rt.dispatch(id.as_u64().unwrap() as u32, "", &args.to_string())).unwrap()
    }

    fn lines(result: &Value) -> Vec<&str> {
        let effects = result["effects"].as_array().unwrap();
        effects.iter().filter(|e| e["fn"] == "console.log").map(|e| e["args"][0].as_str().unwrap()).collect()
    }

    const TIME: &str = "import { emit } from 'vela:host'; export const sleep = (ms: number) => new Promise<void>((done) => emit('time.after', ms, done));";

    #[test]
    fn effects_have_json_arguments_and_a_callback() {
        let mut rt = runtime(json!({}));
        let source = "import { emit, input } from 'vela:host'; emit('a', 1, 'x\\n', [null], { b: true }); emit('on', 'key', (k: string, n: number) => emit('got', k, n, input()));";
        let result = run(&mut rt, source);
        assert_eq!(result["outcome"], "ok", "{result}");
        assert_eq!(result["effects"][0], json!({ "fn": "a", "args": [1, "x\n", [null], { "b": true }] }));
        assert_eq!(result["effects"][1]["args"], json!(["key"]));
        let id = &result["effects"][1]["callback"];
        let result: Value = serde_json::from_str(&rt.dispatch(id.as_u64().unwrap() as u32, "{\"t\":5}", "[\"q\",2]")).unwrap();
        assert_eq!(result["effects"], json!([{ "fn": "got", "args": ["q", 2, { "t": 5 }] }]));
        rt.release(id.as_u64().unwrap() as u32);
        assert_eq!(call(&mut rt, id, json!([]))["outcome"], "stale");
        assert_eq!(rt.callbacks_allowed(), 1_024);
    }

    #[test]
    fn a_top_level_await_goes_on_in_a_later_call() {
        let mut rt = runtime(json!({ "modules": { "site/time": TIME } }));
        let source = "import { sleep } from 'site/time'; console.log('a'); await sleep(500); console.log('b'); await sleep(5); throw new Error('end');";
        let first = run(&mut rt, source);
        assert_eq!((&first["outcome"], lines(&first)), (&json!("ok"), vec!["a"]), "{first}");
        assert_eq!(first["effects"][1]["args"], json!([500]));
        let second = call(&mut rt, &first["effects"][1]["callback"], json!([]));
        assert_eq!((&second["outcome"], lines(&second)), (&json!("ok"), vec!["b"]), "{second}");
        let third = call(&mut rt, &second["effects"][1]["callback"], json!([]));
        assert_eq!(third["outcome"], "fault");
        assert!(third["report"].as_str().unwrap().contains("end"), "{third}");
        // Told once.
        let after = call(&mut rt, &second["effects"][1]["callback"], json!([]));
        assert_eq!(after["outcome"], "ok", "{after}");
    }

    #[test]
    fn a_new_run_drops_the_program_before_it() {
        let mut rt = runtime(json!({}));
        let source = "import { emit } from 'vela:host'; (globalThis as any).n = ((globalThis as any).n ?? 0) + 1; emit('n', (globalThis as any).n, () => {});";
        let first = run(&mut rt, source);
        let second = run(&mut rt, source);
        assert_eq!(second["effects"][0]["args"], json!([1]));
        assert_ne!(first["effects"][0]["callback"], second["effects"][0]["callback"]);
        assert_eq!(call(&mut rt, &first["effects"][0]["callback"], json!([]))["outcome"], "stale");
        assert_eq!(call(&mut rt, &second["effects"][0]["callback"], json!([]))["outcome"], "ok");
    }

    #[test]
    fn limits_end_a_run_and_the_next_one_works() {
        let mut rt = runtime(json!({ "limits": { "steps": 200_000, "heapBytes": 8 << 20, "effects": 5, "callbacks": 2 } }));
        for source in [
            "for (;;) {}",
            "const a: unknown[] = []; for (;;) a.push(new Array(1000).fill(1.5));",
            "const f = (): number => 1 + f(); f();",
            "for (let i = 0; i < 9; i++) try { console.log(i); } catch {}",
            "import { emit } from 'vela:host'; for (let i = 0; i < 3; i++) try { emit('x', () => {}); } catch {}",
            "Promise.reject(new Error('nobody'));",
            "await Promise.reject(new Error('top'));",
            "null!.x;",
            "/^(a+)+$/.test('a'.repeat(40) + '!');",
            "/a*a*a*a*a*b/.test('a'.repeat(3000));",
            "/a*b/.test('a'.repeat(500_000));",
            // The work is inside the lookahead, and no one character rules the places out.
            "/(?=a*[bc])/.test('a'.repeat(100_000));",
            "'x'.replace(/x/, 'y'); /^(?:a|b)*?c/.exec('ab'.repeat(500_000));",
            "new ArrayBuffer(2 ** 30);",
            "new ArrayBuffer(8, { maxByteLength: 2 ** 30 }).resize(2 ** 30);",
        ] {
            let result = run(&mut rt, source);
            assert_eq!(result["outcome"], "fault", "{source}: {result}");
            assert_ne!(result["report"], "", "{source}");
            assert_eq!(lines(&run(&mut rt, "console.log('fine')")), ["fine"], "after {source}");
        }
    }

    #[test]
    fn a_callback_has_all_its_steps_and_can_fail_alone() {
        let mut rt = runtime(json!({ "limits": { "steps": 100_000 } }));
        let first = run(&mut rt, "import { emit } from 'vela:host'; let n = 0; emit('go', (bad: boolean) => { for (let i = 0; i < 60_000; i++) n++; while (bad) {} console.log(n); });");
        let id = &first["effects"][0]["callback"];
        assert_eq!(lines(&call(&mut rt, id, json!([false]))), ["60000"]);
        assert_eq!(call(&mut rt, id, json!([true]))["outcome"], "fault");
        let after = call(&mut rt, id, json!([false]));
        assert_eq!(lines(&after), ["180000"], "{after}");
    }

    #[test]
    fn what_does_not_compile_is_shown() {
        let mut rt = runtime(json!({}));
        // What a program's last expression is, is not asked for.
        assert_eq!(run(&mut rt, &("[".repeat(200) + &"]".repeat(200)))["outcome"], "ok");
        let result = run(&mut rt, "const = 1;");
        assert_eq!(result["outcome"], "compile");
        assert!(result["report"].as_str().unwrap().contains("script.ts"), "{result}");
        assert_eq!(run(&mut rt, "import 'site/none';")["outcome"], "compile");
    }

    #[test]
    fn bad_requests_are_errors() {
        assert!(Runtime::new("{").is_err());
        assert!(Runtime::new("{\"module\":{}}").is_err());
        let mut rt = runtime(json!({}));
        assert!(rt.run("", "{").contains("\"outcome\":\"error\""));
        assert!(rt.dispatch(1, "", "[]").contains("\"outcome\":\"stale\""));
        assert!(rt.dispatch(1, "", "{}").contains("\"outcome\":\"error\""));
    }

    #[test]
    fn modules_named_tsx_have_jsx() {
        const RUNTIME: &str = "export const Fragment = 'fragment'; export const jsx = (type: any, props: any, key?: any) => typeof type === 'function' ? type(props) : { type, key, ...props }; export const jsxs = jsx;";
        const PAGE: &str = "type Props = { name: string; children?: unknown }; const Box = ({ name, children }: Props) => <b title={name}>{children}</b>; const same = <T,>(x: T): T => x; export default function Page() { return <><Box name=\"n\" key=\"k\">hi</Box><i>{same(1 < 2)}</i></>; }";
        let modules = json!({ "react/jsx-runtime": RUNTIME, "./Page.tsx": PAGE, "./cast.ts": "export const n = <number>(1 as unknown);" });
        let mut rt = runtime(json!({ "modules": modules }));
        let result = run(&mut rt, "import Page from './Page.tsx'; import { n } from './cast.ts'; console.log(JSON.stringify(Page()), n);");
        assert_eq!(
            lines(&result),
            ["{\"type\":\"fragment\",\"children\":[{\"type\":\"b\",\"title\":\"n\",\"children\":\"hi\"},{\"type\":\"i\",\"children\":true}]} 1"],
            "{result}"
        );
        let mut rt = runtime(json!({ "modules": { "./Bad.tsx": "export default <b></i>;" } }));
        let result = run(&mut rt, "import './Bad.tsx';");
        assert_eq!(result["outcome"], "compile");
        assert!(result["report"].as_str().unwrap().contains("./Bad.tsx:1"), "{result}");
    }

    #[test]
    fn listings_are_of_the_script_alone() {
        let mut rt = runtime(json!({ "modules": { "site/time": TIME } }));
        let source = "import { sleep } from 'site/time'; function twice(n: number) { return n * 2; } await sleep(twice(4));";
        for view in [View::Ir, View::Bytecode] {
            let result: Value = serde_json::from_str(&rt.inspect(source, view)).unwrap();
            let text = result["text"].as_str().unwrap();
            assert!(result["ok"] == true && text.contains("twice") && !text.contains("time.after"), "{text}");
            assert!(text.len() < 20_000, "{}", text.len());
        }
        let bad: Value = serde_json::from_str(&rt.inspect("let let = 1", View::Ir)).unwrap();
        assert_eq!(bad["ok"], false);
    }

    #[test]
    fn the_console_shows_values_as_node_does() {
        let mut rt = runtime(json!({}));
        let result = run(&mut rt, r#"console.log("a", 1, -0, [1, "b", , null], { x: { y: [] }, "a-b": 2n }, new Map([[1, { z: 1 }]]), new Set(["q"]), () => {}, Symbol("s"), undefined);
class P { x = 1 } console.log(new P(), "it's", ["it's"]);"#);
        assert_eq!(
            lines(&result),
            [
                "a 1 -0 [ 1, 'b', <1 empty item>, null ] { x: { y: [] }, 'a-b': 2n } Map(1) { 1 => { z: 1 } } Set(1) { 'q' } [Function (anonymous)] Symbol(s) undefined",
                "P { x: 1 } it's [ \"it's\" ]"
            ],
            "{result}"
        );
    }
}

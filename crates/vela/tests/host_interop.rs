//! The rest of the interop: typed array slices as parameters, class objects borrowed by
//! `#[vela::function]`s, async methods, and generic objects and classes.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use vela::prelude::*;
use vela::{Rt, Value};

/// Scales samples in place: the elements are borrowed, not copied.
#[vela::function]
fn normalize(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    if peak > 0.0 {
        samples.iter_mut().for_each(|s| *s /= peak);
    }
}

/// Two borrows at once.
#[vela::function]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// With `cx` too, the elements are copied in and written back.
#[vela::function]
fn fill_from(cx: &mut Cx, out: &mut [u8], from: Object) -> Result<(), Throw> {
    let start: u8 = from.get(cx, "start")?;
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = start.wrapping_add(i as u8);
    }
    Ok(())
}

/// Two writable slices are copied too.
#[vela::function]
fn swap_halves(left: &mut [i32], right: &mut [i32]) {
    left.swap_with_slice(right);
}

/// Slices of other types still take arrays.
#[vela::function]
fn shout(words: &[String], sep: &str) -> String {
    words.join(sep).to_uppercase()
}

#[vela::class]
struct Account {
    balance: f64,
}

#[vela::methods]
impl Account {
    #[vela(constructor)]
    pub fn new(balance: f64) -> Account {
        Account { balance }
    }

    #[vela(getter)]
    pub fn balance(&self) -> f64 {
        self.balance
    }

    /// A method taking bytes in place.
    pub fn deposit_all(&mut self, amounts: &[u16]) -> f64 {
        self.balance += amounts.iter().map(|&a| f64::from(a)).sum::<f64>();
        self.balance
    }
}

/// Class objects borrowed by a free function.
#[vela::function]
fn transfer(from: &mut Account, to: &mut Account, amount: f64) -> Result<f64, String> {
    if from.balance < amount {
        return Err(format!("only {} left", from.balance));
    }
    from.balance -= amount;
    to.balance += amount;
    Ok(to.balance)
}

#[vela::function]
fn total(accounts: Vec<f64>, extra: &Account) -> f64 {
    accounts.iter().sum::<f64>() + extra.balance
}

/// A client whose clones share their count.
#[vela::class]
#[derive(Clone)]
struct Client {
    base: String,
    #[vela(skip)]
    calls: Rc<Cell<u32>>,
}

#[vela::methods]
impl Client {
    #[vela(constructor)]
    pub fn new(base: String) -> Client {
        Client {
            base,
            calls: Rc::new(Cell::new(0)),
        }
    }

    /// Answers after a turn of the loop.
    pub async fn fetch(&self, path: String) -> String {
        Yield(false).await;
        self.calls.set(self.calls.get() + 1);
        format!("{}/{} #{}", self.base, path, self.calls.get())
    }

    pub async fn fail(&self, why: String) -> Result<u32, String> {
        Yield(false).await;
        Err(why)
    }

    pub async fn sum(&self, values: &[f64]) -> f64 {
        Yield(false).await;
        values.iter().sum()
    }

    pub async fn version() -> String {
        "1.0".into()
    }

    /// The other kind: settled through a Resolver.
    pub fn later(&self, resolver: Resolver<String>) {
        resolver.resolve(format!("later from {}", self.base));
    }

    #[vela(getter)]
    pub fn calls(&self) -> u32 {
        self.calls.get()
    }
}

/// Pending once, then ready: a future that takes a turn of the loop.
struct Yield(bool);

impl std::future::Future for Yield {
    type Output = ();
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}

/// One page of results.
#[vela::object]
#[derive(Debug, PartialEq)]
struct Page<T> {
    items: Vec<T>,
    total: u32,
    next: Option<Box<Page<T>>>,
}

#[vela::object]
#[derive(Debug, PartialEq)]
enum Reply<T, E> {
    Done { value: T },
    Failed { error: E },
}

#[vela::object]
struct Labeled<T>(HashMap<String, T>);

#[vela::function]
fn page_of(words: Vec<String>) -> Page<String> {
    let total = words.len() as u32;
    Page {
        items: words,
        total,
        next: Some(Box::new(Page {
            items: vec!["more".into()],
            total: 1,
            next: None,
        })),
    }
}

#[vela::function]
fn sum_page(page: Page<f64>) -> Reply<f64, String> {
    if page.items.is_empty() {
        Reply::Failed {
            error: "empty".into(),
        }
    } else {
        Reply::Done {
            value: page.items.iter().sum::<f64>()
                + page.next.map_or(0.0, |next| next.items.iter().sum()),
        }
    }
}

#[vela::function]
fn biggest(labeled: Labeled<u32>) -> Option<String> {
    labeled
        .0
        .into_iter()
        .max_by_key(|(_, v)| *v)
        .map(|(k, _)| k)
}

/// A stack of anything that crosses.
#[vela::class]
struct Stack<T> {
    #[vela(skip)]
    items: Vec<T>,
}

#[vela::methods]
impl<T: FromJs + IntoJs + Clone> Stack<T> {
    #[vela(constructor)]
    pub fn new() -> Stack<T> {
        Stack { items: Vec::new() }
    }

    pub fn push(&mut self, item: T) -> u32 {
        self.items.push(item);
        self.items.len() as u32
    }

    pub fn pop(&mut self) -> Option<T> {
        self.items.pop()
    }

    pub fn peek(&self) -> Option<T> {
        self.items.last().cloned()
    }
}

#[vela::function]
fn numbers(values: Vec<f64>) -> Stack<f64> {
    Stack { items: values }
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    rt.module("app")
        .functions(vela::functions![
            normalize,
            dot,
            fill_from,
            swap_halves,
            shout,
            transfer,
            total,
            page_of,
            sum_page,
            biggest,
            numbers
        ])
        .unwrap()
        .class::<Account>()
        .unwrap()
        .class::<Client>()
        .unwrap()
        .class_as::<Stack<f64>>("NumberStack")
        .unwrap()
        .class_as::<Stack<String>>("TextStack")
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, String> {
    rt().run_source("main.ts", source)
        .map_err(|error| error.to_string())
}

#[test]
fn typed_array_slices() {
    let source = r#"
        import { normalize, dot, fillFrom, swapHalves, shout, Account } from "app";
        const samples = new Float32Array([1, -4, 2, 0]);
        normalize(samples.subarray(1));
        const bytes = new Uint8Array(4);
        fillFrom(bytes, { start: 254 });
        const left = new Int32Array([1, 2]), right = new Int32Array([3, 4]);
        swapHalves(left, right);
        const account = new Account(1);
        [
          samples.join(),
          dot(new Float64Array([1, 2, 3]), new Float64Array([4, 5, 6])),
          bytes.join(),
          left.join() + "|" + right.join(),
          shout(["a", "b"], "-"),
          account.depositAll(new Uint16Array([10, 20])),
        ].join(" ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from("1,-1,0.5,0 32 254,255,0,1 3,4|1,2 A-B 31")
    );
    let wrong = run(r#"import { dot } from "app"; dot([1], new Float64Array(1));"#).unwrap_err();
    assert!(
        wrong.contains("must be an instance of Float64Array"),
        "{wrong}"
    );
}

#[test]
fn class_arguments_in_functions() {
    let source = r#"
        import { transfer, total, Account } from "app";
        const a = new Account(100), b = new Account(5);
        const out = [String(transfer(a, b, 30)), String(a.balance), String(b.balance), String(total([1, 2], a))];
        try { transfer(b, a, 1000); } catch (e) { out.push((e as Error).message); }
        try { transfer(a, a, 1); } catch (e) { out.push((e as Error).message); }
        try { transfer({} as Account, a, 1); } catch (e) { out.push((e as Error).message); }
        out.join(" | ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from(
            "35 | 70 | 35 | 73 | only 35 left | this Account is already in use by the call: pass another one | \
             The \"from\" argument must be an instance of Account. Received an instance of Object"
        )
    );
}

#[test]
fn wrong_arguments_are_described_as_node_describes_them() {
    let source = r#"
        import { transfer, Account } from "app";
        class Foo {}
        const a = new Account(1);
        const values: unknown[] = [
            new Foo(), [], new Map(), Object.create(null), Object.assign(Object.create(null), { a: 1 }),
            function bar() {}, Symbol("s"), Symbol(), -0, "a'b", "x".repeat(28), "x".repeat(29), 5n,
        ];
        values.map((value) => {
            try { transfer(value as Account, a, 1); return "ok"; } catch (e) { return (e as Error).message.replace(/^.*Received /, ""); }
        }).join(" | ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from(
            "an instance of Foo | an instance of Array | an instance of Map | [Object: null prototype] {} | \
             [Object: null prototype] | function bar | type symbol (Symbol(s)) | type symbol (Symbol()) | \
             type number (-0) | type string (\"a'b\") | type string ('xxxxxxxxxxxxxxxxxxxxxxxxxxxx') | \
             type string ('xxxxxxxxxxxxxxxxxxxxxxxxx...') | type bigint (5n)"
        )
    );
}

#[test]
fn host_functions_as_values() {
    let source = r#"
        import { shout, dot } from "app";
        const call = (fn: Function, ...args: unknown[]) => fn(...args);
        const f = shout;
        [
            String(f === shout),
            typeof shout,
            shout.name,
            call(shout, ["a", "b"], "-"),
            String(call(dot, new Float64Array([1, 2]), new Float64Array([3, 4]))),
            [["x", "y"]].map((xs) => f(xs, "+")).join(),
        ].join(" ");
    "#;
    assert_eq!(run(source).unwrap(), Value::from("true function shout A-B 11 X+Y"));
}

#[test]
fn async_methods() {
    let source = r#"
        import { Client } from "app";
        const client = new Client("https://x");
        const out: string[] = [];
        async function main() {
            const [a, b] = await Promise.all([client.fetch("a"), client.fetch("b")]);
            out.push(a, b, String(client.calls));
            try { await client.fail("nope"); } catch (e) { out.push((e as Error).message); }
            out.push(String(await client.sum(new Float64Array([1.5, 2]))));
            out.push(await Client.version(), await client.later());
            try { await Client.prototype.fetch.call({}, "x"); } catch (e) { out.push((e as Error).message); }
        }
        main();
        out;
    "#;
    let expected: Vec<Value> = [
        "https://x/a #1",
        "https://x/b #2",
        "2",
        "nope",
        "3.5",
        "1.0",
        "later from https://x",
        "Illegal invocation",
    ]
    .iter()
    .map(|&s| Value::from(s))
    .collect();
    assert_eq!(run(source).unwrap(), Value::Array(expected));
}

#[test]
fn generic_objects() {
    let source = r#"
        import { pageOf, sumPage, biggest } from "app";
        const page = pageOf(["x", "y"]);
        [
          page.items.join(), page.total, page.next.items.join(), page.next.next,
          JSON_like(sumPage({ items: [1, 2], total: 2, next: { items: [10], total: 1 } })),
          JSON_like(sumPage({ items: [], total: 0 })),
          biggest({ a: 1, b: 7, c: 3 }),
        ].join(" ");
        function JSON_like(o: object) { return Object.entries(o).join("/"); }
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from("x,y 2 more  type,Done/value,13 type,Failed/error,empty b")
    );
    let wrong =
        run(r#"import { sumPage } from "app"; sumPage({ items: ["a"], total: 1 });"#).unwrap_err();
    assert!(wrong.contains("\"page.items[0]\""), "{wrong}");
}

#[test]
fn generic_classes() {
    let source = r#"
        import { NumberStack, TextStack, numbers } from "app";
        const n = new NumberStack();
        n.push(1); n.push(2.5);
        const t = new TextStack();
        t.push("a");
        const made = numbers([7, 8]);
        const out = [n.pop(), n.peek(), t.peek(), String(t.pop()), String(t.pop()), made.pop(), String(made instanceof NumberStack)];
        try { t.push(3 as any); } catch (e) { out.push((e as Error).message); }
        out.join(" ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from(
            "2.5 1 a a undefined 8 true The \"item\" argument must be of type string. Received type number (3)"
        )
    );
}

#[test]
fn declarations() {
    let declaration = rt().declaration("app").unwrap();
    for wanted in [
        "(samples: Float32Array): void",
        "(a: Float64Array, b: Float64Array): number",
        "(out: Uint8Array, from: object): void",
        "(words: string[], sep: string): string",
        "(from: Account, to: Account, amount: number): number",
        "interface Page<T> {",
        "next?: Page<T>;",
        "(words: string[]): Page<string>",
        "(page: Page<number>): Reply<number, string>",
        "type Reply<T, E> =",
        "type Labeled<T> = Record<string, T>;",
        "fetch(path: string): Promise<string>;",
        "sum(values: Float64Array): Promise<number>;",
        "static version(): Promise<string>;",
        "later(): Promise<string>;",
        "export class NumberStack {",
        "push(item: number): number;",
        "export class TextStack {",
        "peek(): string | undefined;",
        "(values: number[]): NumberStack;",
        "depositAll(amounts: Uint16Array): number;",
    ] {
        assert!(declaration.contains(wanted), "{wanted} in\n{declaration}");
    }
}

#[test]
fn host_module_namespaces() {
    // A host module of functions only: `import * as` and `import()` give the same
    // sealed namespace object, a function per export.
    let mut rt = Rt::new();
    rt.module("math")
        .function("twice", |x: f64| x * 2.0)
        .unwrap()
        .function("greet", |name: &str| format!("hi {name}"))
        .unwrap();
    let source = r#"
        import * as m from "math";
        const d: any = await import("math");
        [
            Object.keys(m).join(), String(d === m), m.twice(4), d.greet("x"), m[Symbol.toStringTag],
            String(Object.isExtensible(m)), [1, 2].map(m.twice).join(), m.greet.name,
        ].join(" ");
    "#;
    assert_eq!(
        rt.run_source(std::path::Path::new("main.ts"), source).map_err(|error| error.to_string()),
        Ok(Value::from("greet,twice true 8 hi x Module false 2,4 greet"))
    );
}

#[test]
fn host_functions_through_two_modules() {
    // A host function passed on by one module and again by another stays in the namespace.
    let dir = std::env::temp_dir().join(format!("vela-host-reexports-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in [
        ("a.ts", r#"export { twice } from "math"; import { greet } from "math"; export { greet };"#),
        ("star.ts", r#"export * from "./a.ts";"#),
        ("named.ts", r#"export { twice, greet as hello } from "./a.ts";"#),
        ("deferred.ts", r#"export { twice } from "math";"#),
        ("main.ts", r#"
            // Loaded before anything asks for its namespace, which a later import then does.
            import { twice } from "./deferred.ts";
            const later: any = await import(["./deferred.ts"].join(""));
            import * as star from "./star.ts";
            import * as named from "./named.ts";
            import * as one from "./a.ts";
            const d: any = await import("./star.ts");
            [
                Object.keys(one).join(), Object.keys(star).join(), Object.keys(named).join(),
                star.twice(2), named.hello("x"), later.twice(twice(4)), Object.keys(later).join(), d.greet("y"), [1].map(star.twice).join(),
            ].join(" ");
        "#),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let mut rt = Rt::new();
    rt.module("math")
        .function("twice", |x: f64| x * 2.0)
        .unwrap()
        .function("greet", |name: &str| format!("hi {name}"))
        .unwrap();
    let main = dir.join("main.ts");
    let source = std::fs::read_to_string(&main).unwrap();
    let result = rt.run_source(&main, &source).map_err(|error| error.to_string());
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(result, Ok(Value::from("greet,twice greet,twice hello,twice 4 hi x 16 twice hi y 2")));
}

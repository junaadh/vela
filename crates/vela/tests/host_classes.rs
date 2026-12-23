//! `#[vela::class]` and `#[vela::methods]`: Rust values JavaScript holds as objects of a
//! class, with their TypeScript declarations.

use std::cell::Cell;
use std::rc::Rc;
use vela::{Rt, Value};

/// Counts things.
#[vela::class]
#[derive(Debug)]
struct Counter {
    count: u32,
    step: u32,
}

#[vela::methods]
impl Counter {
    /// A counter from `start`.
    #[vela(constructor)]
    pub fn new(start: u32) -> Counter {
        Counter {
            count: start,
            step: 1,
        }
    }

    /// Counts one step: the new count.
    pub fn increment(&mut self) -> u32 {
        self.count += self.step;
        self.count
    }

    pub fn add_all(&mut self, values: Vec<u32>) -> u32 {
        self.count += values.iter().sum::<u32>();
        self.count
    }

    #[vela(getter)]
    pub fn count(&self) -> u32 {
        self.count
    }

    #[vela(getter)]
    pub fn step(&self) -> u32 {
        self.step
    }

    #[vela(setter)]
    pub fn set_step(&mut self, step: u32) {
        self.step = step;
    }

    /// Takes the other counter's count.
    pub fn absorb(&mut self, other: &mut Counter) -> u32 {
        self.count += other.count;
        other.count = 0;
        self.count
    }

    pub fn label(&self, prefix: &str) -> String {
        format!("{prefix}{}", self.count)
    }

    /// A counter at zero.
    pub fn zero() -> Counter {
        Counter { count: 0, step: 1 }
    }

    pub fn checked(start: f64) -> Result<Counter, String> {
        if start < 0.0 {
            Err(format!("a count is never negative: {start}"))
        } else {
            Ok(Counter {
                count: start as u32,
                step: 1,
            })
        }
    }

    #[allow(dead_code)]
    fn private_helper(&self) -> u32 {
        self.count
    }
}

/// A handle no script can make: only the host hands them out.
#[vela::class]
struct Token {
    id: u32,
    #[vela(skip)]
    dropped: Rc<Cell<u32>>,
}

impl Drop for Token {
    fn drop(&mut self) {
        self.dropped.set(self.dropped.get() + 1);
    }
}

#[vela::methods]
impl Token {
    #[vela(getter)]
    pub fn id(&self) -> u32 {
        self.id
    }
}

fn rt(dropped: Rc<Cell<u32>>) -> Rt {
    let mut rt = Rt::new();
    let next = Cell::new(0);
    rt.module("app")
        .class::<Counter>()
        .unwrap()
        .class::<Token>()
        .unwrap()
        .function("double", |x: f64| x * 2.0)
        .unwrap()
        .function("token", move || {
            next.set(next.get() + 1);
            Token {
                id: next.get(),
                dropped: dropped.clone(),
            }
        })
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, String> {
    rt(Rc::default())
        .run_source("main.ts", source)
        .map_err(|error| error.to_string())
}

fn texts(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|&item| Value::from(item)).collect())
}

#[test]
fn objects_carry_rust_values() {
    let source = r#"
        import { Counter, double } from "app";
        const out: string[] = [];
        const c = new Counter(5);
        out.push(String(c.increment()), String(c.count));
        c.step = 10;
        out.push(String(c.increment()), String(c.step));
        out.push(String(c.addAll([1, 2, 3])));
        const d = new Counter(4);
        out.push(String(c.absorb(d)), String(d.count));
        out.push(c.label("n="));
        out.push(String(Counter.zero().count), String(double(21)));
        out.push(String(c instanceof Counter), typeof Counter, Object.keys(c).length + "");
        class Fancy extends Counter {
            twice(): number { this.increment(); return this.increment(); }
        }
        const f = new Fancy(1);
        out.push(String(f.twice()), String(f instanceof Counter));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "6", "6", "16", "10", "22", "26", "0", "n=26", "0", "42", "true", "function", "0", "3",
            "true"
        ])
    );
}

#[test]
fn wrong_receivers_and_arguments_throw() {
    let source = r#"
        import { Counter, token } from "app";
        const out: string[] = [];
        const c = new Counter(1);
        const attempt = (f: () => unknown) => {
            try { f(); out.push("no error"); } catch (e) { out.push((e as Error).name + ": " + (e as Error).message); }
        };
        attempt(() => (Counter.prototype as any).increment.call({}));
        attempt(() => c.absorb(c));
        attempt(() => c.absorb({} as Counter));
        attempt(() => new Counter(-1));
        attempt(() => Counter.checked(-2));
        attempt(() => new (token().constructor as any)());
        out.push(String(c.increment()));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "TypeError: Illegal invocation",
            "TypeError: this Counter is already in use by the call: pass another one",
            "TypeError: The \"other\" argument must be an instance of Counter. Received an instance of Object",
            "RangeError: The \"start\" argument must be an integer >= 0 and <= 4294967295. Received -1",
            "Error: a count is never negative: -2",
            "TypeError: Illegal constructor",
            "2",
        ])
    );
}

#[test]
fn host_functions_return_class_objects_and_the_collector_drops_them() {
    let dropped = Rc::new(Cell::new(0));
    let rt = rt(dropped.clone());
    let source = r#"
        import { token, Token } from "app";
        let last = 0;
        for (let i = 0; i < 120000; i++) {
            const t = token();
            if (!(t instanceof Token)) throw new Error("not a Token");
            last = t.id;
        }
        last;
    "#;
    assert_eq!(
        rt.run_source("main.ts", source).unwrap(),
        Value::Number(120000.0)
    );
    // The collector runs when the heap has grown by a margin, so up to a margin's worth
    // of tokens can still be waiting when the loop ends; most must be gone.
    assert!(dropped.get() > 60000, "only {} dropped", dropped.get());
}

#[test]
fn declarations_describe_the_classes() {
    let declaration = rt(Rc::default()).declaration("app").unwrap();
    for expected in [
        "/** Counts things. */",
        "export class Counter {",
        "/** A counter from `start`. */",
        "constructor(start: number);",
        "increment(): number;",
        "addAll(values: number[]): number;",
        "get count(): number;",
        "set step(step: number);",
        "absorb(other: Counter): number;",
        "label(prefix: string): string;",
        "static zero(): Counter;",
        "static checked(start: number): Counter;",
        "export class Token {",
        "get id(): number;",
        "(): Token;",
    ] {
        assert!(
            declaration.contains(expected),
            "{expected} in:\n{declaration}"
        );
    }
    assert!(!declaration.contains("$Counter"), "{declaration}");
    assert!(!declaration.contains("privateHelper"), "{declaration}");
}

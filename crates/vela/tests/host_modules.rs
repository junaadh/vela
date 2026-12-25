//! `#[vela::module]`: a TypeScript module written as a Rust one.
use vela::{Rt, Value};

/// Shapes, and what measures them.
#[vela::module(name = "shapes")]
mod shapes {
    /// How many decimals a size has.
    pub const DECIMALS: u32 = 2;
    #[vela(name = "unitName")]
    pub const UNIT: &str = "cm";
    #[vela(skip)]
    #[allow(dead_code)]
    pub const RAW: std::time::Duration = std::time::Duration::ZERO;
    const SECRET: u32 = 7;

    #[vela::interface]
    pub trait Named {
        #[vela(getter)]
        fn name(&self) -> String;
    }

    #[vela::abstract_class]
    pub trait Shape: Named {
        fn area(&self) -> f64;
        fn describe(&self) -> String {
            format!("{} of {}", self.name(), self.area())
        }
    }

    /// A rectangle.
    #[vela::class]
    pub struct Rect {
        #[ro]
        pub id: u32,
        pub width: f64,
        height: f64,
    }

    #[vela::methods]
    impl Rect {
        #[vela(constructor)]
        pub fn new(width: f64, height: f64) -> Self {
            Self { id: SECRET, width, height }
        }
    }

    // No list of traits, and no attribute: the module sees both.
    impl Named for Rect {
        fn name(&self) -> String {
            "rect".into()
        }
    }
    impl Shape for Rect {
        fn area(&self) -> f64 {
            self.width * self.height
        }
        fn describe(&self) -> String {
            format!("{} by {}", self.width, self.height)
        }
    }

    /// Nothing but a field.
    #[vela::class]
    pub struct Tag {
        pub text: String,
    }

    #[vela::class]
    pub struct Stack<T> {
        #[vela(skip)]
        items: Vec<T>,
    }
    #[vela::methods]
    impl<T: Clone + vela::FromJs + vela::IntoJs> Stack<T> {
        #[vela(constructor)]
        pub fn new() -> Self {
            Self { items: Vec::new() }
        }
        pub fn push(&mut self, item: T) -> usize {
            self.items.push(item);
            self.items.len()
        }
    }
    #[vela::class]
    pub type NumberStack = Stack<f64>;

    #[vela::object]
    pub struct Point {
        x: f64,
        y: f64,
    }

    pub fn tag(text: String) -> Tag {
        Tag { text }
    }
    pub fn origin() -> Point {
        Point { x: 0.0, y: 0.0 }
    }
    /// The sum of all.
    pub fn total(first: f64, #[vela(rest)] others: Vec<f64>) -> f64 {
        first + others.iter().sum::<f64>()
    }
    pub fn scale(by: f64, #[vela(optional)] times: Option<u32>) -> f64 {
        by * f64::from(times.unwrap_or(1))
    }
    pub async fn later(#[vela(rest)] parts: Vec<String>) -> String {
        parts.join("+")
    }
    #[deprecated(note = "use total")]
    #[vela(name = "sum2")]
    pub fn add(a: f64, b: f64) -> f64 {
        a + b
    }
    #[vela::function]
    fn chosen() -> u32 {
        helper()
    }
    #[vela(skip)]
    #[allow(dead_code)]
    pub fn raw(_: std::time::Duration) {}
    #[cfg(any())]
    pub fn absent() {}
    fn helper() -> u32 {
        1
    }
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    shapes::register(&mut rt).unwrap();
    rt
}

fn text(source: &str) -> String {
    match rt().run_source("shapes-test.ts", source) {
        Ok(Value::String(text)) => String::from_utf16(&text).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_declaration_is_the_rust_module() {
    assert_eq!(rt().declaration("shapes").unwrap(), include_str!("fixtures/host-macros/shapes.d.ts"));
}

#[test]
fn exports_are_pub_items() {
    let source = r#"
        import * as m from "shapes";
        import { DECIMALS, unitName, tag, origin, scale, sum2, chosen } from "shapes";
        [m.scale(3, 2), m.total.name, [1, 2].map(m.scale).join(), Object.keys(m).sort().join(), DECIMALS, unitName, tag("t").text, JSON.stringify(origin()), scale(3), scale(3, 2), sum2(1, 2), chosen()].join("|");
    "#;
    assert_eq!(
        text(source),
        "6|total|0,2|DECIMALS,NumberStack,Rect,Shape,Tag,chosen,later,origin,scale,sum2,tag,total,unitName|2|cm|t|{\"x\":0,\"y\":0}|3|6|3|1"
    );
}

#[test]
fn contracts_are_found_in_the_module() {
    let source = r#"
        import { Rect, Shape, NumberStack } from "shapes";
        const rect = new Rect(2, 3), stack = new NumberStack();
        stack.push(1);
        let made = "made";
        try { new Shape(); } catch (e) { made = e.name; }
        [rect instanceof Shape, rect.name, rect.area(), rect.describe(), Shape.prototype.describe.call(rect), stack.push(2), made, "height" in rect].join("|");
    "#;
    assert_eq!(text(source), "true|rect|6|2 by 3|rect of 6|2|TypeError|false");
}

#[test]
fn the_last_parameter_takes_the_rest() {
    let source = r#"
        import { total } from "shapes";
        const all = (...n) => { try { return total(...n); } catch (e) { return e.name + ": " + e.message; } };
        [all(1), all(1, 2), total(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12), all(), all(1, 2, "3")].join("|");
    "#;
    assert_eq!(
        text(source),
        "1|3|78|TypeError: The \"first\" argument must be of type number. Received undefined|\
         TypeError: The \"others[1]\" property must be of type number. Received type string ('3')"
    );
    let mut rt = rt();
    let source = "import { later } from 'shapes'; export default 0; await later('a', 'b', 'c');";
    assert_eq!(rt.run_source("later.mts", source).unwrap(), Value::from("a+b+c"));
    let _ = &mut rt;
}

#[test]
fn a_module_can_be_added_to() {
    let mut rt = Rt::new();
    let mut module = shapes::register(&mut rt).unwrap();
    module.function("extra", || 5u32).unwrap();
    for taken in ["DECIMALS", "total"] {
        assert!(module.function(taken, || 1u32).is_err(), "{taken}");
        assert!(module.constant(vela::Export::new(taken, || 1u32)).is_err(), "{taken}");
    }
    assert!(module.constant(vela::Export::new("Rect", || 1u32)).is_err());
    assert_eq!(rt.run_source("extra.ts", "import { extra } from 'shapes'; String(extra());").unwrap(), Value::from("5"));
}

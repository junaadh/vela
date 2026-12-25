//! `#[vela::object]` and `#[vela::function]`: Rust structs, enums and functions that
//! JavaScript sees natively, with their TypeScript declarations.

use vela::prelude::*;
use vela::{Rt, Value};

/// A user of the app.
#[vela::object]
#[derive(Debug, PartialEq, Clone)]
struct User {
    id: u32,
    /// Shown in the UI.
    display_name: String,
    email: Option<String>,
    tags: Vec<String>,
    #[vela(skip)]
    cache: u32,
    #[vela(rename = "is-admin")]
    admin: bool,
}

#[vela::object]
#[derive(Debug, PartialEq, Clone, Copy)]
enum Color {
    Red,
    Green,
    #[vela(rename = "blue")]
    Blue,
}

#[vela::object]
#[derive(Debug, PartialEq)]
enum Shape {
    Circle { radius: f64 },
    Square(f64),
    Line(f64, f64),
    Empty,
}

#[vela::object(tag = "kind", rename_all = "none")]
#[derive(Debug, PartialEq)]
enum Event {
    Click { at_x: f64, at_y: f64 },
    Key { key_name: String },
}

#[vela::object(input)]
struct Order {
    items: Vec<Item>,
    color: Color,
    note: Option<String>,
}

#[vela::object(input)]
struct Item {
    name: String,
    price: f64,
}

#[vela::object]
struct Meters(f64);

/// Adds two prices, in cents.
#[vela::function]
fn add_prices(first_price: u32, second_price: u32) -> u32 {
    first_price + second_price
}

#[vela::function(name = "lookup")]
fn find_user(cx: &mut Cx, users: Array, wanted_id: u32) -> Result<Option<String>, Throw> {
    for user in users.values(cx)? {
        if user.get::<u32>(cx, "id")? == wanted_id {
            return user.get(cx, "displayName");
        }
    }
    Ok(None)
}

#[vela::function]
fn later(text: String, resolver: Resolver<String>) {
    resolver.resolve(format!("later {text}"));
}

mod geometry {
    /// The area of a rectangle.
    #[vela::function]
    pub fn rect_area(width: f64, height: f64) -> f64 {
        width * height
    }
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    rt.module("app")
        .function("greet", |user: User| {
            format!(
                "{} #{} {} {:?} {} admin={}",
                user.display_name,
                user.id,
                user.email.unwrap_or_else(|| "-".into()),
                user.tags,
                user.cache,
                user.admin
            )
        })
        .unwrap()
        .function("makeUser", |name: String| User {
            id: 7,
            display_name: name,
            email: None,
            tags: vec!["new".into()],
            cache: 99,
            admin: true,
        })
        .unwrap()
        .function("area", |shape: Shape| match shape {
            Shape::Circle { radius } => 3.0 * radius * radius,
            Shape::Square(side) => side * side,
            Shape::Line(a, b) => a + b,
            Shape::Empty => 0.0,
        })
        .unwrap()
        .function("shapes", || {
            vec![
                Shape::Circle { radius: 1.0 },
                Shape::Square(2.0),
                Shape::Line(1.0, 2.0),
                Shape::Empty,
            ]
        })
        .unwrap()
        .function("next", |color: Color| match color {
            Color::Red => Color::Green,
            Color::Green => Color::Blue,
            Color::Blue => Color::Red,
        })
        .unwrap()
        .function("describe", |event: Event| match event {
            Event::Click { at_x, at_y } => format!("click {at_x},{at_y}"),
            Event::Key { key_name } => format!("key {key_name}"),
        })
        .unwrap()
        .function("total", |order: Order| {
            let sum: f64 = order.items.iter().map(|item| item.price).sum();
            let names: Vec<&str> = order.items.iter().map(|item| item.name.as_str()).collect();
            format!(
                "{} items {sum} {:?} {}",
                names.join("+"),
                order.color,
                order.note.unwrap_or_default()
            )
        })
        .unwrap()
        .function("double", |m: Meters| Meters(m.0 * 2.0))
        .unwrap()
        .functions(vela::functions![
            add_prices,
            find_user,
            later,
            geometry::rect_area
        ])
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, String> {
    rt().run_source("main.ts", source)
        .map_err(|error| error.to_string())
}

fn texts(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|&item| Value::from(item)).collect())
}

#[test]
fn structs_cross_as_objects() {
    let source = r#"
        import { greet, makeUser } from "app";
        const made = makeUser("Ada");
        [
          greet({ id: 1, displayName: "Bo", email: "b@x", tags: ["a", "b"], "is-admin": false }),
          greet({ id: 2, displayName: "Cy", tags: [], "is-admin": true }),
          // Another shape: the keys' slot cache falls back to a lookup.
          greet({ "is-admin": false, tags: ["z"], displayName: "Di", id: 3, extra: 1 }),
          [made.id, made.displayName, String(made.email), made.tags.join(), String(made["is-admin"]), String("cache" in made)].join(" "),
          Object.keys(made).join(","),
        ];
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "Bo #1 b@x [\"a\", \"b\"] 0 admin=false",
            "Cy #2 - [] 0 admin=true",
            "Di #3 - [\"z\"] 0 admin=false",
            "7 Ada undefined new true false",
            "id,displayName,email,tags,is-admin",
        ])
    );
}

#[test]
fn enums_cross_as_strings_and_tagged_objects() {
    let source = r#"
        import { area, shapes, next, describe } from "app";
        const all = shapes();
        [
          String(area({ type: "Circle", radius: 2 })), String(area({ type: "Square", value: 3 })),
          String(area({ type: "Line", value: [1, 2] })), String(area({ type: "Empty" })),
          all.map((s: any) => s.type + ":" + (s.radius ?? s.value ?? "")).join(" "),
          next("Red"), next("blue"),
          describe({ kind: "Click", at_x: 1, at_y: 2 }), describe({ kind: "Key", key_name: "Enter" }),
        ];
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "12",
            "9",
            "3",
            "0",
            "Circle:1 Square:2 Line:1,2 Empty:",
            "Green",
            "Red",
            "click 1,2",
            "key Enter"
        ])
    );
}

#[test]
fn nested_types_and_newtypes() {
    let source = r#"
        import { total, double } from "app";
        [total({ items: [{ name: "a", price: 1.5 }, { name: "b", price: 2 }], color: "Green" }), String(double(4))];
    "#;
    assert_eq!(run(source).unwrap(), texts(&["a+b items 3.5 Green ", "8"]));
}

#[test]
fn wrong_shapes_throw_errors_that_say_where() {
    let source = r#"
        import { greet, area, next, total } from "app";
        const out: string[] = [];
        const attempt = (f: () => unknown) => {
          try { f(); out.push("no error"); } catch (e) { out.push((e as Error).name + ": " + (e as Error).message); }
        };
        attempt(() => greet({ id: "1", displayName: "x", tags: [], "is-admin": true } as any));
        attempt(() => greet(5 as any));
        attempt(() => area({ type: "Hexagon" } as any));
        attempt(() => next("Purple" as any));
        attempt(() => total({ items: [{ name: "a", price: "x" }], color: "Red" } as any));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "TypeError: The \"arg0.id\" property must be of type number. Received type string ('1')",
            "TypeError: The \"arg0\" argument must be of type object. Received type number (5)",
            "TypeError: The \"arg0.type\" property must be one of \"Circle\", \"Square\", \"Line\", \"Empty\". Received type string ('Hexagon')",
            "TypeError: The \"arg0\" argument must be one of \"Red\", \"Green\", \"blue\". Received type string ('Purple')",
            "TypeError: The \"arg0.items[0].price\" property must be of type number. Received type string ('x')",
        ])
    );
}

#[test]
fn declarations_describe_the_types() {
    let declaration = rt().declaration("app").unwrap();
    for expected in [
        "/** A user of the app. */",
        "interface User {",
        "id: number;",
        "/** Shown in the UI. */",
        "displayName: string;",
        "email?: string;",
        "tags: string[];",
        "\"is-admin\": boolean;",
        "type Color = \"Red\" | \"Green\" | \"blue\";",
        "| { type: \"Circle\"; radius: number; }",
        "| { type: \"Square\"; value: number }",
        "| { type: \"Line\"; value: [number, number] }",
        "| { type: \"Empty\" }",
        "| { kind: \"Click\"; at_x: number; at_y: number; }",
        "items: Item[];",
        "interface Item {",
        "type Meters = number;",
        "(arg0: Shape): number;",
        "(arg0: User): string;",
        "(arg0: string): User;",
    ] {
        assert!(
            declaration.contains(expected),
            "{expected} in:\n{declaration}"
        );
    }
    assert!(!declaration.contains("cache"), "{declaration}");
}

#[test]
fn functions_keep_their_names() {
    let source = r#"
        import { addPrices, lookup, later, rectArea } from "app";
        const out: string[] = [];
        out.push(String(addPrices(150, 250)), String(rectArea(2, 3)));
        out.push(String(lookup([{ id: 1, displayName: "a" }, { id: 2, displayName: "b" }], 2)));
        out.push(String(lookup([], 2)));
        try { addPrices(1, -1); } catch (e) { out.push((e as Error).message); }
        try { lookup([{ id: "x" }], 1); } catch (e) { out.push((e as Error).message); }
        later("x").then((v: string) => out.push(v));
        out;
    "#;
    assert_eq!(
        run(source).unwrap(),
        texts(&[
            "400",
            "6",
            "b",
            "undefined",
            "The \"secondPrice\" argument must be an integer >= 0 and <= 4294967295. Received -1",
            "The \"id\" property must be of type number. Received type string ('x')",
            "later x",
        ])
    );
    let declaration = rt().declaration("app").unwrap();
    for expected in [
        "/** Adds two prices, in cents. */",
        "(firstPrice: number, secondPrice: number): number;",
        "function addPrices(",
        "(users: unknown[], wantedId: number): string | undefined;",
        "function lookup(",
        "(text: string): Promise<string>;",
        "/** The area of a rectangle. */",
        "(width: number, height: number): number;",
    ] {
        assert!(
            declaration.contains(expected),
            "{expected} in:\n{declaration}"
        );
    }
}

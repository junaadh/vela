//! End-to-end checks for the TypeScript class generator.
use vela::{Rt, Value};

mod contracts {
    #[vela::interface]
    pub trait Named {
        #[vela(getter)]
        fn name(&self) -> String;
    }

    #[vela::abstract_class]
    pub trait Animal: Named {
        fn speak(&self) -> String;
        fn describe(&self) -> String {
            format!("{} says {}", self.name(), self.speak())
        }
    }
}

use contracts::{Animal, Named};

#[vela::class]
struct Dog {
    label: String,
    #[ro]
    pub(crate) id: u32,
    pub age: u32,
    pub nickname: Option<String>,
    #[vela(skip)]
    raw: std::cell::Cell<u32>,
}

#[vela::methods(traits(Named, contracts::Animal))]
impl Dog {
    pub const LEGS: u32 = 4;

    #[vela(constructor)]
    pub fn new(label: String) -> Self {
        Self {
            label,
            id: 1,
            age: 0,
            nickname: None,
            raw: 0.into(),
        }
    }
    pub fn puppy() -> Self {
        Self::new("Pat".into())
    }
    pub(crate) fn birthday(&mut self) {
        self.age += 1;
    }
    fn helper(&self) -> u32 {
        self.raw.get()
    }
    pub fn sum(&self, #[vela(rest)] values: Vec<u32>) -> u32 {
        values.iter().sum()
    }
    pub fn inc(&self, #[vela(optional)] by: Option<u32>) -> u32 {
        self.age + by.unwrap_or(1)
    }
    #[vela(protected)]
    fn internal(&self) -> u32 {
        self.helper()
    }
}
#[vela::methods]
impl Named for Dog {
    fn name(&self) -> String {
        self.label.clone()
    }
}
#[vela::methods]
impl Animal for Dog {
    fn speak(&self) -> String {
        "Woof".into()
    }
}

#[vela::class]
struct Cat;
#[vela::methods(traits(Animal))]
impl Cat {
    #[vela(constructor)]
    pub fn new() -> Self {
        Self
    }
}
#[vela::methods]
impl Named for Cat {
    fn name(&self) -> String {
        "Kit".into()
    }
}
#[vela::methods]
impl Animal for Cat {
    fn speak(&self) -> String {
        "Meow".into()
    }
    fn describe(&self) -> String {
        "sleepy".into()
    }
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    rt.module("pets").class::<Dog>().unwrap().class::<Cat>().unwrap();
    rt
}

fn check(source: &str, expected: &[&str]) {
    let output = rt().run_source("pets-test.ts", source).unwrap();
    assert_eq!(output, Value::Array(expected.iter().map(|s| Value::from(*s)).collect()));
}

#[test]
fn fields_and_modifiers() {
    check(
        r#"
        import { Dog } from "pets";
        const d=new Dog("Pip");
        d.age=5;
        d.birthday();
        d.nickname="P";
        const out=[String(d.age),String(d.id),String(Dog.LEGS),String(d.nickname)];
        d.nickname=null;
        try { d.id=7; } catch {}
        try { d.age=-1; } catch {}
        out.push(String(d.age),String(d.id),String(d.nickname),String(d.inc()),String(d.sum(2,3,4)));
        out.push(typeof d.helper,typeof d.label,typeof d.raw);
        out;
    "#,
        &[
            "6",
            "1",
            "4",
            "P",
            "6",
            "1",
            "undefined",
            "7",
            "9",
            "undefined",
            "undefined",
            "undefined",
        ],
    );
}

#[test]
fn shared_base_and_override() {
    check(
        r#"
        import { Dog, Cat, Animal } from "pets";
        const d=new Dog("Pip");
        const c=new Cat();
        const f=Dog.puppy();
        const out=[d.describe(),c.describe(),Animal.prototype.describe.call(c),f.describe()];
        out.push(String(d instanceof Animal),String(f instanceof Dog),String(c instanceof Animal));
        out.push(String(Dog.prototype.hasOwnProperty("describe")),String(Cat.prototype.hasOwnProperty("describe")));
        try { new Animal(); } catch(e) { out.push(e.name); }
        try { Animal.prototype.describe.call({}); } catch(e) { out.push(e.name); }
        out;
    "#,
        &[
            "Pip says Woof",
            "sleepy",
            "Kit says Meow",
            "Pat says Woof",
            "true",
            "true",
            "true",
            "false",
            "true",
            "TypeError",
            "TypeError",
        ],
    );
}

#[test]
fn declarations() {
    let d = rt().declaration("pets").unwrap();
    assert_eq!(d, include_str!("fixtures/host-macros/pets.d.ts"));
}

#[test]
fn own_fields_on_new_and_factory_objects() {
    check(
        r#"
        import { Dog } from "pets";
        const d = new Dog("Pip");
        const f = Dog.puppy();
        f.age = 7;
        const out = [Object.keys(d).join(","), Object.keys(f).join(","), String(d.age), String(f.age)];
        out.push(JSON.stringify(f), typeof Object.getOwnPropertyDescriptor(f, "id").set);
        out;
    "#,
        &[
            "id,age,nickname",
            "id,age,nickname",
            "0",
            "7",
            r#"{"id":1,"age":7}"#,
            "undefined",
        ],
    );
}

#[test]
fn internal_bindings_are_not_imports() {
    for name in ["Named", "$Dog$member0", "$Dog$init", "$Dog$template", "$velaBase"] {
        let source = format!("import {{ {name} }} from 'pets'; {name};");
        assert!(rt().run_source("hidden.ts", &source).is_err(), "{name}");
    }
}

#[vela::interface]
trait Root {
    fn answer(&self) -> u32 {
        42
    }
}
#[vela::interface]
trait Left: Root {}
#[vela::interface]
trait Right: Root {}
#[vela::interface]
trait Both: Left + Right {}

#[vela::class]
struct Diamond;
impl Root for Diamond {}
impl Left for Diamond {}
impl Right for Diamond {}
impl Both for Diamond {}
#[vela::methods(traits(Both))]
impl Diamond {}

#[test]
fn diamond_default_and_factory_only() {
    let mut rt = Rt::new();
    rt.module("diamond")
        .class::<Diamond>()
        .unwrap()
        .function("make", || Diamond)
        .unwrap();
    let d = rt.declaration("diamond").unwrap();
    assert_eq!(d.matches("interface Root").count(), 1);
    assert!(d.contains("interface Both extends Left, Right"));
    assert!(d.contains("private constructor();"));
    assert_eq!(
        rt.run_source("test.ts", "import { make } from 'diamond'; String(make().answer());")
            .unwrap(),
        Value::from("42")
    );
}

#[vela::class]
struct Duplicate {
    pub user_name: String,
}
#[vela::methods]
impl Duplicate {
    #[vela(rename = "userName")]
    pub fn value(&self) -> u32 {
        1
    }
}
#[test]
fn registration_is_atomic() {
    let mut rt = Rt::new();
    let mut module = rt.module("bad");
    let err = module.class::<Duplicate>().err().unwrap();
    assert!(err.to_string().contains("userName"));
    module.class_as::<Dog>("Duplicate").unwrap();
}

#[vela::interface]
trait Source {
    type Item;
    fn read(&self) -> Option<Self::Item>;
}
#[vela::class(traits(Source))]
struct Words;
impl Source for Words {
    type Item = String;
    fn read(&self) -> Option<String> {
        Some("word".into())
    }
}
#[vela::class(traits(Source))]
struct Numbers;
impl Source for Numbers {
    type Item = u32;
    fn read(&self) -> Option<u32> {
        Some(12)
    }
}

#[test]
fn associated_type_is_a_type_argument() {
    let mut rt = Rt::new();
    rt.module("data")
        .class::<Words>()
        .unwrap()
        .class::<Numbers>()
        .unwrap()
        .function("numbers", || Numbers)
        .unwrap();
    let d = rt.declaration("data").unwrap();
    assert!(d.contains("interface Source<Item>"), "{d}");
    assert!(d.contains("read(): Item | undefined;"), "{d}");
    assert!(d.contains("class Numbers implements Source<number>"), "{d}");
    assert!(d.contains("class Words implements Source<string>"), "{d}");
    assert_eq!(
        rt.run_source("use.ts", "import { numbers } from 'data'; String(numbers().read());")
            .unwrap(),
        Value::from("12")
    );
}

#[vela::abstract_class]
trait Mammal: Animal {
    fn warm(&self) -> bool {
        true
    }
}
#[vela::class(traits(Mammal, Animal))]
struct Pup;
impl Named for Pup {
    fn name(&self) -> String {
        "Pip".into()
    }
}
impl Animal for Pup {
    fn speak(&self) -> String {
        "yip".into()
    }
}
impl Mammal for Pup {}

#[vela::abstract_class]
trait Other {}
#[vela::class(traits(Other, Animal))]
struct TwoBases;
impl Named for TwoBases {
    fn name(&self) -> String {
        String::new()
    }
}
impl Animal for TwoBases {
    fn speak(&self) -> String {
        String::new()
    }
}
impl Other for TwoBases {}

#[test]
fn single_most_derived_base() {
    let mut rt = Rt::new();
    let mut module = rt.module("animals");
    assert!(
        module
            .class::<TwoBases>()
            .err()
            .unwrap()
            .to_string()
            .contains("multiple abstract bases")
    );
    module.class::<Pup>().unwrap().function("pup", || Pup).unwrap();
    let d = rt.declaration("animals").unwrap();
    assert!(d.contains("abstract class Mammal extends Animal"));
    assert!(d.contains("class Pup extends Mammal"));
    assert_eq!(rt.run_source("m.ts",r#"import { pup, Mammal, Animal } from "animals"; const p=pup(); p instanceof Animal && p instanceof Mammal && p.warm() && p.describe();"#).unwrap(),Value::from("Pip says yip"));
}

mod visibility {
    #[vela::class]
    pub(super) struct Boxed<T> {
        #[vela(rename = "current")]
        pub(super) r#type: T,
        #[ro]
        hidden: u32,
    }
    #[vela::methods]
    impl<T: Clone + vela::FromJs + vela::IntoJs> Boxed<T> {
        #[vela(constructor)]
        pub(super) fn new(value: T) -> Self {
            Self {
                r#type: value,
                hidden: 3,
            }
        }
        #[deprecated(note = "Use current")]
        pub(super) fn old_value(&self) -> T {
            self.r#type.clone()
        }
        fn private_static() -> u32 {
            7
        }
    }
}

#[test]
fn restricted_visibility_and_concrete_generic_fields() {
    let mut rt = Rt::new();
    rt.module("boxes")
        .class_as::<visibility::Boxed<String>>("TextBox")
        .unwrap();
    let d = rt.declaration("boxes").unwrap();
    assert!(d.contains("current: string;"), "{d}");
    assert!(d.contains("@deprecated Use current"), "{d}");
    assert!(!d.contains("privateStatic"));
    assert_eq!(rt.run_source("text.ts",r#"import { TextBox } from "boxes"; const b=new TextBox("Pip"); b.current="Kit"; b.oldValue()+":"+typeof TextBox.privateStatic;"#).unwrap(),Value::from("Kit:undefined"));
}

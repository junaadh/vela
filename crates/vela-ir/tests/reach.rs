//! Reach on IR written by hand: what is followed, and which lazy entries are left out.

use std::collections::BTreeSet;
use vela_ir::reach::{Asked, Reached, reachable};
use vela_ir::{Module, text};

fn parse(functions: &str) -> Module {
    text::parse(&format!("vela-ir 2\n{functions}")).unwrap()
}

/// A function of one block with `body`, returning undefined.
fn function(header: &str, body: &str) -> String {
    format!("\nfn {header}\n  block ^0\n{body}    %99 = undefined\n    return %99\nend\n")
}

fn names<'a>(module: &'a Module, reached: &Reached) -> Vec<&'a str> {
    let names: Vec<&str> =
        module.functions.iter().enumerate().filter(|(index, _)| reached.contains(*index)).map(|(_, f)| f.name.as_str()).collect();
    assert_eq!(names.len(), reached.len());
    names
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).into()).collect()
}

const NOTHING: &[&str] = &[];

fn asked(module: &Module, modules: &[&str], globals: &[&str]) -> Vec<String> {
    let (modules, globals) = (set(modules), set(globals));
    let reached = reachable(module, &Asked { modules: Some(&modules), globals: Some(&globals), starts: Some(&[]) });
    names(module, &reached).into_iter().map(String::from).collect()
}

#[test]
fn calls_closures_and_the_programs_own_functions_are_followed() {
    let module = parse(
        &[
            function(r#""@entry" shown helper"#, "    %0 = call \"L1:@init\"\n"),
            function(r#""L1:@init""#, "    %0 = closure \"L1:@init:@closure0\"\n    %1 = call \"prelude:used\"\n"),
            function(r#""L1:@init:@closure0""#, ""),
            function(r#""prelude:used""#, ""),
            function(r#""prelude:uncalled""#, ""),
            function(r#""L1:unused""#, ""),
            function(r#""0:own""#, ""),
            function(r#""@turn" shown helper"#, ""),
        ]
        .concat(),
    );
    assert_eq!(asked(&module, NOTHING, NOTHING), ["@entry", "L1:@init", "L1:@init:@closure0", "prelude:used", "prelude:uncalled", "0:own", "@turn"]);
}

#[test]
fn a_reached_stub_keeps_everything() {
    let module = parse(&[function(r#""@entry""#, "    %0 = call \"L1:stub\"\n"), "\nfn \"L1:stub\"\nend\n".into(), function(r#""L1:other""#, "")].concat());
    assert_eq!(asked(&module, NOTHING, NOTHING).len(), 3);
}

/// A bootstrap with a table of two modules and one lazy global.
fn bootstrap(user: &str) -> Module {
    let thunk = |name: &str, key: &str, init: &str| {
        format!(
            "\nfn \"{name}\" file \"node:internal/bootstrap/node\" jsname \"{key}\"\n  block ^0\n    %0 = call \"{init}\"\n    %1 = global_get 1\n    return %1\nend\n"
        )
    };
    let init = concat!(
        "    %0 = null\n",
        "    %1 = new_object_proto %0\n",
        "    %2 = closure \"L9:@init:@closure0\"\n",
        "    %3 = define_prop %1 \"fs\" %2\n",
        "    %4 = closure \"L9:@init:@closure1\"\n",
        "    %5 = define_prop %1 \"vela:ffi\" %4\n",
        "    %6 = global_get 2\n",
        "    %7 = get_prop %6 \"globalThis\"\n",
        "    %8 = closure \"L9:@init:@closure2\"\n",
        "    %9 = string \"Blob\"\n",
        "    %10 = string \"File\"\n",
        "    %11 = new_array %9 %10\n",
        "    %12 = call \"L6:defineLazyProperties\" %7 %8 %11\n",
    );
    parse(
        &[
            function(r#""@entry""#, "    %0 = call \"L9:@init\"\n    %1 = call \"0:@init\"\n"),
            function(r#""L9:@init" file "node:internal/bootstrap/node""#, init),
            thunk("L9:@init:@closure0", "fs", "L1:@init"),
            thunk("L9:@init:@closure1", "vela:ffi", "L2:@init"),
            thunk("L9:@init:@closure2", "", "L3:@init"),
            function(r#""L6:defineLazyProperties" file "node:internal/util" jsname "defineLazyProperties""#, ""),
            function(r#""L1:@init""#, ""),
            function(r#""L2:@init""#, ""),
            function(r#""L3:@init""#, ""),
            function(r#""0:@init""#, user),
        ]
        .concat(),
    )
}

/// Which of the three lazy modules are reached.
fn loaded(module: &Module, modules: &[&str], globals: &[&str]) -> Vec<String> {
    asked(module, modules, globals).into_iter().filter(|name| ["L1:@init", "L2:@init", "L3:@init"].contains(&name.as_str())).collect()
}

#[test]
fn lazy_entries_are_left_out_unless_asked_for() {
    let module = bootstrap("");
    assert_eq!(loaded(&module, NOTHING, NOTHING), NOTHING);
    assert_eq!(loaded(&module, &["node:fs"], NOTHING), ["L1:@init"]);
    assert_eq!(loaded(&module, &["vela:ffi"], NOTHING), ["L2:@init"]);
    assert_eq!(loaded(&module, NOTHING, &["File"]), ["L3:@init"]);
    assert_eq!(reachable(&module, &Asked::default()).len(), module.functions.len());
    let none = set(NOTHING);
    let any_global = Asked { modules: Some(&none), globals: None, starts: Some(&[]) };
    assert!(names(&module, &reachable(&module, &any_global)).contains(&"L3:@init"));
    let any_module = Asked { modules: None, globals: Some(&none), starts: Some(&[]) };
    let reached = reachable(&module, &any_module);
    assert!(names(&module, &reached).contains(&"L2:@init") && !names(&module, &reached).contains(&"L3:@init"));
}

#[test]
fn a_global_that_reached_code_names_is_loaded() {
    for read in [
        "    %0 = string \"Blob\"\n",
        "    %0 = global_get 2\n    %1 = get_prop %0 \"Blob\"\n",
        "    %0 = global_get 3\n    %1 = free_get \"Blob\" %0\n",
    ] {
        assert_eq!(loaded(&bootstrap(read), NOTHING, NOTHING), ["L3:@init"], "{read}");
    }
}

#[test]
fn an_entry_that_does_more_than_require_is_kept() {
    let mut module = bootstrap("");
    let other = parse(&function(r#""x""#, "    %0 = call \"L1:@init\" %0\n"));
    let thunk = module.functions.iter_mut().find(|f| f.name == "L9:@init:@closure0").unwrap();
    thunk.blocks = other.functions[0].blocks.clone();
    assert_eq!(loaded(&module, NOTHING, NOTHING), ["L1:@init"]);
}

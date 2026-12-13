//! The prelude Vela's build embeds: it must compile the same every time (a process that
//! compiles it, as embedders without the build's copy do, links programs against the
//! build's bytecode), and its bytecode must read back as it was written.

#[test]
fn the_prelude_compiles_the_same_every_time() {
    let first = vela_front::Prelude::compile().expect("the prelude compiles");
    let second = vela_front::Prelude::compile().expect("the prelude compiles");
    assert_eq!(first.to_bytes(), second.to_bytes());
    let print = |prelude: &vela_front::Prelude| vela_ir::text::print(prelude.module().expect("compiled"));
    assert!(print(&first) == print(&second), "the prelude's functions differ between compiles");
}

#[test]
fn the_prelude_bytecode_reads_back() {
    let prelude = vela_front::Prelude::compile().expect("the prelude compiles");
    let base = vela_vm::Base::new(prelude.module().expect("compiled").clone()).expect("the prelude lowers");
    let bytes = base.to_bytes();
    let read = vela_vm::Base::from_bytes(&bytes).expect("the bytes read back");
    assert!(read.to_bytes() == bytes, "the bytecode changed on the way through bytes");
    assert!(vela_vm::Base::from_bytes(&bytes[..bytes.len() - 1]).is_none());
}

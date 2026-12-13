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

/// Node's library as the build compiles it (see build.rs): a program compiled against the
/// build's copy runs the build's bytecode, so compiling it again must give the same.
#[cfg(feature = "node")]
#[test]
fn node_library_compiles_the_same_every_time() {
    let registry = vela_node::registry();
    let loader = vela::LoaderConfig {
        hosts: Some(registry.names()),
        host_sources: registry.sources(),
        prelude_hosts: Some(registry.prelude_modules()),
        host_exports: Some(registry.exports()),
        ..Default::default()
    };
    let options = vela::Options { use_type_evidence: true };
    let first = vela_front::Library::compile(&loader, options).expect("the library compiles");
    let second = vela_front::Library::compile(&loader, options).expect("the library compiles");
    assert_eq!(first.to_bytes(), second.to_bytes());
    let print = |library: &vela_front::Library| vela_ir::text::print(library.module(&loader, options).expect("compiled"));
    assert!(print(&first) == print(&second), "the library's functions differ between compiles");
}

#[test]
fn the_prelude_bytecode_reads_back() {
    let prelude = vela_front::Prelude::compile().expect("the prelude compiles");
    let base = vela_vm::Base::new(prelude.module().expect("compiled").clone()).expect("the prelude lowers");
    // Read as the runtime reads the embedded copy: from bytes that outlive it.
    let bytes: &'static [u8] = Box::leak(base.to_bytes().into_boxed_slice());
    let read = vela_vm::Base::from_bytes(bytes).expect("the bytes read back");
    // Written back, it is read whole first: every function's code and the debug tables.
    assert!(read.to_bytes() == bytes, "the bytecode changed on the way through bytes");
    assert!(vela_vm::Base::from_bytes(&bytes[..bytes.len() - 1]).is_none());
}

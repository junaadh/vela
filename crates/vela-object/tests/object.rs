//! What is in an object, for each target, by reading it back.

use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
use vela_object::{TABLE, Target, Writer};
use vela_sys::native_table::{ENTRY, HEADER};

const ALL: [Target; 4] = [Target::MacArm64, Target::MacX86_64, Target::LinuxArm64, Target::LinuxX86_64];

fn made(target: Target) -> Vec<u8> {
    let mut writer = Writer::new(target, b"stamp", &[1; 24]);
    assert!(writer.add("add two", [1; 16], &[2; 5]));
    assert!(writer.add("add two", [2; 16], &[3; 40]));
    assert!(!writer.add("other", [1; 16], &[2; 5]), "the same key is the same function");
    assert_eq!(writer.len(), 2);
    writer.finish().unwrap()
}

#[test]
fn symbols_sections_and_relocations() {
    for target in ALL {
        let bytes = made(target);
        let file = object::File::parse(&*bytes).unwrap();
        let mac = matches!(target, Target::MacArm64 | Target::MacX86_64);
        let prefix = if mac { "_" } else { "" };
        let symbols: Vec<_> = file.symbols().filter(|symbol| symbol.name().is_ok_and(|name| name.contains("vela_"))).collect();
        let global: Vec<_> = symbols.iter().filter(|symbol| symbol.is_global()).map(|symbol| symbol.name().unwrap().to_string()).collect();
        assert_eq!(global, [format!("{prefix}{TABLE}")], "{target:?}");
        // The stubs, two functions of one name and different keys, and the table.
        assert_eq!(symbols.len(), 4, "{target:?}");
        let functions: Vec<_> = symbols.iter().filter(|symbol| symbol.name().unwrap().contains("vela_fn_add_two_")).collect();
        assert_eq!(functions.len(), 2, "{target:?}");
        assert_ne!(functions[0].name().unwrap(), functions[1].name().unwrap());
        for function in functions {
            let section = file.section_by_index(function.section_index().unwrap()).unwrap();
            assert_eq!(section.name().unwrap(), if mac { "__text" } else { ".text" });
            assert!(section.align() >= 16);
            assert_eq!(function.address() % 16, 0);
        }
        let table = symbols.iter().find(|symbol| symbol.is_global()).unwrap();
        let data = file.section_by_index(table.section_index().unwrap()).unwrap();
        assert_eq!(data.name().unwrap(), if mac { "__const" } else { ".data.rel.ro" });
        if mac {
            assert_eq!(data.segment_name().unwrap(), Some("__DATA"));
        }
        // One address for the stubs and one for each function, all where the reader looks.
        let entries = (HEADER + b"stamp".len()).next_multiple_of(8) as u64;
        let start = table.address() - data.address();
        let relocations: Vec<_> = data.relocations().collect();
        let mut places: Vec<u64> = relocations.iter().map(|(at, _)| at - start).collect();
        places.sort();
        assert_eq!(places, [32, entries, entries + ENTRY as u64], "{target:?}");
        for (_, relocation) in relocations {
            assert_eq!(relocation.size(), 64);
            assert!(matches!(relocation.target(), RelocationTarget::Symbol(_)));
        }
        assert_eq!(file.section_by_name(".note.GNU-stack").is_some(), !mac);
    }
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    for target in ALL {
        assert_eq!(made(target), made(target));
    }
}

#[test]
fn an_archive_of_parts_is_for_its_stamp() {
    let stamp = vela_jit::stamp();
    // SAFETY: nothing of it is run.
    let of = |stamp: &[u8]| unsafe { vela_jit::Archive::of_parts(stamp, b"stubs", [([1; 16], &b"code"[..])].into_iter()) };
    assert_eq!(of(stamp.as_bytes()).map(|archive| archive.len()), Some(1));
    assert!(of(b"another").is_none());
}

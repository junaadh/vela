//! `ArrayBuffer`s and typed arrays across the host boundary: in place through
//! `TypedArray<T>` and `ArrayBuffer` handles, copied through `Typed<T>`.

use vela::prelude::*;
use vela::{Rt, Value};

/// Scales a `Float32Array` in place.
#[vela::function]
fn scale(cx: &mut Cx, samples: TypedArray<f32>, by: f64) -> Result<(), Throw> {
    for sample in cx.slice_mut(samples)? {
        *sample *= by as f32;
    }
    Ok(())
}

/// The sum of a copy.
#[vela::function]
fn sum(values: Typed<f64>) -> f64 {
    values.iter().sum()
}

/// `0, 1, ..., n - 1` as a new `Uint8Array`.
#[vela::function]
fn ramp(n: u32) -> Typed<u8> {
    Typed((0..n).map(|i| i as u8).collect())
}

/// Adds every byte of a buffer.
#[vela::function]
fn checksum(cx: &mut Cx, buffer: ArrayBuffer) -> Result<u32, Throw> {
    Ok(cx.bytes(buffer)?.iter().map(|&b| u32::from(b)).sum())
}

fn rt() -> Rt {
    let mut rt = Rt::new();
    rt.module("dsp")
        .functions(vela::functions![scale, sum, ramp, checksum])
        .unwrap()
        .function(
            "stamp",
            |cx: &mut Cx, buffer: ArrayBuffer| -> Result<ArrayBuffer, Throw> {
                let bytes = cx.bytes_mut(buffer)?;
                if let Some(first) = bytes.first_mut() {
                    *first = 0xAB;
                }
                let copy = cx.bytes(buffer)?.to_vec();
                cx.new_array_buffer(&copy)
            },
        )
        .unwrap()
        .function(
            "words",
            |cx: &mut Cx, n: u32| -> Result<TypedArray<i16>, Throw> {
                let items: Vec<i16> = (0..n as i16).map(|i| -i).collect();
                cx.new_typed_array(&items)
            },
        )
        .unwrap();
    rt
}

fn run(source: &str) -> Result<Value, String> {
    rt().run_source("main.ts", source)
        .map_err(|error| error.to_string())
}

#[test]
fn elements_in_place() {
    let source = r#"
        import { scale } from "dsp";
        const all = new Float32Array([1, 2, 3, 4]);
        // A view into the middle: the host sees only its elements.
        scale(all.subarray(1, 3), 10);
        all.join();
    "#;
    assert_eq!(run(source).unwrap(), Value::from("1,20,30,4"));
}

#[test]
fn copies_both_ways() {
    let source = r#"
        import { sum, ramp, words } from "dsp";
        const made = ramp(300);
        const w = words(3);
        [sum(new Float64Array([0.5, 1.5, 2])), made instanceof Uint8Array, made.length, made[255], made[299], w.join(), Object.prototype.toString.call(w), w.buffer.byteLength].join(" ");
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from("4 true 300 255 43 0,-1,-2 [object Int16Array] 6")
    );
}

#[test]
fn buffers() {
    let source = r#"
        import { checksum, stamp } from "dsp";
        const bytes = new Uint8Array([1, 2, 3, 250]);
        const total = checksum(bytes.buffer);
        const copy = stamp(bytes.buffer);
        copy.byteLength + " " + total + " " + bytes[0] + " " + new Uint8Array(copy).join() + " " + (copy instanceof ArrayBuffer);
    "#;
    assert_eq!(
        run(source).unwrap(),
        Value::from("4 256 171 171,2,3,250 true")
    );
}

#[test]
fn wrong_kinds_are_refused() {
    let wrong = run(r#"import { scale } from "dsp"; scale(new Float64Array(1), 2);"#).unwrap_err();
    assert!(
        wrong.contains("must be an instance of Float32Array"),
        "{wrong}"
    );
    let array = run(r#"import { sum } from "dsp"; sum([1, 2]);"#).unwrap_err();
    assert!(
        array.contains("must be an instance of Float64Array"),
        "{array}"
    );
    let buffer =
        run(r#"import { checksum } from "dsp"; checksum(new Uint8Array(2));"#).unwrap_err();
    assert!(
        buffer.contains("must be an instance of ArrayBuffer"),
        "{buffer}"
    );
}

#[test]
fn declarations_name_the_classes() {
    let declaration = rt().declaration("dsp").unwrap();
    for wanted in [
        "samples: Float32Array",
        "values: Float64Array): number",
        "): Uint8Array",
        "buffer: ArrayBuffer): number",
        "): Int16Array",
    ] {
        assert!(declaration.contains(wanted), "{wanted} in {declaration}");
    }
}

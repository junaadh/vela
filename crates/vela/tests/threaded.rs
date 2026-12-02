use vela::{Rt, Value};
use vela_ir::text;

const DOUBLE: &str = r#"
vela-ir 2
fn "double"
    block ^0 %0 value
        guard number %0 then ^1 %0 else ^2 %0
    block ^1 %1 number
        %2 = number_add %1 %1
        %3 = box %2
        return %3
    block ^2 %4 value
        %5 = js_add %4 %4
        return %5
end
"#;

#[test]
fn add_num_adds() {
    let program = vela::Program::new(text::parse(DOUBLE).unwrap()).unwrap();
    let result = Rt::new().call(&program, "double", &[Value::Number(2.5)]);
    assert_eq!(result.unwrap(), Value::Number(5.0));
}

#[test]
fn add_num_adds_a_string() {
    let program = vela::Program::new(text::parse(DOUBLE).unwrap()).unwrap();
    let result = Rt::new().call(&program, "double", &[Value::from("x")]);
    assert_eq!(result.unwrap(), Value::from("xx"));
}

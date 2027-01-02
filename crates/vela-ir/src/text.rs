//! Readable assembly for the versioned Vela IR.

use std::fmt::{self, Write};

use super::*;

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

/// Parsing is separate from verification. Call [verify] before executing.
pub fn parse(source: &str) -> Result<Module, ParseError> {
    let mut current_line = 1;
    let mut lines = source
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(line_number, line)| {
            current_line = line_number;
            line
        });
    let result = (|| -> Result<Module, String> {
        let header = lines.next().ok_or("expected IR header")?;
        let mut header = tokens(header)?.into_iter();
        expect(&mut header, "vela-ir")?;
        let version = number(required(&mut header)?)?;
        end(header)?;
        let mut module = Module {
            version,
            functions: vec![],
        };
        while let Some(line) = lines.next() {
            let mut parts = tokens(line)?.into_iter();
            expect(&mut parts, "fn")?;
            let name = name(required(&mut parts)?)?;
            let (mut locals, mut captures) = (0, 0);
            if parts.as_slice().first().is_some_and(|part| *part == "locals") {
                parts.next();
                locals = number(required(&mut parts)?)?;
                expect(&mut parts, "captures")?;
                captures = number(required(&mut parts)?)?;
            }
            let rest = parts.as_slice().first().is_some_and(|part| *part == "rest");
            if rest {
                parts.next();
            }
            let counting = parts.as_slice().first().is_some_and(|part| *part == "counting");
            if counting {
                parts.next();
            }
            let (mut file, mut display) = (String::new(), String::new());
            if parts.as_slice().first().is_some_and(|part| *part == "file") {
                parts.next();
                file = self::name(required(&mut parts)?)?;
            }
            if parts.as_slice().first().is_some_and(|part| *part == "display") {
                parts.next();
                display = self::name(required(&mut parts)?)?;
            }
            let mut shown = Shown::default();
            if parts.as_slice().first().is_some_and(|part| *part == "shown") {
                parts.next();
                shown = match required(&mut parts)? {
                    "eval" => Shown::Eval,
                    "builtin" => Shown::BuiltIn,
                    "helper" => Shown::Helper,
                    "native" => Shown::Native,
                    "next" => Shown::Next,
                    other => return Err(format!("unknown kind of frame `{other}`").into()),
                };
            }
            let mut js_name = String::new();
            if parts.as_slice().first().is_some_and(|part| *part == "jsname") {
                parts.next();
                js_name = self::name(required(&mut parts)?)?;
            }
            let mut length = 0;
            if parts.as_slice().first().is_some_and(|part| *part == "length") {
                parts.next();
                length = number(required(&mut parts)?)?;
            }
            let constructible = parts.as_slice().first().is_some_and(|part| *part == "new");
            if constructible {
                parts.next();
            }
            let fresh = parts.as_slice().first().is_some_and(|part| *part == "fresh");
            if fresh {
                parts.next();
            }
            let generator = parts.as_slice().first().is_some_and(|part| *part == "generator");
            if generator {
                parts.next();
            }
            let is_async = parts.as_slice().first().is_some_and(|part| *part == "async");
            if is_async {
                parts.next();
            }
            let realm_bound = parts.as_slice().first().is_some_and(|part| *part == "realm");
            if realm_bound {
                parts.next();
            }
            let sloppy = parts.as_slice().first().is_some_and(|part| *part == "sloppy");
            if sloppy {
                parts.next();
            }
            let mut source = None;
            if parts.as_slice().first().is_some_and(|part| *part == "source") {
                parts.next();
                source = Some(crate::SourceText::new(&self::name(required(&mut parts)?)?));
            }
            let mut names = Vec::new();
            if parts.as_slice().first().is_some_and(|part| *part == "names") {
                parts.next();
                while let Some(part) = parts.as_slice().first().filter(|part| !matches!(**part, "globals" | "derived" | "parent_cell" | "forwarding" | "fixed")) {
                    names.push(self::name(part)?);
                    parts.next();
                }
            }
            let mut derived_this = None;
            if parts.as_slice().first().is_some_and(|part| *part == "derived") {
                parts.next();
                derived_this = Some(number(required(&mut parts)?)?);
            }
            let mut parent_cell = None;
            if parts.as_slice().first().is_some_and(|part| *part == "parent_cell") {
                parts.next();
                parent_cell = Some(number(required(&mut parts)?)?);
            }
            let forwarding = parts.as_slice().first().is_some_and(|part| *part == "forwarding");
            if forwarding {
                parts.next();
            }
            let mut fixed = 0;
            if parts.as_slice().first().is_some_and(|part| *part == "fixed") {
                parts.next();
                fixed = number(required(&mut parts)?)?;
            }
            let mut global_names = Vec::new();
            if parts.as_slice().first().is_some_and(|part| *part == "globals") {
                parts.next();
                while let Some(slot) = parts.next() {
                    global_names.push((number(slot)?, self::name(required(&mut parts)?)?));
                }
            }
            end(parts)?;
            let mut function = Function {
                name,
                display,
                file,
                shown,
                locals,
                captures,
                fixed,
                rest,
                counting,
                names,
                global_names,
                derived_this,
                parent_cell,
                forwarding,
                js_name,
                length,
                constructible,
                fresh,
                generator,
                is_async,
                source,
                realm_bound,
                sloppy,
                blocks: vec![],
                type_slots: vec![],
            };
            loop {
                let line = lines.next().ok_or("expected end")?;
                let mut parts = tokens(line)?.into_iter();
                match required(&mut parts)? {
                    "end" => {
                        end(parts)?;
                        break;
                    }
                    "slot" => {
                        let block = block_id(required(&mut parts)?)?;
                        let reg = reg(required(&mut parts)?)?;
                        let proposed = ty(required(&mut parts)?)?;
                        let evidence = match required(&mut parts)? {
                            "annotation" => Evidence::Annotation,
                            "inference" => Evidence::LocalInference,
                            "check" => Evidence::RuntimeCheck,
                            "host" => Evidence::HostConversion,
                            "observation" => Evidence::Observation,
                            _ => return Err("unknown type evidence".into()),
                        };
                        end(parts)?;
                        function.type_slots.push(TypeSlot {
                            block,
                            reg,
                            proposed,
                            evidence,
                        });
                    }
                    "block" => {
                        let id = block_id(required(&mut parts)?)?;
                        let mut params = Vec::new();
                        while let Some(register) = parts.next() {
                            params.push((reg(register)?, ty(required(&mut parts)?)?));
                        }
                        let mut instructions = Vec::new();
                        let (terminator, loc) = loop {
                            let line = lines.next().ok_or("expected block terminator")?;
                            let (parts, loc) = located(tokens(line)?)?;
                            let mut parts = parts.into_iter();
                            let command = required(&mut parts)?;
                            if command.starts_with('%') {
                                let dst = reg(command)?;
                                expect(&mut parts, "=")?;
                                instructions.push(Instruction {
                                    dst,
                                    op: parse_op(parts)?,
                                    loc,
                                });
                            } else {
                                break (parse_terminator(command, parts)?, loc);
                            }
                        };
                        function.blocks.push(Block {
                            id,
                            params,
                            instructions,
                            terminator,
                            loc,
                        });
                    }
                    _ => return Err("expected block, slot or end".into()),
                }
            }
            module.functions.push(function);
        }
        Ok(module)
    })();
    result.map_err(|message| ParseError {
        line: current_line,
        message,
    })
}

/// An instruction's tokens without its trailing location, `@line:column:len`, if any.
fn located(mut parts: Vec<&str>) -> Result<(Vec<&str>, Loc), String> {
    let Some(last) = parts.last().and_then(|part| part.strip_prefix('@')) else {
        return Ok((parts, Loc::default()));
    };
    let mut numbers = last.split(':').map(|n| n.parse::<u32>());
    let (Some(Ok(line)), Some(Ok(column)), Some(Ok(len)), None) =
        (numbers.next(), numbers.next(), numbers.next(), numbers.next())
    else {
        return Err(format!("invalid location @{last}"));
    };
    parts.pop();
    Ok((parts, Loc { line, column, len }))
}

fn write_loc(out: &mut String, loc: Loc) {
    if loc.is_known() {
        write!(out, " @{}:{}:{}", loc.line, loc.column, loc.len).unwrap();
    }
}

fn tokens(line: &str) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let end = if let Some(quoted) = rest.strip_prefix('"') {
            let mut escaped = false;
            let mut end = None;
            for (index, ch) in quoted.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    end = Some(index + 2);
                    break;
                }
            }
            let end = end.ok_or("unterminated string")?;
            if rest[end..].starts_with(|ch: char| !ch.is_whitespace()) {
                return Err("expected whitespace after string".into());
            }
            end
        } else {
            rest.find(char::is_whitespace).unwrap_or(rest.len())
        };
        parts.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Ok(parts)
}

type Parts<'a> = std::vec::IntoIter<&'a str>;

fn required<'a>(parts: &mut Parts<'a>) -> Result<&'a str, String> {
    parts.next().ok_or_else(|| "missing operand".into())
}

fn expect(parts: &mut Parts<'_>, expected: &str) -> Result<(), String> {
    if required(parts)? == expected {
        Ok(())
    } else {
        Err(format!("expected {expected}"))
    }
}

fn end(mut parts: Parts<'_>) -> Result<(), String> {
    if parts.next().is_none() {
        Ok(())
    } else {
        Err("unexpected extra operand".into())
    }
}

fn number<T: std::str::FromStr>(value: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("invalid number {value}"))
}

fn reg(value: &str) -> Result<Reg, String> {
    Ok(Reg(number(
        value.strip_prefix('%').ok_or("expected %register")?,
    )?))
}

fn block_id(value: &str) -> Result<BlockId, String> {
    Ok(BlockId(number(
        value.strip_prefix('^').ok_or("expected ^block")?,
    )?))
}

fn ty(value: &str) -> Result<Type, String> {
    match value {
        "value" => Ok(Type::Value),
        "number" => Ok(Type::Number),
        "string" => Ok(Type::String),
        "boolean" => Ok(Type::Boolean),
        _ => Err(format!("unknown type {value}")),
    }
}

fn string(value: &str) -> Result<Vec<u16>, String> {
    let mut chars = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or("expected quoted string")?
        .chars();
    let mut units = Vec::new();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => units.push(10),
                Some('r') => units.push(13),
                Some('t') => units.push(9),
                Some(ch @ ('"' | '\\')) => units.push(ch as u16),
                Some('u') => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        let digit = chars
                            .next()
                            .and_then(|c| c.to_digit(16))
                            .ok_or("expected four hex digits")?;
                        unit = (unit << 4) | digit as u16;
                    }
                    units.push(unit);
                }
                _ => return Err("invalid string escape".into()),
            }
        } else {
            units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
        }
    }
    Ok(units)
}

fn name(value: &str) -> Result<String, String> {
    String::from_utf16(&string(value)?).map_err(|_| "name must be valid Unicode".into())
}

fn parse_op(mut parts: Parts<'_>) -> Result<Op, String> {
    let opcode = required(&mut parts)?;
    let op = match opcode {
        "number" => {
            let value = required(&mut parts)?;
            let value = match value.strip_prefix("0x") {
                Some(hex) if hex.len() == 16 => {
                    f64::from_bits(u64::from_str_radix(hex, 16).map_err(|_| "invalid number bits")?)
                }
                _ => number(value)?,
            };
            Op::ConstNumber(value)
        }
        "string" => Op::ConstString(string(required(&mut parts)?)?),
        "boolean" => Op::ConstBoolean(
            required(&mut parts)?
                .parse()
                .map_err(|_| "expected true or false")?,
        ),
        "undefined" => Op::Undefined,
        "null" => Op::Null,
        "box" => Op::ToValue(reg(required(&mut parts)?)?),
        "truthy" => Op::Truthy(reg(required(&mut parts)?)?),
        "primitive" => Op::Primitive(reg(required(&mut parts)?)?),
        "plain_part" => Op::PlainPart(reg(required(&mut parts)?)?),
        "js_neg" => Op::JsNeg(reg(required(&mut parts)?)?),
        "not" => Op::Not(reg(required(&mut parts)?)?),
        "typeof" => Op::TypeOf(reg(required(&mut parts)?)?),
        "js_bit_not" => Op::JsBitNot(reg(required(&mut parts)?)?),
        "bigint" => Op::ConstBigInt(required(&mut parts)?.to_string()),
        name if UnaryOp::ALL.iter().any(|op| op.name() == name) => {
            let op = *UnaryOp::ALL.iter().find(|op| op.name() == name).unwrap();
            Op::JsUnary(op, reg(required(&mut parts)?)?)
        }
        name if NumericOp::ALL.iter().any(|op| op.name() == name) => {
            let op = *NumericOp::ALL.iter().find(|op| op.name() == name).unwrap();
            Op::JsNumeric(op, reg(required(&mut parts)?)?, reg(required(&mut parts)?)?)
        }
        "number_neg" => Op::NumberNeg(reg(required(&mut parts)?)?),
        "new_object" => Op::NewObject,
        "new_prototype" => Op::NewPrototype(reg(required(&mut parts)?)?),
        "get_prop" => Op::GetProp(reg(required(&mut parts)?)?, string(required(&mut parts)?)?),
        "set_prop" => Op::SetProp(
            reg(required(&mut parts)?)?,
            string(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
        ),
        "define_prop" => Op::DefineProp(
            reg(required(&mut parts)?)?,
            string(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
        ),
        "get_index" => Op::GetIndex(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "set_index" => Op::SetIndex(
            reg(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
        ),
        "has_prop" => Op::HasProp(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "with_has" => Op::WithHas(reg(required(&mut parts)?)?, string(required(&mut parts)?)?),
        "iter_len" => Op::IterLen(reg(required(&mut parts)?)?),
        "this" => Op::This,
        "callee" => Op::Callee,
        "resume_mode" => Op::ResumeMode,
        "suspend" => Op::Suspend(reg(required(&mut parts)?)?),
        "yield" => Op::Yield(reg(required(&mut parts)?)?),
        "resume" => Op::Resume(
            reg(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
            reg(required(&mut parts)?)?,
        ),
        "stack" => Op::Stack,
        "async_step" => {
            let word = required(&mut parts)?;
            let Some(&(step, _)) = AsyncOp::ALL.iter().find(|(_, name)| *name == word) else {
                return Err(format!("unknown async step {word}"));
            };
            return Ok(Op::AsyncStep {
                step,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "native" => {
            let name = name(required(&mut parts)?)?;
            return Ok(Op::Native {
                name,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "copy_props" => {
            return Ok(Op::CopyProps {
                target: reg(required(&mut parts)?)?,
                src: reg(required(&mut parts)?)?,
                excluded: parts.map(string).collect::<Result<_, _>>()?,
            });
        }
        "array_push" => Op::ArrayPush(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "array_extend" => {
            Op::ArrayExtend(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?)
        }
        "intrinsics" => {
            return Ok(Op::Intrinsics(parts.map(reg).collect::<Result<_, _>>()?));
        }
        "call_method_spread" => Op::CallMethodSpread {
            object: reg(required(&mut parts)?)?,
            name: string(required(&mut parts)?)?,
            args: reg(required(&mut parts)?)?,
        },
        "arm_super" => Op::ArmSuper,
        "call_forward" => Op::CallForward {
            callee: reg(required(&mut parts)?)?,
            this: reg(required(&mut parts)?)?,
            given: reg(required(&mut parts)?)?,
        },
        "call_spread" => {
            return Ok(Op::CallSpread {
                callee: reg(required(&mut parts)?)?,
                this: reg(required(&mut parts)?)?,
                args: reg(required(&mut parts)?)?,
                lead: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "new_object_proto" => Op::NewObjectProto(reg(required(&mut parts)?)?),
        "new_instance" => Op::NewInstance(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "make_class" => Op::MakeClass(reg(required(&mut parts)?)?),
        "construct_result" => {
            Op::ConstructResult(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?)
        }
        "instance_of" => Op::InstanceOf(reg(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "call_this" => {
            return Ok(Op::CallThis {
                callee: reg(required(&mut parts)?)?,
                this: reg(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "new_array" => return Ok(Op::NewArray(parts.map(reg).collect::<Result<_, _>>()?)),
        "call_method" => {
            return Ok(Op::CallMethod {
                object: reg(required(&mut parts)?)?,
                name: string(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "free_get" => {
            return Ok(Op::FreeGet {
                name: string(required(&mut parts)?)?,
                callee: reg(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "free_set" => {
            return Ok(Op::FreeSet {
                name: string(required(&mut parts)?)?,
                callee: reg(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "typed_get" => Op::TypedGet(number(required(&mut parts)?)?, ty(required(&mut parts)?)?),
        "typed_set" => Op::TypedSet(number(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "local_declare" => Op::LocalDeclare(number(required(&mut parts)?)?),
        "try_enter" => Op::TryEnter(block_id(required(&mut parts)?)?, parts.next() == Some("passes")),
        "try_exit" => Op::TryExit(number(required(&mut parts)?)?),
        "local_get" => Op::LocalGet(number(required(&mut parts)?)?),
        "global_get" => Op::GlobalGet(number(required(&mut parts)?)?),
        "global_init" => Op::GlobalInit(number(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "global_set" => Op::GlobalSet(number(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "local_init" => Op::LocalInit(number(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "local_set" => Op::LocalSet(number(required(&mut parts)?)?, reg(required(&mut parts)?)?),
        "closure" => {
            return Ok(Op::Closure {
                function: name(required(&mut parts)?)?,
                captures: parts.map(number).collect::<Result<_, _>>()?,
            });
        }
        "call_value" => {
            return Ok(Op::CallValue {
                callee: reg(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "call" => {
            return Ok(Op::Call {
                function: name(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "host_call" => {
            return Ok(Op::HostCall {
                module: name(required(&mut parts)?)?,
                export: name(required(&mut parts)?)?,
                args: parts.map(reg).collect::<Result<_, _>>()?,
            });
        }
        "js_add" | "js_sub" | "js_mul" | "js_div" | "js_less" | "number_add" | "number_sub"
        | "number_mul" | "number_div" | "number_less" | "string_add" | "js_less_eq" | "js_greater" | "js_greater_eq"
        | "number_less_eq" | "js_rem" | "number_rem" | "strict_eq" | "loose_eq" => {
            let a = reg(required(&mut parts)?)?;
            let b = reg(required(&mut parts)?)?;
            match opcode {
                "js_add" => Op::JsAdd(a, b),
                "js_sub" => Op::JsSub(a, b),
                "js_mul" => Op::JsMul(a, b),
                "js_div" => Op::JsDiv(a, b),
                "js_less" => Op::JsLess(a, b),
                "js_greater" => Op::JsGreater(a, b),
                "number_add" => Op::NumberAdd(a, b),
                "number_sub" => Op::NumberSub(a, b),
                "number_mul" => Op::NumberMul(a, b),
                "number_div" => Op::NumberDiv(a, b),
                "number_less" => Op::NumberLess(a, b),
                "js_less_eq" => Op::JsLessEq(a, b),
                "js_greater_eq" => Op::JsGreaterEq(a, b),
                "number_less_eq" => Op::NumberLessEq(a, b),
                "js_rem" => Op::JsRem(a, b),
                "number_rem" => Op::NumberRem(a, b),
                "strict_eq" => Op::StrictEq(a, b),
                "loose_eq" => Op::LooseEq(a, b),
                _ => Op::StringAdd(a, b),
            }
        }
        _ => return Err(format!("unknown operation {opcode}")),
    };
    end(parts)?;
    Ok(op)
}

fn target(tokens: &[&str]) -> Result<Target, String> {
    let (block, args) = tokens.split_first().ok_or("expected branch target")?;
    Ok(Target {
        block: block_id(block)?,
        args: args.iter().copied().map(reg).collect::<Result<_, _>>()?,
    })
}

fn split<'a, 'b>(
    tokens: &'b [&'a str],
    delimiter: &str,
) -> Result<(&'b [&'a str], &'b [&'a str]), String> {
    let index = tokens
        .iter()
        .position(|&token| token == delimiter)
        .ok_or_else(|| format!("expected {delimiter}"))?;
    Ok((&tokens[..index], &tokens[index + 1..]))
}

fn parse_terminator(command: &str, mut parts: Parts<'_>) -> Result<Terminator, String> {
    match command {
        "return" => {
            let register = reg(required(&mut parts)?)?;
            end(parts)?;
            Ok(Terminator::Return(register))
        }
        "throw" => {
            let register = reg(required(&mut parts)?)?;
            end(parts)?;
            Ok(Terminator::Throw(register))
        }
        "jump" => Ok(Terminator::Jump(target(parts.as_slice())?)),
        "branch" => {
            let condition = reg(required(&mut parts)?)?;
            let (on_true, on_false) = split(parts.as_slice(), "else")?;
            Ok(Terminator::Branch {
                condition,
                on_true: target(on_true)?,
                on_false: target(on_false)?,
            })
        }
        "guard" => {
            let ty = ty(required(&mut parts)?)?;
            let (values, edges) = split(parts.as_slice(), "then")?;
            let (on_match, on_other) = split(edges, "else")?;
            Ok(Terminator::Guard {
                ty,
                values: values.iter().copied().map(reg).collect::<Result<_, _>>()?,
                on_match: target(on_match)?,
                on_other: target(on_other)?,
            })
        }
        "switch" => {
            let value = reg(required(&mut parts)?)?;
            let (cases, default) = split(parts.as_slice(), "else")?;
            // Each is `case`, the literal, then its target.
            let cases = cases
                .split(|&token| token == "case")
                .skip(1)
                .map(|case| {
                    let (literal, edge) = case.split_first().ok_or("expected a case")?;
                    let literal = match literal.starts_with('"') {
                        true => Case::String(string(literal)?),
                        false => Case::Number(number(literal)?),
                    };
                    Ok((literal, target(edge)?))
                })
                .collect::<Result<_, String>>()?;
            Ok(Terminator::Switch { value, cases, default: target(default)? })
        }
        _ => Err(format!("unknown terminator {command}")),
    }
}

fn type_name(ty: Type) -> &'static str {
    match ty {
        Type::Value => "value",
        Type::Number => "number",
        Type::String => "string",
        Type::Boolean => "boolean",
    }
}

fn quote(units: impl IntoIterator<Item = u16>) -> String {
    let mut output = String::from("\"");
    for unit in units {
        match char::from_u32(u32::from(unit)) {
            Some(ch @ ('"' | '\\')) => {
                output.push('\\');
                output.push(ch);
            }
            Some(ch) if !ch.is_control() && !matches!(ch, '\u{2028}' | '\u{2029}') => {
                output.push(ch)
            }
            _ => write!(output, "\\u{unit:04x}").unwrap(),
        }
    }
    output.push('"');
    output
}

fn write_regs(out: &mut String, args: &[Reg]) {
    for arg in args {
        write!(out, " %{}", arg.0).unwrap();
    }
}

fn write_target(out: &mut String, target: &Target) {
    write!(out, " ^{}", target.block.0).unwrap();
    write_regs(out, &target.args);
}

fn write_op(out: &mut String, op: &Op) {
    let (opcode, a, b) = match op {
        Op::JsAdd(a, b) => ("js_add", a, b),
        Op::JsSub(a, b) => ("js_sub", a, b),
        Op::JsMul(a, b) => ("js_mul", a, b),
        Op::JsDiv(a, b) => ("js_div", a, b),
        Op::JsLess(a, b) => ("js_less", a, b),
        Op::JsGreater(a, b) => ("js_greater", a, b),
        Op::NumberAdd(a, b) => ("number_add", a, b),
        Op::NumberSub(a, b) => ("number_sub", a, b),
        Op::NumberMul(a, b) => ("number_mul", a, b),
        Op::NumberDiv(a, b) => ("number_div", a, b),
        Op::NumberLess(a, b) => ("number_less", a, b),
        Op::StringAdd(a, b) => ("string_add", a, b),
        Op::JsLessEq(a, b) => ("js_less_eq", a, b),
        Op::JsGreaterEq(a, b) => ("js_greater_eq", a, b),
        Op::NumberLessEq(a, b) => ("number_less_eq", a, b),
        Op::JsRem(a, b) => ("js_rem", a, b),
        Op::NumberRem(a, b) => ("number_rem", a, b),
        Op::StrictEq(a, b) => ("strict_eq", a, b),
        Op::LooseEq(a, b) => ("loose_eq", a, b),
        Op::JsNumeric(op, a, b) => (op.name(), a, b),
        other => {
            match other {
                Op::ConstNumber(value) if !value.is_finite() => {
                    write!(out, "number 0x{:016x}", value.to_bits()).unwrap()
                }
                Op::ConstNumber(value) => write!(out, "number {value:?}").unwrap(),
                Op::ConstString(value) => {
                    write!(out, "string {}", quote(value.iter().copied())).unwrap()
                }
                Op::ConstBoolean(value) => write!(out, "boolean {value}").unwrap(),
                Op::Undefined => out.push_str("undefined"),
                Op::Null => out.push_str("null"),
                Op::ToValue(reg) => write!(out, "box %{}", reg.0).unwrap(),
                Op::Truthy(reg) => write!(out, "truthy %{}", reg.0).unwrap(),
                Op::Primitive(reg) => write!(out, "primitive %{}", reg.0).unwrap(),
                Op::PlainPart(reg) => write!(out, "plain_part %{}", reg.0).unwrap(),
                Op::JsNeg(reg) => write!(out, "js_neg %{}", reg.0).unwrap(),
                Op::Not(reg) => write!(out, "not %{}", reg.0).unwrap(),
                Op::TypeOf(reg) => write!(out, "typeof %{}", reg.0).unwrap(),
                Op::JsBitNot(reg) => write!(out, "js_bit_not %{}", reg.0).unwrap(),
                Op::JsUnary(op, reg) => write!(out, "{} %{}", op.name(), reg.0).unwrap(),
                Op::ConstBigInt(digits) => write!(out, "bigint {digits}").unwrap(),
                Op::NumberNeg(reg) => write!(out, "number_neg %{}", reg.0).unwrap(),
                Op::NewObject => out.push_str("new_object"),
                Op::NewPrototype(object) => write!(out, "new_prototype %{}", object.0).unwrap(),
                Op::GetProp(object, name) => {
                    write!(out, "get_prop %{} {}", object.0, quote(name.iter().copied())).unwrap()
                }
                Op::SetProp(object, name, value) => write!(
                    out,
                    "set_prop %{} {} %{}",
                    object.0,
                    quote(name.iter().copied()),
                    value.0
                )
                .unwrap(),
                Op::DefineProp(object, name, value) => write!(
                    out,
                    "define_prop %{} {} %{}",
                    object.0,
                    quote(name.iter().copied()),
                    value.0
                )
                .unwrap(),
                Op::GetIndex(object, key) => {
                    write!(out, "get_index %{} %{}", object.0, key.0).unwrap()
                }
                Op::SetIndex(object, key, value) => {
                    write!(out, "set_index %{} %{} %{}", object.0, key.0, value.0).unwrap()
                }
                Op::WithHas(object, name) => {
                    write!(out, "with_has %{} {}", object.0, quote(name.iter().copied())).unwrap()
                }
                Op::HasProp(key, object) => write!(out, "has_prop %{} %{}", key.0, object.0).unwrap(),
                Op::IterLen(iterable) => write!(out, "iter_len %{}", iterable.0).unwrap(),
                Op::This => out.push_str("this"),
                Op::Callee => out.push_str("callee"),
                Op::ResumeMode => out.push_str("resume_mode"),
                Op::Suspend(value) => write!(out, "suspend %{}", value.0).unwrap(),
                Op::Yield(value) => write!(out, "yield %{}", value.0).unwrap(),
                Op::Resume(generator, value, mode) => {
                    write!(out, "resume %{} %{} %{}", generator.0, value.0, mode.0).unwrap()
                }
                Op::Stack => out.push_str("stack"),
                Op::AsyncStep { step, args } => {
                    write!(out, "async_step {}", step.name()).unwrap();
                    write_regs(out, args);
                }
                Op::Native { name, args } => {
                    write!(out, "native {}", quote(name.encode_utf16())).unwrap();
                    write_regs(out, args);
                }
                Op::CopyProps { target, src, excluded } => {
                    write!(out, "copy_props %{} %{}", target.0, src.0).unwrap();
                    for name in excluded {
                        write!(out, " {}", quote(name.iter().copied())).unwrap();
                    }
                }
                Op::ArrayPush(array, value) => {
                    write!(out, "array_push %{} %{}", array.0, value.0).unwrap()
                }
                Op::ArrayExtend(array, value) => {
                    write!(out, "array_extend %{} %{}", array.0, value.0).unwrap()
                }
                Op::Intrinsics(classes) => {
                    out.push_str("intrinsics");
                    write_regs(out, classes);
                }
                Op::CallMethodSpread { object, name, args } => write!(
                    out,
                    "call_method_spread %{} {} %{}",
                    object.0,
                    quote(name.iter().copied()),
                    args.0
                )
                .unwrap(),
                Op::ArmSuper => out.push_str("arm_super"),
                Op::CallForward { callee, this, given } => {
                    write!(out, "call_forward %{} %{} %{}", callee.0, this.0, given.0).unwrap()
                }
                Op::CallSpread { callee, this, args, lead } => {
                    write!(out, "call_spread %{} %{} %{}", callee.0, this.0, args.0).unwrap();
                    write_regs(out, lead);
                }
                Op::NewObjectProto(proto) => write!(out, "new_object_proto %{}", proto.0).unwrap(),
                Op::NewInstance(callee, proto) => {
                    write!(out, "new_instance %{} %{}", callee.0, proto.0).unwrap()
                }
                Op::MakeClass(ctor) => write!(out, "make_class %{}", ctor.0).unwrap(),
                Op::ConstructResult(value, object) => {
                    write!(out, "construct_result %{} %{}", value.0, object.0).unwrap()
                }
                Op::InstanceOf(value, class) => {
                    write!(out, "instance_of %{} %{}", value.0, class.0).unwrap()
                }
                Op::CallThis { callee, this, args } => {
                    write!(out, "call_this %{} %{}", callee.0, this.0).unwrap();
                    write_regs(out, args);
                }
                Op::NewArray(items) => {
                    out.push_str("new_array");
                    write_regs(out, items);
                }
                Op::CallMethod { object, name, args } => {
                    write!(out, "call_method %{} {}", object.0, quote(name.iter().copied())).unwrap();
                    write_regs(out, args);
                }
                Op::FreeGet { name, callee, args } => {
                    write!(out, "free_get {} %{}", quote(name.iter().copied()), callee.0).unwrap();
                    write_regs(out, args);
                }
                Op::FreeSet { name, callee, args } => {
                    write!(out, "free_set {} %{}", quote(name.iter().copied()), callee.0).unwrap();
                    write_regs(out, args);
                }
                Op::TypedGet(slot, ty) => {
                    write!(out, "typed_get {slot} {}", type_name(*ty)).unwrap()
                }
                Op::TypedSet(slot, reg) => write!(out, "typed_set {slot} %{}", reg.0).unwrap(),
                Op::LocalDeclare(slot) => write!(out, "local_declare {slot}").unwrap(),
                Op::TryEnter(handler, passes) => {
                    write!(out, "try_enter ^{}{}", handler.0, if *passes { " passes" } else { "" }).unwrap();
                }
                Op::TryExit(count) => write!(out, "try_exit {count}").unwrap(),
                Op::LocalGet(slot) => write!(out, "local_get {slot}").unwrap(),
                Op::GlobalGet(slot) => write!(out, "global_get {slot}").unwrap(),
                Op::GlobalInit(slot, reg) => write!(out, "global_init {slot} %{}", reg.0).unwrap(),
                Op::GlobalSet(slot, reg) => write!(out, "global_set {slot} %{}", reg.0).unwrap(),
                Op::LocalInit(slot, reg) => write!(out, "local_init {slot} %{}", reg.0).unwrap(),
                Op::LocalSet(slot, reg) => write!(out, "local_set {slot} %{}", reg.0).unwrap(),
                Op::Closure { function, captures } => {
                    write!(out, "closure {}", quote(function.encode_utf16())).unwrap();
                    for slot in captures {
                        write!(out, " {slot}").unwrap();
                    }
                }
                Op::CallValue { callee, args } => {
                    write!(out, "call_value %{}", callee.0).unwrap();
                    write_regs(out, args);
                }
                Op::Call { function, args } => {
                    write!(out, "call {}", quote(function.encode_utf16())).unwrap();
                    write_regs(out, args);
                }
                Op::HostCall {
                    module,
                    export,
                    args,
                } => {
                    write!(
                        out,
                        "host_call {} {}",
                        quote(module.encode_utf16()),
                        quote(export.encode_utf16())
                    )
                    .unwrap();
                    write_regs(out, args);
                }
                _ => unreachable!(),
            }
            return;
        }
    };
    write!(out, "{opcode} %{} %{}", a.0, b.0).unwrap();
}

pub fn print(module: &Module) -> String {
    let mut out = format!("vela-ir {}\n", module.version);
    for function in &module.functions {
        write!(out, "\nfn {}", quote(function.name.encode_utf16())).unwrap();
        if function.locals != 0 || function.captures != 0 {
            write!(
                out,
                " locals {} captures {}",
                function.locals, function.captures
            )
            .unwrap();
        }
        if function.rest {
            out.push_str(" rest");
        }
        if function.counting {
            out.push_str(" counting");
        }
        if !function.file.is_empty() {
            write!(out, " file {}", quote(function.file.encode_utf16())).unwrap();
        }
        if !function.display.is_empty() {
            write!(out, " display {}", quote(function.display.encode_utf16())).unwrap();
        }
        match function.shown {
            Shown::Place => {}
            Shown::Eval => out.push_str(" shown eval"),
            Shown::BuiltIn => out.push_str(" shown builtin"),
            Shown::Helper => out.push_str(" shown helper"),
            Shown::Native => out.push_str(" shown native"),
            Shown::Next => out.push_str(" shown next"),
        }
        if !function.js_name.is_empty() {
            write!(out, " jsname {}", quote(function.js_name.encode_utf16())).unwrap();
        }
        if function.length != 0 {
            write!(out, " length {}", function.length).unwrap();
        }
        if function.constructible {
            out.push_str(" new");
        }
        if function.fresh {
            out.push_str(" fresh");
        }
        if function.generator {
            out.push_str(" generator");
        }
        if function.is_async {
            out.push_str(" async");
        }
        if function.realm_bound {
            out.push_str(" realm");
        }
        if function.sloppy {
            out.push_str(" sloppy");
        }
        if let Some(source) = &function.source {
            write!(out, " source {}", quote(source.get().encode_utf16())).unwrap();
        }
        if function.names.iter().any(|name| !name.is_empty()) {
            out.push_str(" names");
            for name in &function.names {
                write!(out, " {}", quote(name.encode_utf16())).unwrap();
            }
        }
        if let Some(slot) = function.derived_this {
            write!(out, " derived {slot}").unwrap();
        }
        if let Some(slot) = function.parent_cell {
            write!(out, " parent_cell {slot}").unwrap();
        }
        if function.forwarding {
            out.push_str(" forwarding");
        }
        if function.fixed != 0 {
            write!(out, " fixed {}", function.fixed).unwrap();
        }
        if !function.global_names.is_empty() {
            out.push_str(" globals");
            for (slot, name) in &function.global_names {
                write!(out, " {slot} {}", quote(name.encode_utf16())).unwrap();
            }
        }
        out.push('\n');
        for slot in &function.type_slots {
            let evidence = match slot.evidence {
                Evidence::Annotation => "annotation",
                Evidence::LocalInference => "inference",
                Evidence::RuntimeCheck => "check",
                Evidence::HostConversion => "host",
                Evidence::Observation => "observation",
            };
            writeln!(
                out,
                "  slot ^{} %{} {} {evidence}",
                slot.block.0,
                slot.reg.0,
                type_name(slot.proposed)
            )
            .unwrap();
        }
        for block in &function.blocks {
            write!(out, "  block ^{}", block.id.0).unwrap();
            for (register, ty) in &block.params {
                write!(out, " %{} {}", register.0, type_name(*ty)).unwrap();
            }
            out.push('\n');
            for instruction in &block.instructions {
                write!(out, "    %{} = ", instruction.dst.0).unwrap();
                write_op(&mut out, &instruction.op);
                write_loc(&mut out, instruction.loc);
                out.push('\n');
            }
            out.push_str("    ");
            match &block.terminator {
                Terminator::Return(reg) => write!(out, "return %{}", reg.0).unwrap(),
                Terminator::Throw(reg) => write!(out, "throw %{}", reg.0).unwrap(),
                Terminator::Jump(target) => {
                    out.push_str("jump");
                    write_target(&mut out, target);
                }
                Terminator::Branch {
                    condition,
                    on_true,
                    on_false,
                } => {
                    write!(out, "branch %{}", condition.0).unwrap();
                    write_target(&mut out, on_true);
                    out.push_str(" else");
                    write_target(&mut out, on_false);
                }
                Terminator::Guard {
                    ty,
                    values,
                    on_match,
                    on_other,
                } => {
                    write!(out, "guard {}", type_name(*ty)).unwrap();
                    write_regs(&mut out, values);
                    out.push_str(" then");
                    write_target(&mut out, on_match);
                    out.push_str(" else");
                    write_target(&mut out, on_other);
                }
                Terminator::Switch { value, cases, default } => {
                    write!(out, "switch %{}", value.0).unwrap();
                    for (case, target) in cases {
                        match case {
                            Case::Number(number) => write!(out, " case {number:?}").unwrap(),
                            Case::String(units) => write!(out, " case {}", quote(units.iter().copied())).unwrap(),
                        }
                        write_target(&mut out, target);
                    }
                    out.push_str(" else");
                    write_target(&mut out, default);
                }
            }
            write_loc(&mut out, block.loc);
            out.push('\n');
        }
        out.push_str("end\n");
    }
    out
}

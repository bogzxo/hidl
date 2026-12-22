//! A sample HIDL plugin that covers every type, an error and a panic.

use hidl_plugin_sdk::prelude::*;

fn add(args: &[Value]) -> Result<Value, String> {
    args.int(0)?
        .checked_add(args.int(1)?)
        .map(Value::Int)
        .ok_or_else(|| "overflow".to_owned())
}

fn scale(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Float(args.float(0)? * args.float(1)?))
}

fn greet(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Text(format!("hello, {}", args.text(0)?)))
}

fn flip(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bytes(args.bytes(0)?.iter().rev().copied().collect()))
}

fn negate(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(!args.boolean(0)?))
}

fn total(args: &[Value]) -> Result<Value, String> {
    let mut sum = 0i64;
    for value in args.list(0)? {
        let value = value.as_int().ok_or("every item must be an int")?;
        sum = sum.checked_add(value).ok_or("overflow")?;
    }
    Ok(Value::Int(sum))
}

/// The entries of a map in reverse order.
fn reversed(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Map(args.map(0)?.iter().rev().cloned().collect()))
}

fn echo(args: &[Value]) -> Result<Value, String> {
    args.value(0).cloned()
}

fn refuse(args: &[Value]) -> Result<Value, String> {
    Err(format!("refused: {}", args.text(0)?))
}

fn boom(_: &[Value]) -> Result<Value, String> {
    panic!("boom went the plugin")
}

hidl_plugin! {
    name: "sample",
    version: "0.1.0",
    functions: [
        add(a: int, b: int) -> int: "Add two numbers.",
        scale(value: float, factor: float) -> float: "Multiply two numbers.",
        greet(name: text) -> text: "Say hello.",
        flip(data: bytes) -> bytes: "Reverse the bytes.",
        negate(flag: bool) -> bool: "Turn a flag around.",
        total(values: list) -> int: "Sum a list of ints.",
        reversed(entries: map) -> map: "Reverse the entries of a map.",
        echo(value: dynamic) -> dynamic: "Return the value unchanged.",
        refuse(reason: text) -> text: "Always fail with the reason.",
        boom() -> int: "Panic.",
    ]
}

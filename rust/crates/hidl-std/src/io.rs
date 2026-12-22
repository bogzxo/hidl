//! Script output: `print`, `println` and `log.*` write to the host's output
//! sink ([`hidl_runtime::Heap::write_output`]). The library never touches
//! stdout, so a DAP session that speaks the protocol there stays intact; the
//! host drains [`hidl_runtime::Vm::take_output`] to wherever it shows output.
use super::*;

fn render(h: &Heap, v: &V) -> Result<String> {
    Ok(match v {
        V::Text(s) | V::Motion(s) => s.as_str().to_owned(),
        V::Int(n) => n.to_string(),
        V::Bool(b) => b.to_string(),
        V::Null => "null".to_owned(),
        V::F64(x) if x.is_infinite() => if *x < 0.0 { "-Infinity" } else { "Infinity" }.to_owned(),
        V::F32(x) if x.is_infinite() => if *x < 0.0 { "-Infinity" } else { "Infinity" }.to_owned(),
        V::F64(x) => x.to_string(),
        V::F32(x) => x.to_string(),
        other => match data::encode(h, other, true)? {
            V::Text(s) => s.as_str().to_owned(),
            _ => return Err(Error::Argument(0)),
        },
    })
}

fn emit(h: &mut Heap, prefix: &str, v: &V, newline: bool) -> Result<V> {
    let mut line = String::from(prefix);
    append(&mut line, &render(h, v)?)?;
    if newline {
        line.push('\n');
    }
    h.write_output(&line);
    Ok(V::Null)
}

pub(super) const FUNCTIONS: &[Export] = exports! {
    "print"(value:"dynamic")->"unit"=>|h,a|emit(h,"",&a[0],false),
    "println"(value:"dynamic")->"unit"=>|h,a|emit(h,"",&a[0],true),
    "log.info"(value:"dynamic")->"unit"=>|h,a|emit(h,"[info] ",&a[0],true),
    "log.warn"(value:"dynamic")->"unit"=>|h,a|emit(h,"[warn] ",&a[0],true),
    "log.error"(value:"dynamic")->"unit"=>|h,a|emit(h,"[error] ",&a[0],true),
};

//! Script output: `print`, `println` and `log.*` write to the host's output
//! sink ([`hidl_runtime::Heap::write_output`]). The library never touches
//! stdout, so a DAP session that speaks the protocol there stays intact; the
//! host drains [`hidl_runtime::Vm::take_output`] to wherever it shows output.
use super::*;

fn emit(h: &mut Heap, prefix: &str, v: &V, newline: bool) -> Result<V> {
    let mut line = String::from(prefix);
    append(&mut line, &h.show(v))?;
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

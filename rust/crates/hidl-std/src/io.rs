//! Script output: `print`, `println` and `log.*` write to the host's output
//! sink ([`hidl_runtime::Heap::write_output`]). The library never touches
//! stdout, so a DAP session that speaks the protocol there stays intact; the
//! host drains [`hidl_runtime::Vm::take_output`] to wherever it shows output.
use super::*;
use std::sync::OnceLock;

/// Writes the output so far and waits for a line somebody types, without its end. `None` when no more comes.
pub type Reader = fn(output: &str) -> Option<String>;
static READER: OnceLock<Reader> = OnceLock::new();

/// Lets `read_line` ask somebody. Only a program of the command line does this. A game has nobody at a terminal,
/// and a debugger speaks its protocol there, so without it `read_line` gives `null` at once. A machine with an input of its own,
/// see [`Heap::set_input`], asks nobody.
pub fn read_lines_with(reader: Reader) {
    // Every program of the process shares the one terminal, so the first says all there is to say.
    let _ = READER.set(reader);
}

fn read_line(h: &mut Heap, _: &[V]) -> Result<V> {
    if let Some(line) = h.next_line() {
        return line.map_or(Ok(V::Null), |line| string(line.into()));
    }
    let Some(read) = READER.get() else {
        return Ok(V::Null);
    };
    let output = h.take_output();
    read(&output).map_or(Ok(V::Null), string)
}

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
    "read_line"()->"text?"=>read_line,
    "log.info"(value:"dynamic")->"unit"=>|h,a|emit(h,"[info] ",&a[0],true),
    "log.warn"(value:"dynamic")->"unit"=>|h,a|emit(h,"[warn] ",&a[0],true),
    "log.error"(value:"dynamic")->"unit"=>|h,a|emit(h,"[error] ",&a[0],true),
};

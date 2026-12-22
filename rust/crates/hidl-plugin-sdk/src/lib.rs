//! Write HIDL plugins in safe Rust.
//!
//! A plugin is a `cdylib` crate that lists its functions with [`hidl_plugin!`]. HIDL
//! loads it with `ffi.plugin(name)` or `ffi.load(path)`.
//!
//! ```ignore
//! use hidl_plugin_sdk::prelude::*;
//!
//! fn shout(args: &[Value]) -> Result<Value, String> {
//!     Ok(Value::Text(args.text(0)?.to_uppercase()))
//! }
//!
//! hidl_plugin! {
//!     name: "textkit",
//!     version: "0.1.0",
//!     functions: [
//!         shout(title: text) -> text: "The title in capitals.",
//!     ]
//! }
//! ```
//!
//! Parameter and result types are `int`, `float`, `text`, `bool`, `bytes`, `list`,
//! `map` and `dynamic`. A function takes the arguments as a slice and returns a value or
//! an error message. A panic is caught and reported as an error.
//!
//! Only plain data crosses the boundary, as UTF-8 JSON in which bytes are written as
//! `{"$bytes": "<base64>"}`. Nothing depends on the Rust ABI or the compiler version.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

pub use abi::{Entry, HidlOwned, HidlPluginV1, HidlSlice};

/// The version of the binary interface described by [`HidlPluginV1`].
pub const ABI_VERSION: u32 = 1;
/// The symbol every plugin exports.
pub const ENTRY_SYMBOL: &str = "hidl_plugin_v1";
/// The deepest nesting of lists and maps that can cross the boundary.
pub const MAX_DEPTH: usize = 160;

/// What plugin authors need.
pub mod prelude {
    pub use crate::hidl_plugin;
    pub use crate::{Args, PluginValue as Value};
}

/// A value crossing the plugin boundary. Maps keep their order.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PluginValue {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<PluginValue>),
    Map(Vec<(String, PluginValue)>),
}

impl PluginValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }
    /// A float, or an int widened to one.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(*value),
            Self::Int(value) => Some(*value as f64),
            _ => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(value) => Some(value),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[PluginValue]> {
        match self {
            Self::List(value) => Some(value),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&[(String, PluginValue)]> {
        match self {
            Self::Map(value) => Some(value),
            _ => None,
        }
    }
    /// The entry of a map under `key`.
    pub fn get(&self, key: &str) -> Option<&PluginValue> {
        self.as_map()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }
}

impl From<bool> for PluginValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<i64> for PluginValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}
impl From<f64> for PluginValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}
impl From<&str> for PluginValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}
impl From<String> for PluginValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// Typed access to the arguments of a plugin function. Each method fails with a message
/// naming the argument.
pub trait Args {
    fn value(&self, index: usize) -> Result<&PluginValue, String>;
    fn boolean(&self, index: usize) -> Result<bool, String>;
    fn int(&self, index: usize) -> Result<i64, String>;
    /// Accepts an int as well.
    fn float(&self, index: usize) -> Result<f64, String>;
    fn text(&self, index: usize) -> Result<&str, String>;
    fn bytes(&self, index: usize) -> Result<&[u8], String>;
    fn list(&self, index: usize) -> Result<&[PluginValue], String>;
    fn map(&self, index: usize) -> Result<&[(String, PluginValue)], String>;
}

fn expected(index: usize, kind: &str) -> String {
    format!("argument {} must be {kind}", index + 1)
}

impl Args for [PluginValue] {
    fn value(&self, index: usize) -> Result<&PluginValue, String> {
        self.get(index)
            .ok_or_else(|| format!("argument {} is missing", index + 1))
    }
    fn boolean(&self, index: usize) -> Result<bool, String> {
        Args::value(self, index)?
            .as_bool()
            .ok_or_else(|| expected(index, "a bool"))
    }
    fn int(&self, index: usize) -> Result<i64, String> {
        Args::value(self, index)?
            .as_int()
            .ok_or_else(|| expected(index, "an int"))
    }
    fn float(&self, index: usize) -> Result<f64, String> {
        Args::value(self, index)?
            .as_float()
            .ok_or_else(|| expected(index, "a number"))
    }
    fn text(&self, index: usize) -> Result<&str, String> {
        Args::value(self, index)?
            .as_text()
            .ok_or_else(|| expected(index, "text"))
    }
    fn bytes(&self, index: usize) -> Result<&[u8], String> {
        Args::value(self, index)?
            .as_bytes()
            .ok_or_else(|| expected(index, "bytes"))
    }
    fn list(&self, index: usize) -> Result<&[PluginValue], String> {
        Args::value(self, index)?
            .as_list()
            .ok_or_else(|| expected(index, "a list"))
    }
    fn map(&self, index: usize) -> Result<&[(String, PluginValue)], String> {
        Args::value(self, index)?
            .as_map()
            .ok_or_else(|| expected(index, "a map"))
    }
}

// ---- wire format ---------------------------------------------------------------

/// Write a value as the JSON that crosses the boundary.
pub fn encode(value: &PluginValue) -> Result<String, String> {
    let mut out = String::new();
    write_value(&mut out, value, 0)?;
    Ok(out)
}

/// Write an argument list.
pub fn encode_list(values: &[PluginValue]) -> Result<String, String> {
    let mut out = String::new();
    write_list(&mut out, values, 0)?;
    Ok(out)
}

/// Write `text` as a JSON string.
fn write_text(out: &mut String, text: &str) -> Result<(), String> {
    out.push_str(&serde_json::to_string(text).map_err(|e| e.to_string())?);
    Ok(())
}

fn write_list(out: &mut String, values: &[PluginValue], depth: usize) -> Result<(), String> {
    out.push('[');
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_value(out, value, depth + 1)?;
    }
    out.push(']');
    Ok(())
}

fn write_value(out: &mut String, value: &PluginValue, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("the value is nested too deeply".to_owned());
    }
    match value {
        PluginValue::Null => out.push_str("null"),
        PluginValue::Bool(true) => out.push_str("true"),
        PluginValue::Bool(false) => out.push_str("false"),
        PluginValue::Int(n) => out.push_str(&n.to_string()),
        PluginValue::Float(n) => {
            if !n.is_finite() {
                return Err("a number that is not finite cannot cross".to_owned());
            }
            // Keeps `.0` or an exponent, so that it reads back as a float.
            out.push_str(&serde_json::to_string(n).map_err(|e| e.to_string())?);
        }
        PluginValue::Text(text) => write_text(out, text)?,
        PluginValue::Bytes(bytes) => {
            out.push_str("{\"$bytes\":\"");
            STANDARD.encode_string(bytes, out);
            out.push_str("\"}");
        }
        PluginValue::List(values) => write_list(out, values, depth)?,
        PluginValue::Map(entries) => {
            out.push('{');
            for (index, (key, value)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_text(out, key)?;
                out.push(':');
                write_value(out, value, depth + 1)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// Read the JSON that crosses the boundary.
pub fn decode(json: &str) -> Result<PluginValue, String> {
    let mut reader = Reader { rest: json };
    let value = reader.value(0)?;
    reader.space();
    if reader.rest.is_empty() {
        Ok(value)
    } else {
        Err(malformed())
    }
}

fn malformed() -> String {
    "malformed value".to_owned()
}

/// A JSON reader that keeps the order of object entries.
struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn take(&mut self, token: &str) -> bool {
        self.space();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.take(token) {
            Ok(())
        } else {
            Err(malformed())
        }
    }

    fn text(&mut self) -> Result<String, String> {
        self.space();
        if !self.rest.starts_with('"') {
            return Err(malformed());
        }
        let mut stream = serde_json::Deserializer::from_str(self.rest).into_iter::<String>();
        let text = stream
            .next()
            .ok_or_else(malformed)?
            .map_err(|_| malformed())?;
        self.rest = &self.rest[stream.byte_offset()..];
        Ok(text)
    }

    fn number(&mut self) -> Result<PluginValue, String> {
        let length = self
            .rest
            .bytes()
            .take_while(|c| c.is_ascii_digit() || b"-+.eE".contains(c))
            .count();
        let (token, rest) = self.rest.split_at(length);
        self.rest = rest;
        if !token.contains(['.', 'e', 'E'])
            && let Ok(value) = token.parse()
        {
            return Ok(PluginValue::Int(value));
        }
        match token.parse::<f64>() {
            Ok(value) if value.is_finite() => Ok(PluginValue::Float(value)),
            _ => Err(malformed()),
        }
    }

    fn value(&mut self, depth: usize) -> Result<PluginValue, String> {
        if depth > MAX_DEPTH {
            return Err("the value is nested too deeply".to_owned());
        }
        self.space();
        if self.take("null") {
            return Ok(PluginValue::Null);
        }
        if self.take("true") {
            return Ok(PluginValue::Bool(true));
        }
        if self.take("false") {
            return Ok(PluginValue::Bool(false));
        }
        if self.rest.starts_with('"') {
            return Ok(PluginValue::Text(self.text()?));
        }
        if self.take("[") {
            let mut values = Vec::new();
            if !self.take("]") {
                loop {
                    values.push(self.value(depth + 1)?);
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect("]")?;
            }
            return Ok(PluginValue::List(values));
        }
        if self.take("{") {
            let mut entries = Vec::new();
            if !self.take("}") {
                loop {
                    let key = self.text()?;
                    self.expect(":")?;
                    entries.push((key, self.value(depth + 1)?));
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect("}")?;
            }
            if let [(key, PluginValue::Text(encoded))] = entries.as_slice()
                && key == "$bytes"
            {
                return STANDARD
                    .decode(encoded)
                    .map(PluginValue::Bytes)
                    .map_err(|_| malformed());
            }
            return Ok(PluginValue::Map(entries));
        }
        self.number()
    }
}

// ---- the plugin side ------------------------------------------------------------

/// What [`hidl_plugin!`] implements.
#[doc(hidden)]
pub trait Plugin {
    fn manifest() -> String;
    fn dispatch(function: &str, args: &[PluginValue]) -> Result<PluginValue, String>;
}

/// One function of a manifest: name, documentation, parameters and result type.
#[doc(hidden)]
pub type Function<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);

/// The manifest JSON of a plugin.
#[doc(hidden)]
pub fn manifest(name: &str, version: &str, functions: &[Function<'_>]) -> String {
    let text = |value: &str| PluginValue::Text(value.to_owned());
    let entry = |key: &str, value: PluginValue| (key.to_owned(), value);
    let functions = functions
        .iter()
        .map(|&(name, doc, params, result)| {
            let params = params
                .iter()
                .map(|&(name, kind)| {
                    PluginValue::Map(vec![
                        entry("name", text(name)),
                        entry("type", text(kind)),
                    ])
                })
                .collect();
            PluginValue::Map(vec![
                entry("name", text(name)),
                entry("doc", text(doc)),
                entry("params", PluginValue::List(params)),
                entry("result", text(result)),
            ])
        })
        .collect();
    let manifest = PluginValue::Map(vec![
        entry("name", text(name)),
        entry("version", text(version)),
        entry("abi", PluginValue::Int(i64::from(ABI_VERSION))),
        entry("functions", PluginValue::List(functions)),
    ]);
    // Text, ints, lists and maps of fixed depth always encode.
    encode(&manifest).unwrap_or_default()
}

mod abi {
    //! The only `unsafe` in the SDK: reading the raw slices of the host and handing
    //! out the plugin's own allocations.
    #![allow(unsafe_code)]

    use super::{ABI_VERSION, Plugin, PluginValue, decode, encode};
    use std::mem::ManuallyDrop;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::OnceLock;

    /// Bytes borrowed for the length of one call.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct HidlSlice {
        pub ptr: *const u8,
        pub len: usize,
    }

    /// A buffer owned by the plugin. It is released with [`HidlPluginV1::free`].
    #[repr(C)]
    pub struct HidlOwned {
        pub ptr: *mut u8,
        pub len: usize,
        pub cap: usize,
    }

    /// The table a plugin hands to the host.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct HidlPluginV1 {
        pub abi_version: u32,
        /// UTF-8 JSON, valid for the life of the library.
        pub manifest: HidlSlice,
        /// Returns 0 with the result in `out`, or 1 with an error message in `out`.
        pub call: extern "C" fn(function: HidlSlice, args: HidlSlice, out: *mut HidlOwned) -> i32,
        pub free: extern "C" fn(HidlOwned),
    }

    struct Table(HidlPluginV1);
    // SAFETY: the only pointer in the table is to a manifest that is leaked when the
    // table is built and never written again.
    unsafe impl Send for Table {}
    // SAFETY: as above, shared access only ever reads.
    unsafe impl Sync for Table {}

    /// The static storage behind a plugin's entry symbol.
    #[doc(hidden)]
    pub struct Entry(OnceLock<Table>);

    impl Entry {
        #[allow(clippy::new_without_default)]
        pub const fn new() -> Self {
            Self(OnceLock::new())
        }

        pub fn get<P: Plugin>(&'static self) -> *const HidlPluginV1 {
            let table = self.0.get_or_init(|| {
                let manifest: &'static str =
                    Box::leak(catch_unwind(P::manifest).unwrap_or_default().into_boxed_str());
                Table(HidlPluginV1 {
                    abi_version: ABI_VERSION,
                    manifest: HidlSlice {
                        ptr: manifest.as_ptr(),
                        len: manifest.len(),
                    },
                    call: call::<P>,
                    free,
                })
            });
            &table.0
        }
    }

    /// # Safety
    /// `slice` must describe `len` readable bytes that stay unchanged for `'a`, or
    /// have a length of zero.
    unsafe fn read<'a>(slice: HidlSlice) -> &'a [u8] {
        if slice.ptr.is_null() || slice.len == 0 {
            return &[];
        }
        // SAFETY: the caller promises `len` readable bytes at the non-null `ptr`.
        unsafe { std::slice::from_raw_parts(slice.ptr, slice.len) }
    }

    fn utf8(bytes: &[u8]) -> Result<&str, String> {
        std::str::from_utf8(bytes).map_err(|_| "text is not UTF-8".to_owned())
    }

    fn run<P: Plugin>(function: &[u8], args: &[u8]) -> Result<String, String> {
        let PluginValue::List(args) = decode(utf8(args)?)? else {
            return Err("the arguments are not a list".to_owned());
        };
        encode(&P::dispatch(utf8(function)?, &args)?)
    }

    extern "C" fn call<P: Plugin>(
        function: HidlSlice,
        args: HidlSlice,
        out: *mut HidlOwned,
    ) -> i32 {
        if out.is_null() {
            return 1;
        }
        // SAFETY: the host keeps both slices alive and unchanged until `call` returns,
        // which is as long as they are used here.
        let (function, args) = unsafe { (read(function), read(args)) };
        // A panic must not unwind across the C boundary.
        let outcome = catch_unwind(AssertUnwindSafe(|| run::<P>(function, args)));
        let (code, message) = match outcome {
            Ok(Ok(result)) => (0, result),
            Ok(Err(error)) => (1, error),
            Err(panic) => {
                let message = panic
                    .downcast_ref::<&str>()
                    .map(|message| (*message).to_owned())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown panic".to_owned());
                (1, format!("the plugin panicked: {message}"))
            }
        };
        let mut bytes = ManuallyDrop::new(message.into_bytes());
        let owned = HidlOwned {
            ptr: bytes.as_mut_ptr(),
            len: bytes.len(),
            cap: bytes.capacity(),
        };
        // SAFETY: `out` is non-null and the host passes a place for one `HidlOwned`.
        // `write` does not read or drop what was there.
        unsafe { out.write(owned) };
        code
    }

    extern "C" fn free(owned: HidlOwned) {
        if owned.ptr.is_null() {
            return;
        }
        // SAFETY: the host only passes back a buffer that `call` produced from a `Vec`
        // with exactly this pointer, length and capacity, and passes it once.
        drop(unsafe { Vec::from_raw_parts(owned.ptr, owned.len, owned.cap) });
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! __hidl_type {
    (int) => {
        "int"
    };
    (float) => {
        "float"
    };
    (text) => {
        "text"
    };
    (bool) => {
        "bool"
    };
    (bytes) => {
        "bytes"
    };
    (list) => {
        "list"
    };
    (map) => {
        "map"
    };
    (dynamic) => {
        "dynamic"
    };
    ($other:ident) => {
        compile_error!(concat!(
            "`",
            stringify!($other),
            "` is not a plugin type; use int, float, text, bool, bytes, list, map or dynamic"
        ))
    };
}

/// Declare the functions of a plugin and export its entry symbol. Use it once, at the
/// root of a `cdylib` crate. Each listed function has the signature
/// `fn(&[Value]) -> Result<Value, String>`.
#[macro_export]
macro_rules! hidl_plugin {
    (
        name: $name:literal,
        version: $version:literal,
        functions: [
            $(
                $function:ident ( $($param:ident : $kind:ident),* $(,)? )
                    -> $result:ident : $doc:literal
            ),* $(,)?
        ] $(,)?
    ) => {
        #[doc(hidden)]
        pub struct HidlPluginExports;

        impl $crate::Plugin for HidlPluginExports {
            fn manifest() -> ::std::string::String {
                $crate::manifest($name, $version, &[
                    $((
                        stringify!($function),
                        $doc,
                        &[$((stringify!($param), $crate::__hidl_type!($kind))),*],
                        $crate::__hidl_type!($result),
                    )),*
                ])
            }

            fn dispatch(
                function: &str,
                args: &[$crate::PluginValue],
            ) -> ::std::result::Result<$crate::PluginValue, ::std::string::String> {
                $(
                    if function == stringify!($function) {
                        let params: &[&str] = &[$(stringify!($param)),*];
                        let expected = params.len();
                        if args.len() != expected {
                            return ::std::result::Result::Err(::std::format!(
                                "`{function}` takes {expected} arguments, not {}",
                                args.len()
                            ));
                        }
                        return $function(args);
                    }
                )*
                let _ = args;
                ::std::result::Result::Err(::std::format!("unknown function `{function}`"))
            }
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn hidl_plugin_v1() -> *const $crate::HidlPluginV1 {
            static ENTRY: $crate::Entry = $crate::Entry::new();
            ENTRY.get::<HidlPluginExports>()
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_the_wire() {
        let value = PluginValue::Map(vec![
            ("z".to_owned(), PluginValue::Null),
            ("a".to_owned(), PluginValue::Int(i64::MIN)),
            ("f".to_owned(), PluginValue::Float(1.0)),
            ("t".to_owned(), PluginValue::Text("\"\\\n\u{1F600}".to_owned())),
            ("b".to_owned(), PluginValue::Bytes(vec![0, 255, 7])),
            (
                "l".to_owned(),
                PluginValue::List(vec![PluginValue::Bool(true), PluginValue::List(vec![])]),
            ),
            ("m".to_owned(), PluginValue::Map(vec![])),
        ]);
        let wire = encode(&value).unwrap();
        assert_eq!(decode(&wire).unwrap(), value);
    }

    #[test]
    fn malformed_and_deep_input_is_refused() {
        for json in ["", "[", "[1,]", "{\"a\"}", "1 2", "nul", "\"a", "1e999"] {
            assert!(decode(json).is_err(), "{json}");
        }
        let deep = "[".repeat(MAX_DEPTH + 2);
        assert!(decode(&deep).is_err());
        assert!(encode(&PluginValue::Float(f64::NAN)).is_err());
    }
}

//! Load HIDL plugins (`cdylib` crates built with `hidl-plugin-sdk`) and call them.
//!
//! Loading a native library runs its code with the rights of this process, so a caller
//! must only load what the user trusts. The checks here catch files that are not
//! plugins and plugins built for another interface version; nothing can protect against
//! a plugin that is malicious or breaks the interface on purpose.
//!
//! A loaded library stays mapped until the process exits. That keeps its function
//! pointers valid without tying lifetimes to them.

use hidl_plugin_sdk::{ABI_VERSION, ENTRY_SYMBOL, HidlOwned, HidlPluginV1, HidlSlice};
use std::path::Path;

pub use hidl_plugin_sdk::{MAX_DEPTH, PluginValue};

/// The largest manifest or result accepted from a plugin.
const MAX_BYTES: usize = 1 << 30;

/// One function a plugin offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub doc: String,
    /// `(name, type)` pairs.
    pub params: Vec<(String, String)>,
    pub result: String,
}

/// What a plugin says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub functions: Vec<Function>,
}

impl Manifest {
    fn parse(json: &str) -> Result<Self, String> {
        let value = hidl_plugin_sdk::decode(json)?;
        let text = |value: &PluginValue, key: &str| {
            value
                .get(key)
                .and_then(PluginValue::as_text)
                .map(str::to_owned)
                .ok_or_else(|| format!("`{key}` is missing"))
        };
        let list = |value: &PluginValue, key: &str| {
            value
                .get(key)
                .and_then(PluginValue::as_list)
                .map(<[PluginValue]>::to_vec)
                .ok_or_else(|| format!("`{key}` is missing"))
        };
        let functions = list(&value, "functions")?
            .iter()
            .map(|function| -> Result<Function, String> {
                Ok(Function {
                    name: text(function, "name")?,
                    doc: text(function, "doc")?,
                    params: list(function, "params")?
                        .iter()
                        .map(|param| -> Result<(String, String), String> {
                            Ok((text(param, "name")?, text(param, "type")?))
                        })
                        .collect::<Result<_, String>>()?,
                    result: text(function, "result")?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            name: text(&value, "name")?,
            version: text(&value, "version")?,
            functions,
        })
    }
}

/// A loaded plugin. It is neither `Send` nor `Sync`: keep one per thread.
pub struct Library {
    table: HidlPluginV1,
    manifest: Manifest,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("manifest", &self.manifest)
            .finish_non_exhaustive()
    }
}

impl Library {
    /// Load the plugin in the file `path`. A relative path is resolved against the
    /// working directory; the system's library search path is never used.
    pub fn load(path: &Path) -> Result<Self, String> {
        let at = |detail: &dyn std::fmt::Display| format!("{}: {detail}", path.display());
        let absolute = std::path::absolute(path).map_err(|e| at(&e))?;
        if !absolute.is_file() {
            return Err(at(&"no such library"));
        }
        // SAFETY: loading runs the library's initialisers. The caller chose to trust
        // this file; that is the documented contract of this function.
        let library = unsafe { libloading::Library::new(&absolute) }.map_err(|e| at(&e))?;
        let symbol = format!("{ENTRY_SYMBOL}\0");
        // SAFETY: a plugin exports this symbol with exactly this signature.
        let entry = unsafe {
            library.get::<extern "C" fn() -> *const HidlPluginV1>(symbol.as_bytes())
        }
        .map(|symbol| *symbol)
        .map_err(|_| at(&format!("not a HIDL plugin: missing symbol `{ENTRY_SYMBOL}`")))?;
        // From here the library must outlive every pointer taken from it, so it is
        // never unloaded.
        std::mem::forget(library);
        let table = entry();
        if table.is_null() {
            return Err(at(&"the plugin returned no table"));
        }
        // SAFETY: a non-null table starts with its `u32` version in every version of
        // the interface. Only the version is read until it is known to match.
        let version = unsafe { table.cast::<u32>().read() };
        if version != ABI_VERSION {
            return Err(at(&format!(
                "plugin interface version {version} is not supported (expected {ABI_VERSION})"
            )));
        }
        // SAFETY: version 1 promises a `HidlPluginV1` that lives as long as the
        // library, which is now as long as the process.
        let table = unsafe { table.read() };
        let manifest = table.manifest;
        if manifest.ptr.is_null() || manifest.len == 0 || manifest.len > MAX_BYTES {
            return Err(at(&"the plugin has no manifest"));
        }
        // SAFETY: the interface promises `len` bytes at `ptr`, unchanged for the life
        // of the library. They are copied out before this borrow ends.
        let bytes = unsafe { std::slice::from_raw_parts(manifest.ptr, manifest.len) };
        let json = std::str::from_utf8(bytes).map_err(|_| at(&"the manifest is not UTF-8"))?;
        let manifest =
            Manifest::parse(json).map_err(|e| at(&format!("invalid manifest: {e}")))?;
        Ok(Self { table, manifest })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Call a function of the plugin. The error is the plugin's own message.
    pub fn call(&self, function: &str, args: &[PluginValue]) -> Result<PluginValue, String> {
        let args = hidl_plugin_sdk::encode_list(args)?;
        let slice = |text: &str| HidlSlice {
            ptr: text.as_ptr(),
            len: text.len(),
        };
        let mut out = HidlOwned {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        // Both slices borrow strings that outlive the call, and `out` is a valid,
        // exclusive place for the result, which is what the interface requires.
        let code = (self.table.call)(slice(function), slice(&args), &mut out);
        let result = if out.ptr.is_null() {
            Err("the plugin returned nothing".to_owned())
        } else if out.len > out.cap || out.len > MAX_BYTES {
            Err("the plugin returned an invalid buffer".to_owned())
        } else {
            // SAFETY: the plugin filled `out` with `len` initialised bytes that stay
            // valid until it is passed to `free` below.
            let bytes = unsafe { std::slice::from_raw_parts(out.ptr, out.len) };
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| "the plugin returned text that is not UTF-8".to_owned())
        };
        if !out.ptr.is_null() {
            // The buffer came from this plugin and is released exactly once, by the
            // allocator that made it.
            (self.table.free)(out);
        }
        if code == 0 {
            hidl_plugin_sdk::decode(&result?)
        } else {
            Err(result?)
        }
    }
}

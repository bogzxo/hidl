//! C4: HIDL native execution tiers: the analysis that decides what compiles
//! ([`plan`]), its Cranelift lowering ([`backend`]), the run-time support of
//! compiled code ([`rt`]), the in-memory JIT, D13 build-time data baking, and
//! object emission (COFF / ELF / Mach-O).

pub mod aot;
mod awaits;
pub mod backend;
pub mod clif;
mod getters;
pub mod jit;
mod joins;
mod leaves;
mod making;
pub mod plan;
mod routes;
pub mod rt;

pub use aot::{BakedConstant, BakedData, ObjectFile, ObjectFormat, Target, bake_data};
pub use clif::{ClifBlock, ClifFunction, ClifInst, ClifModule, ClifType, lower_module, print_clif};
pub use jit::{Compiler, DevSession, DevTier, JitModule};

use hidl_compiler::Program;
use std::sync::Arc;

/// Errors produced by native lowering, JIT compilation, or AOT emission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeError {
    /// Source compilation failed prior to native lowering.
    InvalidProgram(String),
    /// Unsupported MIR construct for the requested native tier.
    Unsupported(String),
    /// Runtime trap during JIT or baked-data evaluation.
    Runtime(String),
    /// Target format or object emission error.
    Emit(String),
    /// Nobody waits for the code any more.
    Stopped,
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidProgram(m) => write!(f, "invalid program: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported native construct: {m}"),
            Self::Runtime(m) => write!(f, "native runtime error: {m}"),
            Self::Emit(m) => write!(f, "object emit error: {m}"),
            Self::Stopped => f.write_str("the code is no longer required"),
        }
    }
}

impl std::error::Error for NativeError {}

/// Lower and compile a verified [`Program`] into a Dev-tier [`JitModule`].
pub fn jit(program: Arc<Program>) -> Result<JitModule, NativeError> {
    JitModule::compile(program)
}

/// Lower a verified [`Program`] into a target-specific AOT [`ObjectFile`]
/// with D13 build-time baked data embedded in `.hidl_data`.
pub fn aot(program: &Program, target: Target) -> Result<ObjectFile, NativeError> {
    aot::emit_object(program, target)
}

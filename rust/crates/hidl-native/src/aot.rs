//! Real Cranelift `0.138` AOT object file emitter (WP-7.3) and D13 build-time data baking.
//!
//! Emits real native CPU machine code inside COFF (Windows x64), ELF64
//! (Linux x64 / AArch64, Android AArch64), and Mach-O 64 (macOS / iOS AArch64)
//! object files via `cranelift_object::ObjectModule`.

use crate::NativeError;
use crate::backend::{compile, compiler_flags};
use crate::clif::lower_module;
use cranelift_codegen::isa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_module::{DataDescription, Linkage, Module as _};
use cranelift_object::{ObjectBuilder, ObjectModule};
use hidl_compiler::{
    Program,
    mir::{Module, Op},
};
use std::str::FromStr;
use target_lexicon::Triple;

/// Supported AOT compilation targets (WP-7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    WindowsX64,
    LinuxX64,
    LinuxAarch64,
    MacosAarch64,
    IosAarch64,
    AndroidAarch64,
}

impl Target {
    /// Detect the host compilation target.
    pub fn host() -> Self {
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            Self::WindowsX64
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Self::LinuxX64
        }
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        {
            Self::LinuxAarch64
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            Self::MacosAarch64
        }
        #[cfg(not(any(
            all(target_os = "windows", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "aarch64"),
            all(target_os = "macos", target_arch = "aarch64"),
        )))]
        {
            Self::LinuxX64
        }
    }

    pub fn format(self) -> ObjectFormat {
        match self {
            Self::WindowsX64 => ObjectFormat::Coff,
            Self::LinuxX64 | Self::LinuxAarch64 | Self::AndroidAarch64 => ObjectFormat::Elf64,
            Self::MacosAarch64 | Self::IosAarch64 => ObjectFormat::MachO64,
        }
    }

    pub fn file_extension(self) -> &'static str {
        match self.format() {
            ObjectFormat::Coff => "obj",
            ObjectFormat::Elf64 | ObjectFormat::MachO64 => "o",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::LinuxX64 => "linux-x64",
            Self::LinuxAarch64 => "linux-arm64",
            Self::MacosAarch64 => "macos-arm64",
            Self::IosAarch64 => "ios-arm64",
            Self::AndroidAarch64 => "android-arm64",
        }
    }

    pub fn triple_str(self) -> &'static str {
        match self {
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
            Self::LinuxAarch64 => "aarch64-unknown-linux-gnu",
            Self::MacosAarch64 => "aarch64-apple-darwin",
            Self::IosAarch64 => "aarch64-apple-ios",
            Self::AndroidAarch64 => "aarch64-linux-android",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "windows-x64" | "windows-x86_64" => Some(Self::WindowsX64),
            "linux-x64" | "linux-x86_64" => Some(Self::LinuxX64),
            "linux-arm64" | "linux-aarch64" => Some(Self::LinuxAarch64),
            "macos-arm64" | "macos-aarch64" => Some(Self::MacosAarch64),
            "ios-arm64" | "ios-aarch64" => Some(Self::IosAarch64),
            "android-arm64" | "android-aarch64" => Some(Self::AndroidAarch64),
            _ => None,
        }
    }
}

/// Binary container format for emitted AOT objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectFormat {
    Coff,
    Elf64,
    MachO64,
}

/// A single constant evaluated at build time for D13 data baking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BakedConstant {
    Null,
    Bool(bool),
    Int(i64),
    F32Bits(u32),
    F64Bits(u64),
    Text(String),
}

/// Build-time evaluated data embedded into the `.hidl_data` section (D13).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BakedData {
    pub records: Vec<String>,
    pub constants: Vec<(String, BakedConstant)>,
    pub bytes: Vec<u8>,
}

/// Emitted AOT object artifact produced by Cranelift `ObjectModule`.
#[derive(Clone, Debug)]
pub struct ObjectFile {
    pub target: Target,
    pub format: ObjectFormat,
    pub bytes: Vec<u8>,
    pub symbols: Vec<String>,
    pub baked_data: BakedData,
}

/// Evaluate constant/data definitions at build time (D13) and encode them
/// deterministically for embedding in `.hidl_data`.
pub fn bake_data(program: &Program) -> BakedData {
    let mir = program.mir();
    let mut constants = Vec::new();
    collect_baked_constants(mir, &mut constants);

    let mut bytes = Vec::from(b"HDATA\x01".as_slice());
    bytes.extend_from_slice(&(mir.records.len() as u32).to_le_bytes());
    for rec in &mir.records {
        let rb = rec.as_bytes();
        bytes.extend_from_slice(&(rb.len() as u32).to_le_bytes());
        bytes.extend_from_slice(rb);
    }
    bytes.extend_from_slice(&(constants.len() as u32).to_le_bytes());
    for (name, val) in &constants {
        let nb = name.as_bytes();
        bytes.extend_from_slice(&(nb.len() as u32).to_le_bytes());
        bytes.extend_from_slice(nb);
        match val {
            BakedConstant::Null => bytes.push(0),
            BakedConstant::Bool(b) => {
                bytes.push(1);
                bytes.push(u8::from(*b));
            }
            BakedConstant::Int(n) => {
                bytes.push(2);
                bytes.extend_from_slice(&n.to_le_bytes());
            }
            BakedConstant::F32Bits(bits) => {
                bytes.push(3);
                bytes.extend_from_slice(&bits.to_le_bytes());
            }
            BakedConstant::F64Bits(bits) => {
                bytes.push(4);
                bytes.extend_from_slice(&bits.to_le_bytes());
            }
            BakedConstant::Text(s) => {
                bytes.push(5);
                let sb = s.as_bytes();
                bytes.extend_from_slice(&(sb.len() as u32).to_le_bytes());
                bytes.extend_from_slice(sb);
            }
        }
    }

    BakedData {
        records: mir.records.clone(),
        constants,
        bytes,
    }
}

fn collect_baked_constants(mir: &Module, out: &mut Vec<(String, BakedConstant)>) {
    for &init_id in &mir.initializers {
        let func = &mir.functions[init_id];
        for (_bid, block) in func.blocks.iter() {
            for &inst_id in &block.insts {
                let inst = &func.insts[inst_id];
                let key = format!("{}#{}", func.name, inst.result.0);
                let constant = match &inst.op {
                    Op::Null => Some(BakedConstant::Null),
                    Op::Bool(b) => Some(BakedConstant::Bool(*b)),
                    Op::Int(n) => Some(BakedConstant::Int(*n)),
                    Op::F32(b) => Some(BakedConstant::F32Bits(*b)),
                    Op::F64(b) => Some(BakedConstant::F64Bits(*b)),
                    Op::Str(s) => Some(BakedConstant::Text(s.clone())),
                    _ => None,
                };
                if let Some(c) = constant {
                    out.push((key, c));
                }
            }
        }
    }
}

/// Emit a real Cranelift-compiled [`ObjectFile`] containing native CPU machine
/// code for every MIR function plus the D13 baked data symbol `hidl_baked_data`.
pub fn emit_object(program: &Program, target: Target) -> Result<ObjectFile, NativeError> {
    if let Some(err) = program.error() {
        return Err(NativeError::InvalidProgram(format!("{err:?}")));
    }
    let clif = lower_module(program.mir())?;
    let symbols: Vec<String> = clif.functions.iter().map(|f| f.symbol.clone()).collect();
    let baked_data = bake_data(program);

    let triple = Triple::from_str(target.triple_str())
        .map_err(|e| NativeError::Emit(format!("invalid triple: {e}")))?;
    let mut flags = settings::builder();
    for flag in compiler_flags().map_err(NativeError::Emit)?.iter() {
        let value = match flag.name {
            // Only COFF images are relocated by an address their loader patches in.
            "is_pic" if target.format() != ObjectFormat::Coff => "true".into(),
            _ => flag.value_string(),
        };
        flags
            .set(flag.name, &value)
            .map_err(|e| NativeError::Emit(e.to_string()))?;
    }
    let isa = isa::lookup(triple)
        .map_err(|e| NativeError::Emit(format!("ISA lookup {}: {e}", target.triple_str())))?
        .finish(settings::Flags::new(flags))
        .map_err(|e| NativeError::Emit(e.to_string()))?;

    let builder = ObjectBuilder::new(
        isa,
        "hidl_module",
        cranelift_module::default_libcall_names(),
    )
    .map_err(|e| NativeError::Emit(format!("ObjectBuilder: {e}")))?;
    let mut obj_module = ObjectModule::new(builder);

    compile(&mut obj_module, program)?;

    // Embed D13 baked data as an exported read-only data symbol.
    let data_id = obj_module
        .declare_data("hidl_baked_data", Linkage::Export, false, false)
        .map_err(|e| NativeError::Emit(format!("declare hidl_baked_data: {e}")))?;
    let mut data_desc = DataDescription::new();
    data_desc.define(baked_data.bytes.clone().into_boxed_slice());
    obj_module
        .define_data(data_id, &data_desc)
        .map_err(|e| NativeError::Emit(format!("define hidl_baked_data: {e}")))?;

    let product = obj_module.finish();
    let bytes = product
        .emit()
        .map_err(|e| NativeError::Emit(format!("object emit: {e}")))?;

    Ok(ObjectFile {
        target,
        format: target.format(),
        bytes,
        symbols,
        baked_data,
    })
}

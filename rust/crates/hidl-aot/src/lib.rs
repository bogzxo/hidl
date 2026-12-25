//! Self-contained, linker-free NativeAOT image compiler & loader (`T2-S`, `.hni`).
//!
//! Compiles eligible MIR functions ahead of time with Cranelift `0.138` into a
//! compact `HZNI0001` binary image: raw machine code, a relocation table, the
//! tables [`hidl_native::rt`] needs to call it, and the canonical MIR the VM
//! runs the remaining functions from. Requires **zero** external toolchain
//! (`no cargo`, `no rustc`, `no system linker`) at build or launch time.
//!
//! An image holds machine code and is trusted like an executable: the digests
//! catch damage, not tampering.

use cranelift_codegen::{
    Context,
    binemit::Reloc,
    control::ControlPlane,
    ir,
    isa::{OwnedTargetIsa, TargetIsa},
};
use cranelift_module::{
    DataDescription, DataId, FuncId, Linkage, Module as CraneliftModule, ModuleDeclarations,
    ModuleError, ModuleReloc, ModuleRelocTarget, ModuleResult,
};
use hidl_compiler::{
    Profile, Site,
    bytecode::{Program, emit_optimized},
    mir::{FnId, parse as parse_mir, print as print_mir},
};
use hidl_native::backend::{compile, compiler_flags};
use hidl_native::rt::{NativeCode, Tables, Tier, abi_fingerprint, fault, runtime_symbol_table};
use hidl_runtime::{
    Fault, Value, Vm,
    vm::{NativeOutcome, Reason},
};
use hidl_syntax::Span;
use memmap2::MmapMut;
use std::{collections::BTreeMap, sync::Arc};

/// Magic header for HIDL Native Image (`T2-S`) files.
pub const HNI_MAGIC: &[u8; 8] = b"HZNI0001";

/// Per-function compilation report emitted by [`compile_aot_image`].
#[derive(Clone, Debug)]
pub struct AotFunctionReport {
    pub name: String,
    pub native: bool,
    pub simd: bool,
    pub fallback_reason: Option<String>,
}

/// Complete output of [`compile_aot_image`], including the serialized `.hni`
/// image bytes, deterministic program digest, and per-function status.
#[derive(Clone, Debug)]
pub struct AotBuildReport {
    pub image_bytes: Vec<u8>,
    pub program_digest: u64,
    pub functions: Vec<AotFunctionReport>,
}

const RELOC_ABS8: u8 = 0;
const RELOC_X86_CALL_PCREL4: u8 = 1;
const RELOC_X86_PCREL4: u8 = 2;
const RELOC_ARM64_CALL: u8 = 3;

const TARGET_INTERNAL: u8 = 0;
const TARGET_IMPORT: u8 = 1;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[derive(Clone, Debug)]
enum PendingTarget {
    Func(FuncId),
    Import(String),
}

#[derive(Clone, Debug)]
struct PendingReloc {
    offset: u32,
    kind: u8,
    addend: i64,
    target: PendingTarget,
}

/// Linker-free in-memory Cranelift `Module` collecting raw machine code and
/// compact relocations for `.hni` image emission.
struct HniModule {
    isa: OwnedTargetIsa,
    declarations: ModuleDeclarations,
    code: Vec<u8>,
    fn_offsets: BTreeMap<FuncId, u32>,
    relocs: Vec<PendingReloc>,
    /// The instructions of each function, by its symbol.
    #[cfg(test)]
    listings: BTreeMap<String, String>,
}

impl HniModule {
    fn new(isa: OwnedTargetIsa) -> Self {
        Self {
            isa,
            declarations: ModuleDeclarations::default(),
            code: Vec::new(),
            fn_offsets: BTreeMap::new(),
            relocs: Vec::new(),
            #[cfg(test)]
            listings: BTreeMap::new(),
        }
    }

    fn align_code(&mut self, align: usize) {
        let rem = self.code.len() % align;
        if rem != 0 {
            let pad = align - rem;
            let fill = if cfg!(target_arch = "x86_64") {
                0xCC
            } else {
                0x00
            };
            self.code.resize(self.code.len() + pad, fill);
        }
    }
}

impl CraneliftModule for HniModule {
    fn isa(&self) -> &dyn cranelift_codegen::isa::TargetIsa {
        &*self.isa
    }

    fn declarations(&self) -> &ModuleDeclarations {
        &self.declarations
    }

    fn declare_function(
        &mut self,
        name: &str,
        linkage: Linkage,
        signature: &ir::Signature,
    ) -> ModuleResult<FuncId> {
        let (id, _) = self
            .declarations
            .declare_function(name, linkage, signature)?;
        Ok(id)
    }

    fn declare_anonymous_function(&mut self, signature: &ir::Signature) -> ModuleResult<FuncId> {
        self.declarations.declare_anonymous_function(signature)
    }

    fn declare_data(
        &mut self,
        name: &str,
        linkage: Linkage,
        writable: bool,
        tls: bool,
    ) -> ModuleResult<DataId> {
        let (id, _) = self
            .declarations
            .declare_data(name, linkage, writable, tls)?;
        Ok(id)
    }

    fn declare_anonymous_data(&mut self, writable: bool, tls: bool) -> ModuleResult<DataId> {
        self.declarations.declare_anonymous_data(writable, tls)
    }

    fn define_function_with_control_plane(
        &mut self,
        func: FuncId,
        ctx: &mut Context,
        ctrl_plane: &mut ControlPlane,
    ) -> ModuleResult<()> {
        #[cfg(test)]
        ctx.set_disasm(true);
        ctx.compile(&*self.isa, ctrl_plane)
            .map_err(|e| ModuleError::Compilation(e.inner))?;
        let compiled = ctx.compiled_code().expect("compiled just above");
        #[cfg(test)]
        self.listings.insert(
            self.declarations
                .get_function_decl(func)
                .linkage_name(func)
                .into_owned(),
            compiled.vcode.clone().unwrap_or_default(),
        );
        let alignment = compiled.buffer.min_alignment.max(16) as usize;
        self.align_code(alignment);
        let base_offset = self.code.len() as u32;
        self.fn_offsets.insert(func, base_offset);
        self.code.extend_from_slice(compiled.buffer.data());

        for mach_reloc in compiled.buffer.relocs() {
            let reloc = ModuleReloc::from_mach_reloc(mach_reloc, &ctx.func, func);
            let kind = match reloc.kind {
                Reloc::Abs8 => RELOC_ABS8,
                Reloc::X86CallPCRel4 | Reloc::X86CallPLTRel4 => RELOC_X86_CALL_PCREL4,
                Reloc::X86PCRel4 => RELOC_X86_PCREL4,
                Reloc::Arm64Call => RELOC_ARM64_CALL,
                other => {
                    return Err(ModuleError::Backend(backend_error(format!(
                        "unsupported HNI relocation kind: {other:?}"
                    ))));
                }
            };
            let target = match reloc.name {
                ModuleRelocTarget::User {
                    namespace: 0,
                    index,
                } => {
                    let target_id = FuncId::from_u32(index);
                    let decl = self.declarations.get_function_decl(target_id);
                    if decl.linkage == Linkage::Import {
                        PendingTarget::Import(decl.linkage_name(target_id).into_owned())
                    } else {
                        PendingTarget::Func(target_id)
                    }
                }
                ModuleRelocTarget::LibCall(lc) => PendingTarget::Import(lc.to_string()),
                other => {
                    return Err(ModuleError::Backend(backend_error(format!(
                        "unsupported HNI relocation target: {other:?}"
                    ))));
                }
            };
            self.relocs.push(PendingReloc {
                offset: base_offset + reloc.offset,
                kind,
                addend: reloc.addend,
                target,
            });
        }
        Ok(())
    }

    fn define_function_bytes(
        &mut self,
        func_id: FuncId,
        alignment: u64,
        bytes: &[u8],
        _relocs: &[ModuleReloc],
    ) -> ModuleResult<()> {
        self.align_code(alignment.max(16) as usize);
        let base_offset = self.code.len() as u32;
        self.fn_offsets.insert(func_id, base_offset);
        self.code.extend_from_slice(bytes);
        Ok(())
    }

    fn define_data(&mut self, _data_id: DataId, _data: &DataDescription) -> ModuleResult<()> {
        Ok(())
    }
}

fn host_isa() -> Result<OwnedTargetIsa, String> {
    cranelift_native::builder()
        .map_err(|e| format!("host ISA unavailable: {e}"))?
        .finish(compiler_flags()?)
        .map_err(|e| e.to_string())
}

/// The processor code was compiled for: its architecture and the optional
/// instruction sets the compiler was free to use.
fn features(isa: &dyn TargetIsa) -> Vec<String> {
    let enabled = isa
        .isa_flags()
        .into_iter()
        .filter(|f| f.as_bool() == Some(true))
        .map(|f| f.name.to_owned());
    std::iter::once(isa.triple().architecture.to_string())
        .chain(enabled)
        .collect()
}

/// Wrap a message as the error type `ModuleError::Backend` carries.
fn backend_error<E: From<std::io::Error>>(message: String) -> E {
    std::io::Error::other(message).into()
}

/// The canonical text of a program's MIR and its digest.
fn digest(program: &Program) -> Result<(String, u64), String> {
    let text = print_mir(program.mir()).map_err(|e| format!("print MIR: {e:?}"))?;
    let digest = fnv1a_64(text.as_bytes());
    Ok((text, digest))
}

/// Compile a verified [`Program`] into a self-contained, linker-free `HZNI0001`
/// NativeAOT binary image (`T2-S`).
pub fn compile_aot_image(program: &Program) -> Result<AotBuildReport, String> {
    if let Some(err) = program.error() {
        return Err(format!("cannot AOT-compile invalid program: {err:?}"));
    }
    // An image does not carry the symbols, and without them the program that
    // is made from it has other registers than this one.
    if program.symbols().is_some() {
        return Err("a program for a debugger has no image".into());
    }

    let mir = program.mir();
    let (mir_text, program_digest) = digest(program)?;

    let isa = host_isa()?;
    let required = features(&*isa);
    let mut module = HniModule::new(isa);
    let compiled = compile(&mut module, program).map_err(|e| e.to_string())?;

    let mut functions = Vec::with_capacity(mir.functions.len());
    for (id, func) in mir.functions.iter() {
        let native = compiled.eligibility.compiled.contains(&id);
        let simd = compiled.eligibility.simd.contains(&id);
        let fallback_reason = compiled.eligibility.rejected.get(&id).cloned();
        functions.push(AotFunctionReport {
            name: func.name.clone(),
            native,
            simd,
            fallback_reason,
        });
    }

    // Encode payload (everything after magic + payload_digest).
    let mut payload = Vec::new();
    payload.extend_from_slice(&abi_fingerprint().to_le_bytes());
    write_u32(&mut payload, required.len())?;
    for feature in &required {
        write_bytes(&mut payload, feature.as_bytes())?;
    }
    payload.extend_from_slice(&program_digest.to_le_bytes());
    let profile_tag = match program.profile() {
        Profile::Debug => 0u8,
        Profile::Dev => 1u8,
        Profile::Release => 2u8,
    };
    payload.push(profile_tag);

    // Canonical MIR text
    write_bytes(&mut payload, mir_text.as_bytes())?;
    // Raw native machine code
    write_bytes(&mut payload, &module.code)?;

    // Native entry table: (fn_id, code_offset)
    write_u32(&mut payload, compiled.entries.len())?;
    for (&fn_id, &entry_func_id) in &compiled.entries {
        let offset = *module
            .fn_offsets
            .get(&entry_func_id)
            .ok_or_else(|| format!("missing code offset for entry {:?}", fn_id))?;
        payload.extend_from_slice(&fn_id.0.to_le_bytes());
        payload.extend_from_slice(&offset.to_le_bytes());
    }

    // Relocation table
    write_u32(&mut payload, module.relocs.len())?;
    for reloc in &module.relocs {
        payload.extend_from_slice(&reloc.offset.to_le_bytes());
        payload.push(reloc.kind);
        payload.extend_from_slice(&reloc.addend.to_le_bytes());
        match &reloc.target {
            PendingTarget::Func(fid) => {
                let target_off = *module
                    .fn_offsets
                    .get(fid)
                    .ok_or_else(|| format!("missing code offset for internal callee {fid:?}"))?;
                payload.push(TARGET_INTERNAL);
                payload.extend_from_slice(&target_off.to_le_bytes());
            }
            PendingTarget::Import(sym) => {
                payload.push(TARGET_IMPORT);
                write_bytes(&mut payload, sym.as_bytes())?;
            }
        }
    }

    // Signatures, fault sites and calls back into the VM.
    compiled.tables.encode(&mut payload);

    let payload_digest = fnv1a_64(&payload);
    let mut image_bytes = Vec::with_capacity(16 + payload.len());
    image_bytes.extend_from_slice(HNI_MAGIC);
    image_bytes.extend_from_slice(&payload_digest.to_le_bytes());
    image_bytes.extend_from_slice(&payload);

    Ok(AotBuildReport {
        image_bytes,
        program_digest,
        functions,
    })
}

/// Loaded, executable NativeAOT image backed by read-execute (`RX`) mapped pages
/// and a deserialized [`Program`] (zero frontend or Cranelift compilation at load).
pub struct LoadedAotImage {
    program: Arc<Program>,
    program_digest: u64,
    code: Arc<NativeCode>,
    native_functions: usize,
    fallback: Option<String>,
    by_name: BTreeMap<String, FnId>,
}

impl LoadedAotImage {
    /// Validate, map, relocate, and protect a serialized `HZNI0001` `.hni` image.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 16 || &bytes[0..8] != HNI_MAGIC {
            return Err("invalid HNI magic header (expected HZNI0001)".into());
        }
        let stored_digest = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
        let payload = &bytes[16..];
        let computed_digest = fnv1a_64(payload);
        if stored_digest != computed_digest {
            return Err(format!(
                "corrupted HNI image: digest mismatch ({stored_digest:#018x} != {computed_digest:#018x})"
            ));
        }

        let mut cur = Reader(payload);
        if cur.u64()? != abi_fingerprint() {
            return Err("HNI image was built by a different version of hidl; rebuild it".into());
        }
        let host = features(&*host_isa()?);
        let mut missing = Vec::new();
        for _ in 0..cur.u32()? {
            let feature = String::from_utf8_lossy(cur.bytes()?);
            if !host.iter().any(|h| *h == feature) {
                missing.push(feature.into_owned());
            }
        }
        // The program still runs on a lesser processor, on the VM.
        let fallback =
            (!missing.is_empty()).then(|| format!("this processor lacks {}", missing.join(", ")));
        let program_digest = cur.u64()?;
        let profile = match cur.u8()? {
            0 => Profile::Debug,
            1 => Profile::Dev,
            2 => Profile::Release,
            tag => return Err(format!("unknown HNI profile tag {tag}")),
        };
        let mir_bytes = cur.bytes()?;
        let mir_text =
            std::str::from_utf8(mir_bytes).map_err(|e| format!("invalid MIR UTF-8: {e}"))?;
        let mir = parse_mir(mir_text).map_err(|e| format!("parse embedded MIR: {e:?}"))?;
        let program =
            Arc::new(emit_optimized(mir, profile).map_err(|e| format!("emit bytecode: {e:?}"))?);

        let code = cur.bytes()?;

        let entry_count = cur.u32()? as usize;
        let mut raw_entries = Vec::with_capacity(entry_count);
        for _ in 0..entry_count {
            let fn_id = FnId(cur.u32()?);
            let offset = cur.u32()?;
            if offset as usize >= code.len() {
                return Err(format!("HNI entry of {fn_id:?} lies outside the code"));
            }
            raw_entries.push((fn_id, offset));
        }

        let reloc_count = cur.u32()? as usize;
        let mut relocs = Vec::with_capacity(reloc_count);
        for _ in 0..reloc_count {
            let offset = cur.u32()?;
            let kind = cur.u8()?;
            let addend = cur.i64()?;
            let target = match cur.u8()? {
                TARGET_INTERNAL => DecodedTarget::Internal(cur.u32()?),
                TARGET_IMPORT => {
                    let sym = std::str::from_utf8(cur.bytes()?)
                        .map_err(|e| format!("invalid import symbol UTF-8: {e}"))?
                        .to_owned();
                    DecodedTarget::Import(sym)
                }
                t => return Err(format!("unknown HNI relocation target kind {t}")),
            };
            relocs.push(DecodedReloc {
                offset,
                kind,
                addend,
                target,
            });
        }

        let tables = Tables::decode(&mut cur.0).ok_or("damaged HNI call tables")?;

        // Map executable memory, write code + veneers, patch relocations, flip to RX.
        let mut entries = BTreeMap::new();
        let exec_mem = if code.is_empty() || fallback.is_some() {
            None
        } else {
            let import_syms: BTreeMap<&str, *const u8> =
                runtime_symbol_table().into_iter().collect();
            // Room for one 16-byte x86-64 absolute jump per imported symbol.
            let veneer_count = import_syms.len();
            let code_aligned = (code.len() + 15) & !15;
            let total_len = (code_aligned + veneer_count * 16).max(4096);
            let mut mmap =
                MmapMut::map_anon(total_len).map_err(|e| format!("map executable memory: {e}"))?;
            mmap[..code.len()].copy_from_slice(code);

            let base_addr = mmap.as_ptr() as usize;
            let mut next_veneer = code_aligned;
            let mut veneers = BTreeMap::new();

            for reloc in &relocs {
                let patch_off = reloc.offset as usize;
                let target_addr: usize = match &reloc.target {
                    DecodedTarget::Internal(off) => base_addr + (*off as usize),
                    DecodedTarget::Import(sym) => {
                        let &ptr = import_syms
                            .get(sym.as_str())
                            .ok_or_else(|| format!("unresolved HNI runtime import '{sym}'"))?;
                        let addr = ptr as usize;
                        if reloc.kind == RELOC_X86_CALL_PCREL4 || reloc.kind == RELOC_X86_PCREL4 {
                            *veneers.entry(sym.as_str()).or_insert_with(|| {
                                // `movabs rax, imm64; jmp rax` (12 bytes)
                                let voff = next_veneer;
                                next_veneer += 16;
                                mmap[voff..voff + 2].copy_from_slice(&[0x48, 0xB8]);
                                mmap[voff + 2..voff + 10]
                                    .copy_from_slice(&(addr as u64).to_le_bytes());
                                mmap[voff + 10..voff + 12].copy_from_slice(&[0xFF, 0xE0]);
                                base_addr + voff
                            })
                        } else {
                            addr
                        }
                    }
                };
                match reloc.kind {
                    RELOC_ABS8 => {
                        let val = (target_addr as i64).wrapping_add(reloc.addend) as u64;
                        mmap[patch_off..patch_off + 8].copy_from_slice(&val.to_le_bytes());
                    }
                    RELOC_X86_CALL_PCREL4 | RELOC_X86_PCREL4 => {
                        let pc = (base_addr + patch_off) as i64;
                        let disp = (target_addr as i64)
                            .wrapping_sub(pc)
                            .wrapping_add(reloc.addend);
                        let disp32 = i32::try_from(disp)
                            .map_err(|_| format!("PC-relative relocation out of range: {disp}"))?;
                        mmap[patch_off..patch_off + 4].copy_from_slice(&disp32.to_le_bytes());
                    }
                    RELOC_ARM64_CALL => {
                        let pc = (base_addr + patch_off) as i64;
                        let delta = (target_addr as i64)
                            .wrapping_sub(pc)
                            .wrapping_add(reloc.addend);
                        let imm26 = ((delta >> 2) as u32) & 0x03ff_ffff;
                        let orig =
                            u32::from_le_bytes(mmap[patch_off..patch_off + 4].try_into().unwrap());
                        let patched = (orig & 0xfc00_0000) | imm26;
                        mmap[patch_off..patch_off + 4].copy_from_slice(&patched.to_le_bytes());
                    }
                    other => return Err(format!("unsupported relocation kind {other}")),
                }
            }

            let exec = mmap
                .make_exec()
                .map_err(|e| format!("protect RX executable memory: {e}"))?;
            let exec_base = exec.as_ptr();
            // An ARM64 processor may still have the instructions that were in this memory before.
            // SAFETY: the whole of `exec` is mapped, and its code is only entered after this.
            unsafe { wasmtime_internal_jit_icache_coherence::clear_cache(exec_base.cast(), exec.len()) }
                .and_then(|()| wasmtime_internal_jit_icache_coherence::pipeline_flush_mt())
                .map_err(|e| format!("clear the instruction cache: {e}"))?;
            for (fn_id, offset) in &raw_entries {
                // SAFETY: `offset` was checked above, and `code.len() <= exec.len()`.
                let ptr = unsafe { exec_base.add(*offset as usize) };
                entries.insert(*fn_id, ptr);
            }
            Some(exec)
        };

        let mut by_name = BTreeMap::new();
        for (id, f) in program.mir().functions.iter() {
            by_name.insert(f.name.clone(), id);
            if let Some(file) = program.mir().files.get(f.source) {
                by_name.insert(format!("{}::{}", file.path, f.name), id);
            }
        }

        Ok(Self {
            program_digest,
            // Without the ways into the middle of one.
            native_functions: entries.len() - tables.joins.len().min(entries.len()),
            // SAFETY: the image was written by `compile_aot_image` for this
            // program, and the mapping moves into the code that points at it.
            code: Arc::new(unsafe {
                NativeCode::new(&program, tables, &entries, Box::new(exec_mem))
            }),
            fallback,
            by_name,
            program,
        })
    }

    /// The image in `bytes` where it is one of `program`, made by this version of
    /// hidl for a processor like this one. Otherwise `program` is compiled again,
    /// and the report has the image to keep for the next time.
    pub fn open_or_rebuild(
        bytes: &[u8],
        program: &Program,
    ) -> Result<(Self, Option<AotBuildReport>), String> {
        if let Ok(image) = Self::from_bytes(bytes)
            && image.fallback.is_none()
            && image.program.profile() == program.profile()
            && image.program_digest == digest(program)?.1
        {
            return Ok((image, None));
        }
        let report = compile_aot_image(program)?;
        Ok((Self::from_bytes(&report.image_bytes)?, Some(report)))
    }

    /// Deserialized [`Program`] embedded inside this image.
    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    /// Deterministic FNV-1a 64-bit digest of the compiled canonical MIR.
    pub fn program_digest(&self) -> u64 {
        self.program_digest
    }

    /// Number of functions backed by mapped native machine code.
    pub fn native_function_count(&self) -> usize {
        self.native_functions
    }

    /// Why nothing runs natively although functions were compiled.
    pub fn fallback(&self) -> Option<&str> {
        self.fallback.as_deref()
    }

    /// Let `vm`, made from [`Self::program`], run compiled functions natively
    /// whenever it reaches one. Returns whether it does.
    pub fn install(&self, vm: &mut Vm) -> bool {
        self.native_functions > 0
            && vm.install_native(Arc::new(Tier::new(self.program.clone(), self.code.clone())))
    }

    /// Invoke `entry` (bare name or `path::name`), running its machine code when
    /// it was compiled and interpreting it on `vm` when it was not. Unlike
    /// [`Vm::call`], a fault is an error in every profile.
    pub fn call_entry(&self, vm: &mut Vm, entry: &str, args: &[Value]) -> Result<Value, Fault> {
        let nowhere = Site {
            file: 0,
            span: Span::default(),
        };
        let Some(&fn_id) = self.by_name.get(entry) else {
            return Err(fault(&self.program, Reason::FunctionRemoved, nowhere));
        };
        let finish = |vm: &Vm, result: Result<Value, hidl_runtime::Trap>| match (vm.fault(), result)
        {
            (Some(f), _) => Err(f.clone()),
            (None, Ok(v)) => Ok(v),
            (None, Err(_)) => Err(fault(&self.program, Reason::Invalid, nowhere)),
        };
        if !vm.has_native() {
            self.install(vm);
        }
        if !vm.is_initialized() {
            let result = vm.initialize();
            finish(vm, result)?;
        }
        match self.code.call(vm, fn_id, args, None) {
            NativeOutcome::Value(v) => Ok(v),
            NativeOutcome::Fault(reason, site) => Err(fault(&self.program, reason, site)),
            NativeOutcome::Left => {
                let result = vm.finish_left();
                finish(vm, result)
            }
            NativeOutcome::Declined => {
                let result = vm.call(fn_id, args);
                finish(vm, result)
            }
        }
    }
}

enum DecodedTarget {
    Internal(u32),
    Import(String),
}

struct DecodedReloc {
    offset: u32,
    kind: u8,
    addend: i64,
    target: DecodedTarget,
}

fn write_u32(out: &mut Vec<u8>, n: usize) -> Result<(), String> {
    let v = u32::try_from(n).map_err(|_| "HNI section exceeds 4 GiB".to_owned())?;
    out.extend_from_slice(&v.to_le_bytes());
    Ok(())
}

fn write_bytes(out: &mut Vec<u8>, data: &[u8]) -> Result<(), String> {
    write_u32(out, data.len())?;
    out.extend_from_slice(data);
    Ok(())
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("unexpected EOF in HNI image".into());
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.u32()? as usize;
        self.take(len)
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use hidl_compiler::Module;

    /// The machine code of the only function in `source`, without its entry from
    /// the outside.
    fn listing(source: &str) -> String {
        let module = Module {
            path: "listing.hor",
            source,
        };
        let program = hidl_compiler::compile(&[module], Profile::Release);
        assert!(program.error().is_none(), "{:?}", program.error());
        let mut module = HniModule::new(host_isa().unwrap());
        compile(&mut module, &program).unwrap();
        let mut bodies = module
            .listings
            .into_iter()
            .filter(|(name, _)| !name.ends_with("$entry"));
        let (_, body) = bodies.next().expect("a compiled function");
        assert!(bodies.next().is_none(), "one function");
        body
    }

    #[test]
    fn quat_mul_is_at_most_40_instructions() {
        let listing = listing("func mul(a: quat, b: quat): quat => a * b;");
        let lines = listing.lines().map(str::trim);
        // Everything but the labels, the notes for unwinding included.
        let count = lines.filter(|l| !l.is_empty() && !l.ends_with(':')).count();
        println!("{count} instructions");
        assert_eq!(listing.matches("mulps").count(), 4, "{listing}");
        assert!(count <= 40, "{count} instructions\n{listing}");
    }
}

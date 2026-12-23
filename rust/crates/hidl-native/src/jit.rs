//! Cranelift `0.138` JIT tier with per-module JIT vs VM switching (WP-7.1).
//!
//! [`JitModule::compile`] turns every function [`crate::plan`] accepts into
//! machine code in executable memory. [`JitModule::call`] runs that code, and
//! [`JitModule::install`] lets a [`Vm`] dispatch to it by itself.

use crate::NativeError;
use crate::backend::{Eligibility, compiler_flags};
use crate::clif::{ClifModule, lower_module, print_clif};
use crate::rt::{self, NativeCode, Tier, runtime_symbol_table};
use cranelift_jit::{JITBuilder, JITModule};
use hidl_compiler::{Program, mir::FnId};
use hidl_runtime::vm::{NativeCompiler, NativeOutcome, NativeTier};
use hidl_runtime::{Fault, Trap, Value, Vm, aot::RuntimeAbi};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

/// Execution tier selected for an individual module in Dev profile (WP-7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DevTier {
    /// Compiled via Cranelift `JITModule` into native CPU machine code.
    #[default]
    Jit,
    /// Switched to the bytecode VM (e.g. while stepping in the debugger).
    Vm,
}

/// The memory machine code is in, unmapped with the last [`NativeCode`] that
/// uses it.
struct Memory(Option<JITModule>);
// SAFETY: nothing reaches the module any more, until it is dropped.
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}
impl Drop for Memory {
    fn drop(&mut self) {
        if let Some(module) = self.0.take() {
            // SAFETY: a call holds the `NativeCode`, so none is running.
            unsafe { module.free_memory() }
        }
    }
}

/// Compiles for [`Vm::compile_with`].
pub struct Compiler;
impl NativeCompiler for Compiler {
    fn compile(&self, program: Arc<Program>) -> Option<Arc<dyn NativeTier>> {
        let made = emit(&program, &RuntimeAbi::default(), false).ok()?;
        Some(Arc::new(Tier::new(program, made.code)))
    }
    fn compile_counting(&self, program: Arc<Program>) -> Option<Arc<dyn NativeTier>> {
        // What happens in the middle of a block shows at an exit, of which
        // Release has none.
        if program.profile() == hidl_compiler::Profile::Release {
            return None;
        }
        let made = emit(&program, &RuntimeAbi::default(), true).ok()?;
        Some(Arc::new(Tier::new(program, made.code)))
    }
}

struct Emitted {
    entries: BTreeMap<FnId, *const u8>,
    code: Arc<NativeCode>,
    eligibility: Eligibility,
}
/// Compile every function that can be into memory.
fn emit(program: &Program, abi: &RuntimeAbi, counting: bool) -> Result<Emitted, NativeError> {
    let isa = cranelift_native::builder()
        .map_err(|e| NativeError::Emit(format!("host ISA unavailable: {e}")))?
        .finish(compiler_flags().map_err(NativeError::Emit)?)
        .map_err(|e| NativeError::Emit(e.to_string()))?;
    let mut jit_builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    jit_builder.symbol("rt_enter_frame", abi.enter_frame as *const u8);
    jit_builder.symbol("rt_leave_frame", abi.leave_frame as *const u8);
    jit_builder.symbol("rt_push_root", abi.push_root as *const u8);
    jit_builder.symbol("rt_alloc_object", abi.alloc_object as *const u8);
    jit_builder.symbol("rt_alloc_list", abi.alloc_list as *const u8);
    jit_builder.symbol("rt_alloc_map", abi.alloc_map as *const u8);
    jit_builder.symbol("rt_write_barrier", abi.write_barrier as *const u8);
    jit_builder.symbol("rt_add_int_wrap", abi.add_int_wrap as *const u8);
    jit_builder.symbol("rt_sub_int_wrap", abi.sub_int_wrap as *const u8);
    jit_builder.symbol("rt_mul_int_wrap", abi.mul_int_wrap as *const u8);
    jit_builder.symbol("rt_div_int_checked", abi.div_int_checked as *const u8);
    jit_builder.symbol("rt_record_trap_code", abi.record_trap_code as *const u8);
    for (sym, ptr) in runtime_symbol_table() {
        jit_builder.symbol(sym, ptr);
    }
    // From here on an error frees what was mapped.
    let mut memory = Memory(Some(JITModule::new(jit_builder)));
    let jit = memory.0.as_mut().expect("just made");
    let compiled = crate::backend::compile_as(jit, program, counting)?;
    jit.finalize_definitions()
        .map_err(|e| NativeError::Emit(format!("finalize JIT: {e}")))?;
    let entries: BTreeMap<FnId, *const u8> = compiled
        .entries
        .iter()
        .map(|(&id, &entry)| (id, jit.get_finalized_function(entry)))
        .collect();
    // SAFETY: the addresses are the wrappers just emitted for `program`, and
    // the code goes with its memory.
    let code = unsafe { NativeCode::new(program, compiled.tables, &entries, Box::new(memory)) };
    Ok(Emitted {
        entries,
        code: Arc::new(code),
        eligibility: compiled.eligibility,
    })
}

/// A program compiled in memory. Installed tiers may outlive the module.
pub struct JitModule {
    program: Rc<Program>,
    clif: ClifModule,
    abi: RuntimeAbi,
    entries: BTreeMap<FnId, *const u8>,
    code: Arc<NativeCode>,
    eligibility: Eligibility,
    last_fault: RefCell<Option<Fault>>,
}

impl JitModule {
    /// Lower and compile a verified [`Program`] into real native CPU machine code.
    pub fn compile(program: Rc<Program>) -> Result<Self, NativeError> {
        Self::compile_as(program, false)
    }
    /// The same with code that counts what runs, for a machine with
    /// [`Vm::enable_counters`]. Release has no such code.
    pub fn compile_counting(program: Rc<Program>) -> Result<Self, NativeError> {
        Self::compile_as(program, true)
    }
    fn compile_as(program: Rc<Program>, counting: bool) -> Result<Self, NativeError> {
        if let Some(err) = program.error() {
            return Err(NativeError::InvalidProgram(format!("{err:?}")));
        }
        let clif = lower_module(program.mir())?;
        let abi = RuntimeAbi::default();

        let made = emit(&program, &abi, counting)?;
        Ok(Self {
            program,
            clif,
            abi,
            entries: made.entries,
            code: made.code,
            eligibility: made.eligibility,
            last_fault: RefCell::new(None),
        })
    }

    /// Which functions were compiled, and why the others were not.
    pub fn eligibility(&self) -> &Eligibility {
        &self.eligibility
    }

    /// Let `vm` run compiled functions whenever it reaches one. The VM has to
    /// run the same program; returns whether it accepted.
    pub fn install(&self, vm: &mut Vm) -> bool {
        let program = Arc::new((*self.program).clone());
        vm.install_native(Arc::new(Tier::new(program, self.code.clone())))
    }

    /// Why `entry` is not compiled, if it stays on the VM.
    pub fn unsupported(&self, entry: FnId) -> Option<&str> {
        self.eligibility.rejected.get(&entry).map(String::as_str)
    }

    /// How many ways there are into the middle of `entry`, for a call that was
    /// left to the VM.
    pub fn joins(&self, entry: FnId) -> usize {
        self.code.joins_of(entry)
    }

    /// The fault of the last native call that faulted, with the VM's reason
    /// and the faulting instruction's source site.
    pub fn last_fault(&self) -> Option<Fault> {
        self.last_fault.borrow().clone()
    }

    /// Lowered CLIF IR module summary produced for this program.
    pub fn clif(&self) -> &ClifModule {
        &self.clif
    }

    /// Render the lowered CLIF IR as canonical text.
    pub fn clif_text(&self) -> String {
        print_clif(&self.clif)
    }

    /// Raw finalized native machine-code address for `entry`.
    pub fn code_ptr(&self, entry: FnId) -> Option<*const u8> {
        self.entries.get(&entry).copied()
    }

    /// The safe C-ABI helper table registered in `JITBuilder`.
    pub fn runtime_abi(&self) -> &RuntimeAbi {
        &self.abi
    }

    /// Original verified program backing this module.
    pub fn program(&self) -> &Rc<Program> {
        &self.program
    }

    /// Run the compiled code of `entry`. A function outside the native subset
    /// is an error, never a silent interpreter call ([`Self::unsupported`]
    /// names the construct).
    ///
    /// A fault follows the program's profile like the VM does (I4): Debug
    /// returns `Err(Trap::Fault)`, Dev and Release return `Ok(Value::Null)`.
    /// Either way [`Self::last_fault`] holds the reason and source site.
    pub fn call(&self, vm: &mut Vm, entry: FnId, args: &[Value]) -> Result<Value, Trap> {
        let functions = &self.program.mir().functions;
        let func = functions.get(entry).ok_or(Trap::FunctionRemoved)?;
        if !self.entries.contains_key(&entry) {
            return Err(Trap::InvalidProgram);
        }
        if args.len() != func.params.len() {
            return Err(Trap::OutOfBounds);
        }
        *self.last_fault.borrow_mut() = None;
        if !vm.is_initialized() {
            let value = vm.initialize()?;
            if vm.fault().is_some() {
                return Ok(value);
            }
        }
        match self.code.call(vm, entry, args, None) {
            NativeOutcome::Value(v) => Ok(v),
            NativeOutcome::Declined if self.code.out_of_steps(vm, entry) => vm.call(entry, args),
            NativeOutcome::Declined => Err(Trap::ExpectedReference),
            NativeOutcome::Left => {
                let end = vm.finish_left();
                *self.last_fault.borrow_mut() = vm.fault().cloned();
                end
            }
            NativeOutcome::Fault(reason, site) => {
                *self.last_fault.borrow_mut() = Some(rt::fault(&self.program, reason, site));
                match self.program.profile() {
                    hidl_compiler::Profile::Debug => Err(Trap::Fault),
                    _ => Ok(Value::Null),
                }
            }
        }
    }
}

/// Dev-profile execution session supporting per-module JIT / VM switching.
pub struct DevSession {
    module: JitModule,
    vm: Vm,
    tiers: BTreeMap<String, DevTier>,
    default_tier: DevTier,
    jit_calls: u64,
    vm_calls: u64,
}

impl DevSession {
    /// Create a new Dev session running modules in [`DevTier::Jit`] by default.
    pub fn new(program: Rc<Program>) -> Result<Self, NativeError> {
        let module = JitModule::compile(program.clone())?;
        let vm = Vm::from_shared(program, Default::default())
            .map_err(|e| NativeError::Runtime(e.to_string()))?;
        Ok(Self {
            module,
            vm,
            tiers: BTreeMap::new(),
            default_tier: DevTier::Jit,
            jit_calls: 0,
            vm_calls: 0,
        })
    }

    /// Switch a specific module path to [`DevTier::Jit`] or [`DevTier::Vm`].
    pub fn set_module_tier(&mut self, module_path: impl Into<String>, tier: DevTier) {
        self.tiers.insert(module_path.into(), tier);
    }

    /// Active tier for `module_path`.
    pub fn module_tier(&self, module_path: &str) -> DevTier {
        self.tiers
            .get(module_path)
            .copied()
            .unwrap_or(self.default_tier)
    }

    /// Number of calls dispatched through the JIT path vs VM path.
    pub fn call_counts(&self) -> (u64, u64) {
        (self.jit_calls, self.vm_calls)
    }

    /// Access the underlying VM.
    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// Mutably access the underlying VM.
    pub fn vm_mut(&mut self) -> &mut Vm {
        &mut self.vm
    }

    /// Access the compiled Cranelift JIT module.
    pub fn jit_module(&self) -> &JitModule {
        &self.module
    }

    /// Invoke `entry` using the tier configured for its defining module.
    pub fn call(&mut self, entry: FnId, args: &[Value]) -> Result<Value, Trap> {
        let func = self
            .module
            .program()
            .mir()
            .functions
            .get(entry)
            .ok_or(Trap::FunctionRemoved)?;
        let path = self.module.program().mir().files[func.source].path.as_str();
        match self.module_tier(path) {
            DevTier::Jit if self.module.unsupported(entry).is_none() => {
                self.jit_calls = self.jit_calls.saturating_add(1);
                self.module.call(&mut self.vm, entry, args)
            }
            DevTier::Jit | DevTier::Vm => {
                self.vm_calls = self.vm_calls.saturating_add(1);
                self.vm.call(entry, args)
            }
        }
    }
}

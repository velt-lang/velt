//! What translating a function reads of the module, as a copy that worker threads share while
//! the module itself takes the compiled code (module.rs): the target ISA, what the declarations
//! say about each function and data object, and the C library functions it may call.

use cranelift_codegen::ir;
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig, TargetIsa};
use rustc_hash::FxHashMap;
use velt_vir::vir;

use crate::abi::{func_signature, Reached};
use crate::dev::notes::NoteCode;
use crate::eh_pads::raise_signature;
use crate::externs::Kind;
use crate::ids::{Data, Func};
use crate::module::{resume_signature, Naming};
use crate::CodegenResult;

/// The module's declarations as translation needs them, worked out from the program before
/// anything is declared, by the ids of ids.rs. Of the program's functions it reads what is left
/// of one whose code was freed (bodies.rs).
pub(crate) struct Target<'a> {
    isa: &'a dyn TargetIsa,
    program: &'a vir::Program,
    naming: &'a Naming<'a>,
    /// Per extern of the program.
    externs: Vec<Kind>,
    /// The first extern of each `ThreadLocal` on thread-local storage, by the constant's id.
    tls: FxHashMap<u64, u32>,
    pub call_conv: CallConv,
    /// Calls with an unwind edge are `try_call`s (vir.rs invariant 14): an object for a target
    /// with the Itanium unwinder (eh.rs `catches`).
    pub unwinds: bool,
    /// They are plain calls and a check (Windows x64, eh_pads.rs), in a program with cleanup pads.
    pub seh_pads: bool,
}

impl<'a> Target<'a> {
    /// The declarations of a module of `program` for `isa`.
    pub(crate) fn of(
        isa: &'a dyn TargetIsa,
        program: &'a vir::Program,
        naming: &'a Naming<'a>,
    ) -> Self {
        let kinds = (program.externs.iter()).map(|e| Kind::of(isa, naming, e));
        let externs: Vec<Kind> = kinds.collect();
        let mut tls = FxHashMap::default();
        for (n, kind) in (0..).zip(&externs) {
            if let Kind::Storage(call) = kind {
                tls.entry(call.id()).or_insert(n);
            }
        }
        Target {
            isa,
            program,
            naming,
            tls,
            call_conv: isa.default_call_conv(),
            unwinds: crate::eh::catches(isa),
            seh_pads: crate::eh_seh::applies(isa) && externs.contains(&Kind::Resume),
            externs,
        }
    }

    /// What code calls extern `id`; `None` where it calls nothing (function/simd.rs, …).
    pub(crate) fn extern_(&self, id: vir::ExternId) -> Option<Func> {
        let kind = self.externs.get(id.0 as usize)?;
        kind.defined().map(|_| Func::Extern(id.0))
    }

    /// The storage of the `ThreadLocal` with the id `key`, where the ISA has it (tls.rs).
    pub(crate) fn tls(&self, key: u64) -> Option<Data> {
        self.tls.get(&key).copied().map(Data::Tls)
    }

    /// Does a Velt panic's search end at `func`: one C calls, and on Windows x64 the entry of a `velt dev`
    /// version? A raise nobody catches ends a built program in the filter std installs
    /// (unwind_seh.velt `unclaimed`). Under `velt dev`, where that filter is JIT code, Windows ended the
    /// process with the exception and didn't call it.
    pub(crate) fn stops_unwind(&self, func: &vir::Function) -> bool {
        let entry = matches!(self.naming, Naming::Dev(..)) && func.symbol == "velt_main";
        func.stops_unwind || entry && crate::eh_seh::applies(self.isa)
    }

    /// How the functions of this module are reached by its calls.
    pub(crate) fn reached(&self) -> Reached {
        match self.naming {
            Naming::Dev(..) => Reached::ByTrampoline,
            Naming::Program => Reached::Directly,
        }
    }

    /// The signature of `func`, and whether this module defines it (`colocated`).
    fn callable(&self, func: Func) -> CodegenResult<(ir::Signature, bool)> {
        let unknown = || format!("ICE: {func:?} is not declared");
        Ok(match func {
            Func::Vir(n) => {
                let f = self.program.funcs.get(n as usize).ok_or_else(unknown)?;
                let sig = func_signature(self.isa, self.reached(), self.program, f)?;
                (sig, self.naming.defines(n as usize, f))
            }
            Func::Extern(n) => {
                let e = self.program.externs.get(n as usize).ok_or_else(unknown)?;
                let kind = self.externs[n as usize];
                let sig = kind.signature(self.call_conv, self.program, e)?;
                (sig, kind.defined().ok_or_else(unknown)?)
            }
            // Imports.
            Func::Lib(lib) => (lib.signature(self.call_conv), false),
            Func::Resume => (resume_signature(self.call_conv)?, false),
            Func::Raise => (raise_signature(self.call_conv), false),
        })
    }

    /// In a `velt dev` version, how code notes what an initializer reads (dev/notes.rs).
    pub(crate) fn notes(&self) -> Option<&'a NoteCode> {
        match self.naming {
            Naming::Dev(_, _, notes) => Some(notes),
            Naming::Program => None,
        }
    }

    pub(crate) fn isa(&self) -> &'a dyn TargetIsa {
        self.isa
    }

    pub(crate) fn target_config(&self) -> TargetFrontendConfig {
        self.isa.frontend_config()
    }

    /// A reference to `name` from `func`, as `Module::declare_func_in_func` makes it.
    pub(crate) fn declare_func_in_func(
        &self,
        name: Func,
        func: &mut ir::Function,
    ) -> CodegenResult<ir::FuncRef> {
        let (signature, colocated) = self.callable(name)?;
        let signature = func.import_signature(signature);
        let user_name_ref = func.declare_imported_user_function(ir::UserExternalName {
            namespace: 0,
            index: name.id().as_u32(),
        });
        Ok(func.import_function(ir::ExtFuncData {
            name: ir::ExternalName::user(user_name_ref),
            signature,
            colocated,
            patchable: false,
        }))
    }

    /// A global value of `data` in `func`, as `Module::declare_data_in_func` makes it.
    pub(crate) fn declare_data_in_func(
        &self,
        data: Data,
        func: &mut ir::Function,
    ) -> ir::GlobalValue {
        let (colocated, tls) = match data {
            Data::Static(n) => {
                let s = self.program.statics.get(n as usize);
                (
                    s.is_none_or(|s| self.naming.defines_static(n as usize, s)),
                    false,
                )
            }
            // Thread-local data the module defines itself.
            Data::Tls(_) => (true, true),
        };
        let user_name_ref = func.declare_imported_user_function(ir::UserExternalName {
            namespace: 1,
            index: data.id().as_u32(),
        });
        func.create_global_value(ir::GlobalValueData::Symbol {
            name: ir::ExternalName::user(user_name_ref),
            offset: ir::immediates::Imm64::new(0),
            colocated,
            tls,
        })
    }
}

/// A C library function that translation may call (Cranelift has no instruction for it). The
/// module declares it when the first function calling it is defined, so an object imports only
/// those its code calls, and its id there doesn't depend on which thread compiled what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LibFunction {
    Fmod,
    Fmodf,
}

impl LibFunction {
    const ALL: [LibFunction; 2] = [LibFunction::Fmod, LibFunction::Fmodf];

    /// The library function that is number `n` (`lib as u32`).
    pub(crate) fn of_number(n: u32) -> Option<LibFunction> {
        LibFunction::ALL.get(n as usize).copied()
    }

    /// Two arguments and a result of its type.
    pub(crate) fn signature(self, call_conv: CallConv) -> ir::Signature {
        let ty = match self {
            LibFunction::Fmod => ir::types::F64,
            LibFunction::Fmodf => ir::types::F32,
        };
        let mut sig = ir::Signature::new(call_conv);
        sig.params = vec![ir::AbiParam::new(ty); 2];
        sig.returns = vec![ir::AbiParam::new(ty)];
        sig
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            LibFunction::Fmod => "fmod",
            LibFunction::Fmodf => "fmodf",
        }
    }

    pub(crate) fn of_name(name: &str) -> Option<LibFunction> {
        (LibFunction::ALL.into_iter()).find(|lib| lib.name() == name)
    }

    /// Its parameters' and result's type.
    pub(crate) fn ty(self) -> velt_vir::vir::Ty {
        match self {
            LibFunction::Fmod => velt_vir::vir::Ty::F64,
            LibFunction::Fmodf => velt_vir::vir::Ty::F32,
        }
    }
}

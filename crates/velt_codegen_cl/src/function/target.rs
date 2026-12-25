//! What translating a function reads of the module, as a copy that worker threads share while
//! the module itself takes the compiled code (module.rs): the target ISA, what the declarations
//! say about each function and data object, and the C library functions it may call.

use cranelift_codegen::ir;
use cranelift_codegen::isa::{CallConv, TargetFrontendConfig, TargetIsa};
use cranelift_module::{DataId, FuncId, Module};

use crate::ids::{Data, Func, Ids};

/// The module's declarations as translation needs them, by the ids it uses (ids.rs).
/// `declare_*_in_func` make what `cranelift_module::Module`'s do (which read only the
/// declarations, but borrow the module).
pub(crate) struct Target<'a> {
    isa: &'a dyn TargetIsa,
    funcs: Vec<Option<Callable>>,
    externs: Vec<Option<Callable>>,
    resume: Option<Callable>,
    raise: Option<Callable>,
    /// Per static: `colocated` and thread-local.
    statics: Vec<(bool, bool)>,
    call_conv: CallConv,
}

/// A function's signature, and whether it is defined in this module (`colocated`).
type Callable = (ir::Signature, bool);

impl<'a> Target<'a> {
    /// A copy of `module`'s declarations of `ids`, for code generated for `isa` (the module's).
    pub(crate) fn of<M: Module>(isa: &'a dyn TargetIsa, module: &M, ids: &Ids) -> Self {
        let declared = module.declarations();
        let callable = |f: Func| {
            let decl = declared.get_function_decl(ids.func(f)?);
            Some((decl.signature.clone(), decl.linkage.is_final()))
        };
        let count = |n: usize| 0..n as u32;
        let statics = ids.decls.statics.iter().map(|&id| {
            let decl = declared.get_data_decl(id);
            (decl.linkage.is_final(), decl.tls)
        });
        Target {
            isa,
            funcs: count(ids.decls.funcs.len())
                .map(|n| callable(Func::Vir(n)))
                .collect(),
            externs: count(ids.decls.externs.len())
                .map(|n| callable(Func::Extern(n)))
                .collect(),
            resume: callable(Func::Resume),
            raise: callable(Func::Raise),
            statics: statics.collect(),
            call_conv: isa.default_call_conv(),
        }
    }

    fn callable(&self, func: Func) -> Option<Callable> {
        match func {
            Func::Vir(n) => self.funcs.get(n as usize)?.clone(),
            Func::Extern(n) => self.externs.get(n as usize)?.clone(),
            // An import: not defined in this module.
            Func::Lib(lib) => Some((lib.signature(self.call_conv), false)),
            Func::Resume => self.resume.clone(),
            Func::Raise => self.raise.clone(),
        }
    }

    pub(crate) fn isa(&self) -> &'a dyn TargetIsa {
        self.isa
    }

    pub(crate) fn target_config(&self) -> TargetFrontendConfig {
        self.isa.frontend_config()
    }

    /// A reference to function `func_id` from `func`, as `Module::declare_func_in_func` makes it.
    pub(crate) fn declare_func_in_func(
        &self,
        func_id: FuncId,
        func: &mut ir::Function,
    ) -> ir::FuncRef {
        let callable = Func::of(func_id).and_then(|f| self.callable(f));
        let Some((signature, colocated)) = callable else {
            panic!("ICE: function {func_id} is not declared");
        };
        let signature = func.import_signature(signature);
        let user_name_ref = func.declare_imported_user_function(ir::UserExternalName {
            namespace: 0,
            index: func_id.as_u32(),
        });
        func.import_function(ir::ExtFuncData {
            name: ir::ExternalName::user(user_name_ref),
            signature,
            colocated,
            patchable: false,
        })
    }

    /// A global value of data object `data` in `func`, as `Module::declare_data_in_func` makes it.
    pub(crate) fn declare_data_in_func(
        &self,
        data: DataId,
        func: &mut ir::Function,
    ) -> ir::GlobalValue {
        let known = Data::of(data).and_then(|d| match d {
            Data::Static(n) => self.statics.get(n as usize).copied(),
            // Thread-local data the module defines itself.
            Data::Tls(_) | Data::Slot => Some((true, true)),
        });
        let Some((colocated, tls)) = known else {
            panic!("ICE: data object {data} is not declared");
        };
        let user_name_ref = func.declare_imported_user_function(ir::UserExternalName {
            namespace: 1,
            index: data.as_u32(),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

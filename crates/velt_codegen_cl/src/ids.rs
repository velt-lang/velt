//! The ids compiled code names things by until it is defined. A thread that translates a function
//! can't declare anything in the module, and doesn't need to: it names a function by its number in
//! the program, and so on, and [`Ids`] gives the module's id when the code is defined. They have
//! the types of the module's ids (`FuncId`, `DataId`), which Cranelift takes for a name; the kind
//! is in the high bits.

use cranelift_module::{DataId, FuncId, ModuleReloc, ModuleRelocTarget};
use velt_vir::tls::TlsCall;
use velt_vir::vir;

use crate::function::LibFunction;
use crate::module::Declarations;
use crate::CodegenResult;

const KIND: u32 = 28;
const NUMBER: u32 = (1 << KIND) - 1;

/// A function code can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Func {
    /// `program.funcs`, by number.
    Vir(u32),
    /// `program.externs`, by number.
    Extern(u32),
    Lib(LibFunction),
    /// `_Unwind_Resume` (`Declarations::unwind_resume`).
    Resume,
    /// What raises a Velt panic again on Windows x64 (`SehPads::raise`).
    Raise,
}

/// A data object code can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Data {
    /// `program.statics`, by number.
    Static(u32),
    /// The storage of a `ThreadLocal`, by the first extern that has it.
    Tls(u32),
    /// The slot of Windows' cleanup pads (`SehPads::slot`).
    Slot,
}

impl Func {
    pub(crate) fn id(self) -> FuncId {
        let (kind, n) = match self {
            Func::Vir(n) => (1, n),
            Func::Extern(n) => (2, n),
            Func::Lib(lib) => (3, lib as u32),
            Func::Resume => (4, 0),
            Func::Raise => (5, 0),
        };
        assert!(n <= NUMBER, "ICE: too many functions");
        FuncId::from_u32(kind << KIND | n)
    }

    pub(crate) fn of(id: FuncId) -> Option<Func> {
        let n = id.as_u32() & NUMBER;
        Some(match id.as_u32() >> KIND {
            1 => Func::Vir(n),
            2 => Func::Extern(n),
            3 => Func::Lib(LibFunction::of_number(n)?),
            4 => Func::Resume,
            5 => Func::Raise,
            _ => return None,
        })
    }
}

impl Data {
    pub(crate) fn id(self) -> DataId {
        let (kind, n) = match self {
            Data::Static(n) => (1, n),
            Data::Tls(n) => (2, n),
            Data::Slot => (3, 0),
        };
        assert!(n <= NUMBER, "ICE: too many statics");
        DataId::from_u32(kind << KIND | n)
    }

    pub(crate) fn of(id: DataId) -> Option<Data> {
        let n = id.as_u32() & NUMBER;
        Some(match id.as_u32() >> KIND {
            1 => Data::Static(n),
            2 => Data::Tls(n),
            3 => Data::Slot,
            _ => return None,
        })
    }
}

/// The module's ids of what code names.
pub(crate) struct Ids<'a> {
    pub program: &'a vir::Program,
    pub decls: &'a Declarations,
}

impl Ids<'_> {
    /// The module's id of `func`; `None` for a library function, which is declared when the first
    /// function calling it is defined.
    pub(crate) fn func(&self, func: Func) -> Option<FuncId> {
        match func {
            Func::Vir(n) => self.decls.funcs.get(n as usize).copied(),
            Func::Extern(n) => self.decls.externs.get(n as usize).copied().flatten(),
            Func::Lib(_) => None,
            Func::Resume => self.decls.unwind_resume,
            Func::Raise => self.decls.seh_pads.map(|p| p.raise),
        }
    }

    pub(crate) fn data(&self, data: Data) -> Option<DataId> {
        match data {
            Data::Static(n) => self.decls.statics.get(n as usize).copied(),
            Data::Tls(n) => {
                let call = TlsCall::of_symbol(&self.program.externs.get(n as usize)?.symbol)?;
                self.decls.tls.get(&call.id()).copied()
            }
            Data::Slot => self.decls.seh_pads.map(|p| p.slot),
        }
    }

    /// Put the module's ids in the place of the names in `relocs`, of the code of `own`. `lib`
    /// gives a library function's.
    pub(crate) fn resolve(
        &self,
        own: FuncId,
        relocs: &mut [ModuleReloc],
        mut lib: impl FnMut(LibFunction) -> CodegenResult<FuncId>,
    ) -> CodegenResult<()> {
        for r in relocs {
            let (namespace, index) = match &mut r.name {
                ModuleRelocTarget::User { namespace, index } => (*namespace, index),
                ModuleRelocTarget::FunctionOffset(of, _) => {
                    *of = own;
                    continue;
                }
                _ => continue,
            };
            let id = match namespace {
                0 => match Func::of(FuncId::from_u32(*index)) {
                    Some(Func::Lib(l)) => Some(lib(l)?.as_u32()),
                    f => f.and_then(|f| self.func(f)).map(|id| id.as_u32()),
                },
                _ => (Data::of(DataId::from_u32(*index)))
                    .and_then(|d| self.data(d))
                    .map(|id| id.as_u32()),
            };
            *index = id.ok_or_else(|| format!("ICE: code names {namespace}:{index:#x}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_says_what_it_stands_for() {
        let libs = [LibFunction::Fmod, LibFunction::Fmodf].map(Func::Lib);
        let funcs = [
            Func::Vir(0),
            Func::Vir(NUMBER),
            Func::Extern(7),
            Func::Resume,
            Func::Raise,
        ];
        for f in funcs.into_iter().chain(libs) {
            assert_eq!(Func::of(f.id()), Some(f));
        }
        for d in [
            Data::Static(0),
            Data::Static(NUMBER),
            Data::Tls(3),
            Data::Slot,
        ] {
            assert_eq!(Data::of(d.id()), Some(d));
        }
        // The module's own ids are none of them.
        assert_eq!(Func::of(FuncId::from_u32(12)), None);
        assert_eq!(Data::of(DataId::from_u32(12)), None);
    }
}

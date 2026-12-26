//! The C signature of a declaration, by which two of one symbol are compared, and how it reads
//! (c_call.rs).

use velt_sema::hir::{self, CTy, IntTy};

use super::c_call::c_vir;
use crate::c_abi;
use crate::vir::Ty;

/// What a C type is to the C calling convention (c-ffi.md "One C function, several
/// declarations"): two declarations of one symbol whose parameters and results are of one class
/// each pass the same C signature, whatever Velt types they name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CClass {
    /// A pointer of any kind, `size_t` or `ssize_t`: one register class and width on every
    /// target Velt compiles for.
    Word,
    /// Any other integer, by width and signedness (a caller extends a narrow one by its sign).
    Int(IntTy),
    F32,
    F64,
    /// `_Bool`.
    Bool,
    /// A C struct by value.
    Struct,
    Void,
}

/// The class of C type `t`.
pub(super) fn class(t: CTy) -> CClass {
    match t {
        CTy::Int(IntTy::USize | IntTy::ISize)
        | CTy::Ptr { .. }
        | CTy::Null
        | CTy::StrBytes
        | CTy::Buf { .. }
        | CTy::CString
        | CTy::Out
        | CTy::Ref { .. } => CClass::Word,
        CTy::Int(i) => CClass::Int(i),
        CTy::F32 => CClass::F32,
        CTy::F64 => CClass::F64,
        CTy::Bool => CClass::Bool,
        CTy::Struct => CClass::Struct,
        CTy::Void => CClass::Void,
    }
}

/// A declaration's C signature, by class: what two declarations of one symbol must agree on.
#[derive(Clone, Debug)]
pub(crate) struct CSig {
    params: Vec<CClass>,
    ret: CClass,
    pub(super) variadic: bool,
    /// The Velt types it names (`c_name`), for messages.
    names: Vec<&'static str>,
    ret_name: &'static str,
}

impl CSig {
    pub(super) fn of(c: &hir::CImport) -> CSig {
        CSig {
            params: c.params.iter().map(|t| class(*t)).collect(),
            ret: class(c.ret),
            variadic: c.variadic,
            names: c.params.iter().map(|t| c_name(*t)).collect(),
            ret_name: c_name(c.ret),
        }
    }

    /// Whether `self` and `other` pass the same C signature.
    pub(super) fn same(&self, other: &CSig) -> bool {
        self.params == other.params && self.ret == other.ret && self.variadic == other.variadic
    }

    /// What differs between this signature (here) and `other` (there), for the error's note.
    pub(super) fn difference(&self, other: &CSig) -> String {
        const RULE: &str = "two declarations of one C function must pass the same C types: every pointer, `usize` and `isize` is one machine word, any other integer keeps its width and sign";
        let what = if self.params.len() != other.params.len() {
            format!(
                "it takes {} parameters here and {} there",
                self.params.len(),
                other.params.len()
            )
        } else if self.variadic != other.variadic {
            let (a, b) = if self.variadic {
                ("", " not")
            } else {
                (" not", "")
            };
            format!("it is{a} variadic here and{b} there")
        } else if let Some(k) = (0..self.params.len()).find(|&k| self.params[k] != other.params[k])
        {
            format!(
                "parameter {} is `{}` here and `{}` there",
                k + 1,
                self.names[k],
                other.names[k]
            )
        } else {
            format!(
                "the result is `{}` here and `{}` there",
                self.ret_name, other.ret_name
            )
        };
        format!("{what}: {RULE}")
    }
}

/// The type a variadic argument crossing as `t` is passed as, when C's default argument
/// promotions change it: an integer narrower than `int` and `_Bool` become an `int`, a `float`
/// a `double` (`size_t` stays itself, 32 bits on wasm32).
pub(super) fn promoted(t: CTy, wasm32: bool) -> Option<Ty> {
    match c_vir(t, wasm32) {
        Ty::I8 | Ty::I16 | Ty::U8 | Ty::U16 | Ty::Bool => Some(Ty::I32),
        Ty::F32 => Some(Ty::F64),
        _ => None,
    }
}

/// How a C function's declaration reads, for messages: `abs$u8(u8): i32`.
pub(super) fn shown_signature(declared: &str, c: &hir::CImport) -> String {
    let mut ps: Vec<&str> = c.params.iter().map(|t| c_name(*t)).collect();
    if c.variadic {
        ps.push("...");
    }
    format!("{declared}({}): {}", ps.join(", "), c_name(c.ret))
}

/// A C type as the declaration spells it.
fn c_name(t: CTy) -> &'static str {
    match t {
        CTy::Int(i) => match i {
            IntTy::I8 => "i8",
            IntTy::I16 => "i16",
            IntTy::I32 => "i32",
            IntTy::I64 => "i64",
            IntTy::ISize => "isize",
            IntTy::U8 => "u8",
            IntTy::U16 => "u16",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
            IntTy::USize => "usize",
        },
        CTy::F32 => "f32",
        CTy::F64 => "f64",
        CTy::Bool => "bool",
        CTy::Ptr { nullable: false } => "Ptr",
        CTy::Ptr { nullable: true } => "Ptr | null",
        CTy::Null => "null",
        CTy::StrBytes => "StrBytes",
        CTy::Buf { readonly: true } => "readonly array",
        CTy::Buf { readonly: false } => "array",
        CTy::CString => "CString",
        CTy::Out => "Out",
        CTy::Ref { nullable: false } => "Ref",
        CTy::Ref { nullable: true } => "Ref | null",
        CTy::Struct => "struct",
        CTy::Void => "void",
    }
}

/// The link symbol of a declaration named `declared`: without a `$suffix`, so one module can
/// declare one C function with several signatures (`objc_msgSend$rect`).
pub(super) fn base_symbol(declared: &str) -> &str {
    c_abi::base_name(declared)
}

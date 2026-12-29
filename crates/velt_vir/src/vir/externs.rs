//! External functions: runtime and C functions a program calls by symbol, and how a C
//! function's parameters and result cross its convention.

use super::{HostImport, Ty};

#[derive(Clone, Debug, PartialEq)]
pub struct ExternFn {
    pub symbol: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// Never returns (e.g. the C library's `exit`); calls to it are followed by `Unreachable`.
    pub noreturn: bool,
    /// A host function (additive): not a link symbol but the WebAssembly import this names
    /// (`symbol` is only its name in the object). `None` for every other extern.
    pub host: Option<HostImport>,
    /// A C function (`declare c`, additive): where it is declared (`path:line:col`), for the
    /// dev JIT's error when the symbol is in no loaded library. `None` for every other extern.
    pub c_decl: Option<String>,
    /// A variadic C function (`...` in C; additive): `params` are its fixed parameters, and a
    /// call passes at least as many arguments, the further ones scalars of type `I32`, `U32`,
    /// `I64`, `U64`, `F64` or `Ptr` (C's default argument promotions already applied). Backends
    /// call it with the target's variadic convention. `false` for every other extern. With
    /// `c_abi` and its `fixed` the extern is one call shape's instead (see [`CAbi::fixed`]).
    pub variadic: bool,
    /// A C function taking or returning structs by value (#2187 layer 3, additive): how its
    /// parameters and result cross, per the target's C convention (`crate::c_struct_abi`).
    pub c_abi: Option<CAbi>,
}

/// How a C function's parameters and result cross beyond their types (`ExternFn::c_abi`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CAbi {
    /// One per entry of `ExternFn::params`.
    pub params: Vec<CParam>,
    pub ret: CRet,
    /// A variadic C function called with a C struct among its further arguments (additive): this
    /// extern is the calls of one shape, with the symbol of the function's other externs.
    /// `ExternFn::params` (and `params` here) are every argument such a call passes, struct words
    /// expanded, of which the first `fixed` are the declared parameters; a further one is a
    /// scalar of a type the variadic rule allows, an `F32` word, or a `ByVal` pointer. Backends
    /// declare the symbol with the first `fixed` parameters and `...`, and call it with the
    /// target's variadic convention. `None` for every other extern.
    pub fixed: Option<u32>,
}

/// How one parameter of a C function crosses (`CAbi::params`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CParam {
    /// As its type says (also each `I64`/`F64` word of a struct passed in registers).
    Value,
    /// A `Ptr` to the callee's own copy of a struct, on the stack (LLVM `byval`).
    ByVal { size: u32, align: u32 },
    /// The first parameter, a `Ptr` to the struct result's slot (LLVM `sret`); `ret` is `Unit`.
    Sret { size: u32, align: u32 },
}

/// How a C function's result crosses (`CAbi::ret`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CRet {
    /// As `ExternFn::ret` says.
    Value,
    /// A struct in registers: `ExternFn::ret` is an `Agg` of one to four scalar words of one
    /// size, packed (eightbytes, or an AAPCS64 HFA's `F32`s), which the call's destination
    /// receives whole (LLVM a `{ a, b }` result, Cranelift one return per word).
    Words,
}

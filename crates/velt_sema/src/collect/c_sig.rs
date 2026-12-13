//! The signature of a C function (`declare c("lib") function`, docs/internals/design/c-ffi.md):
//! what crosses to C. Integers, `f32`, `f64` and `bool` cross by value, and `void` as the
//! result; pointers, buffers, strings and structs come with `velt/ffi`. A `@repr("transparent")`
//! struct crosses as its one field ([`crossing_ty`]). Anything else is an
//! error naming the parameter. Host functions' signatures are made here too (`host_sig`).

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::c_ref::{mentions_ref, misplaced_ref, ref_param, written_ref};
use crate::ctx::Ctx;
use crate::defs::{FnKind, ParamSig};
use crate::hir::{CImport, CTy, DefId, FloatTy, Nothing, PassMode, TyId, TyKind};

/// What may cross, for the errors.
const ALLOWED: &str = "integers (`i8` … `u64`, `isize`, `usize`), `f32`, `f64`, `bool`, \
                       `Ptr<T>` and `Ptr<T> | null` (velt/ffi), a `@repr(\"transparent\")` struct of \
                       one of them, and for a parameter `null`, \
                       `StrBytes`, `CString`, `Out<T>` of a number, `bool`, `Ptr<T> | null` or a C struct (velt/ffi), arrays of numbers (`u8[]`, `readonly f64[]`) and arrays of C structs (`readonly S[]`, `S[]`)";

/// The module of std's `StrBytes` (std/ffi/str_bytes.velt).
const STR_BYTES_MODULE: &str = velt_common::std_module!(ffi_str_bytes);

/// velt/ffi's classes a C function takes by address (std/ffi/{c_string,out}.velt).
const C_STRING: &str = velt_common::std_item!(ffi_c_string, "CString");
const OUT: &str = velt_common::std_item!(ffi_out, "Out");

/// The module of velt/ffi's `CVarArgs`, the type of C's `...` (std/ffi/c_var_args.velt).
const C_VAR_ARGS_MODULE: &str = velt_common::std_module!(ffi_c_var_args);

/// The imports of extern function `d` (`kind`, declared in `module`) with signature `sig`:
/// a host function's (`host_sig`) or a C function's, recorded on its `FnInfo`.
pub(super) fn foreign_imports(
    cx: &mut Ctx,
    (d, kind, module): (DefId, FnKind, usize),
    sig: &ast::FnSig,
    ps: &mut Vec<ParamSig>,
    ret: &mut TyId,
) {
    if kind != FnKind::Extern {
        return;
    }
    let host = sig
        .host
        .is_some()
        .then(|| super::host_sig::host_import(cx, cx.scopes[module].is_std, sig, ps, ret));
    let c = sig.c.as_ref().map(|lib| CImport {
        errno: lib.errno,
        ..c_import(cx, module, (&lib.library, lib.span), sig, ps, *ret)
    });
    // C's `...` is no parameter of the function: a call passes the fixed ones, then any number
    // of variadic arguments (`body::expr::c_varargs`).
    if c.as_ref().is_some_and(|c| c.variadic) {
        ps.pop();
    }
    let f = cx.fn_info_mut(d);
    f.host = host;
    f.c = c;
}

/// The import of C function `sig` of `library` (parameter types `ps`, result `ret`), reporting
/// what cannot cross. Reported types cross as `void`: the program does not compile.
fn c_import(
    cx: &mut Ctx,
    module: usize,
    (library, at): (&str, velt_common::Span),
    sig: &ast::FnSig,
    ps: &[ParamSig],
    ret: TyId,
) -> CImport {
    let name = &sig.name.name;
    if library.is_empty()
        || library
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        cx.err(
            "a C library's name is a plain logical name (`declare c(\"sqlite3\")`), which the package's manifest maps to a library per target",
            at,
        );
    }
    let fixed = |what: &str| format!("a C function {what}: its C signature fixes every type");
    if let Some(g) = sig.generics.first() {
        cx.err(fixed("has no type parameters"), g.name.span);
    }
    if sig.this_param.is_some() {
        cx.err(fixed("has no `this` parameter"), sig.name.span);
    }
    // `...args: CVarArgs` last: C's `...`, not a parameter that crosses.
    let variadic = sig
        .params
        .last()
        .is_some_and(|p| p.rest && is_c_var_args(cx, module, &p.ty));
    let fixed = sig.params.len() - usize::from(variadic);
    let params: Vec<CTy> = sig.params[..fixed]
        .iter()
        .zip(ps)
        .map(|(p, s)| param(cx, module, name, p, s.ty))
        .collect();
    if cx.c_async_fns.contains(&sig.name.span) {
        async_params(cx, name, sig, &params, variadic);
    }
    let param_tys: Vec<TyId> = ps.iter().map(|p| p.ty).collect();
    super::c_async::check_completions(cx, name, sig, &param_tys, ret);
    if let Some(t) = sig.ret.as_ref().filter(|t| mentions_ref(cx, module, t)) {
        cx.error(
            Diagnostic::error(
                format!("C function `{name}` can't return a `Ref<S>`: C reads a `Ref` through a parameter"),
                t.span,
            )
            .with_note("a C function returning a struct returns it by value (`S`) or as a pointer (`Ptr<S>`)"),
        );
    }
    let ret_ty = match cx.ty.kind(ret) {
        TyKind::Unit => Some(CTy::Void),
        _ => crossing_ty(cx, ret),
    };
    let ret = ret_ty.unwrap_or_else(|| {
        let shown = cx.display(ret);
        let span = sig.ret.as_ref().map_or(sig.name.span, |t| t.span);
        if cx.is_c_struct_ty(ret) {
            return CTy::Struct;
        }
        let note = match cx.c_async_fns.contains(&sig.name.span) && shown.starts_with("Promise<") {
            true => format!("an async C function declares what C returns: its calls give a promise of it (`declare c(\"{library}\") async function {name}(…): R;` is called as `Promise<R>`)"),
            false => format!("a C function returns `void`, {ALLOWED}"),
        };
        cx.error(
            Diagnostic::error(
                format!("C function `{name}` returns `{shown}`, which cannot cross from C"),
                span,
            )
            .with_note(note),
        );
        CTy::Void
    });
    CImport {
        errno: false,
        library: library.to_string(),
        params,
        ret,
        variadic,
    }
}

/// The parameters of async C function `name` (crossing as `params`): an async call runs after
/// the caller's statement, on the library's pool (`super::c_async`), so it takes only what is
/// copied or moved into it: scalars, pointers, C structs by value and `CString`. What is borrowed
/// for a call (`StrBytes`, arrays, `Out`, `Ref`) and C's `...` are errors.
fn async_params(cx: &mut Ctx, name: &str, sig: &ast::FnSig, params: &[CTy], variadic: bool) {
    if let Some(c) = sig.c.as_ref().filter(|c| c.errno) {
        cx.error(
            Diagnostic::error(
                format!("async C function `{name}` can't ask for `errno`"),
                c.span,
            )
            .with_note("`errno` is the pool thread's, gone when the call's promise settles: return the error from C (a status or a negative result)"),
        );
    }
    if variadic {
        let at = sig.params.last().map_or(sig.name.span, |p| p.span);
        cx.error(
            Diagnostic::error(format!("async C function `{name}` can't take C's `...`"), at)
                .with_note("an async call's arguments are moved into it: declare the variadic function synchronous, or declare a fixed form of it"),
        );
    }
    for (p, t) in sig.params.iter().zip(params) {
        let (what, instead) = match t {
            CTy::StrBytes => (
                "`StrBytes` is borrowed for a synchronous call",
                "an async call takes a `CString`",
            ),
            CTy::Buf { .. } => (
                "an array is borrowed for a synchronous call",
                "an async call takes a pointer to memory C may keep (`Ptr<T>`)",
            ),
            CTy::Out => (
                "an `Out` is written during a synchronous call",
                "an async call returns its result",
            ),
            CTy::Ref { .. } => (
                "a `Ref` is borrowed for a synchronous call",
                "an async call takes the struct by value or a `Ptr<S>`",
            ),
            _ => continue,
        };
        cx.error(
            Diagnostic::error(
                format!("parameter `{}` of async C function `{name}`: {what}", p.name.name),
                p.ty.span,
            )
            .with_note(format!("{instead}; its arguments are moved into the call, which runs on the library's threads")),
        );
    }
}

/// What crosses for parameter `p` (type `ty`) of C function `name`.
fn param(cx: &mut Ctx, module: usize, name: &str, p: &ast::Param, ty: TyId) -> CTy {
    if p.rest {
        let shown = cx.display(ty);
        cx.error(
            Diagnostic::error(
                format!("C function `{name}` cannot have a rest parameter of type `{shown}`"),
                p.span,
            )
            .with_note("C's `...` is declared last as `...args: CVarArgs` (velt/ffi)"),
        );
        return CTy::Void;
    }
    let what = if p.optional || p.default.is_some() {
        Some("an optional parameter")
    } else if p.pattern.is_some() {
        Some("a destructured parameter")
    } else {
        None
    };
    if let Some(what) = what {
        cx.err(
            format!("C function `{name}` cannot have {what}: C takes every argument"),
            p.span,
        );
        return CTy::Void;
    }
    if let Some(nullable) = written_ref(cx, module, &p.ty) {
        return ref_param(cx, (name, p), ty, nullable);
    }
    if mentions_ref(cx, module, &p.ty) {
        misplaced_ref(cx, name, &format!("parameter `{}`", p.name.name), &p.ty);
        return CTy::Void;
    }
    if let Some(t) = crossing_ty(cx, ty) {
        return t;
    }
    if is_null(cx, ty) {
        return CTy::Null;
    }
    if let Some(t) = by_address(cx, ty) {
        return t;
    }
    match cx.ty.kind(ty) {
        TyKind::Str if is_str_bytes(cx, module, &p.ty) => return CTy::StrBytes,
        TyKind::Str => {
            cx.error(
                Diagnostic::error(
                    format!(
                        "`string` cannot be passed to C: declare parameter `{}` of `{name}` as `StrBytes` (velt/ffi) to pass its bytes, borrowed",
                        p.name.name
                    ),
                    p.ty.span,
                )
                .with_note("`StrBytes` passes the string's UTF-8 bytes without a NUL, and the binding passes their length (`byteLength(s)`); a C function that needs a NUL-terminated string takes a `CString`"),
            );
            return CTy::Void;
        }
        TyKind::Array(e) if is_number(cx, *e) => {
            return CTy::Buf {
                readonly: super::sigs::written_readonly(&p.ty),
            };
        }
        // An array of C structs (#2187): its elements are inline at C's layout, so its first
        // element's address is a `const S *` (`readonly S[]`) or an `S *` C writes.
        &TyKind::Array(e) if cx.is_c_struct_ty(e) => {
            let readonly = super::c_ref::written_readonly_array(cx, module, &p.ty);
            if let Some(why) = (!readonly).then(|| c_unwritable(cx, e, 0)).flatten() {
                let shown = cx.display(e);
                cx.error(
                    Diagnostic::error(
                        format!(
                            "parameter `{}` of C function `{name}` is an array of `{shown}` C may write, and `{shown}` has {why}",
                            p.name.name
                        ),
                        p.ty.span,
                    )
                    .with_note("an array C only reads is `readonly S[]` (`const S *`), written so at the parameter or in a type alias of it; C writing these fields would forge a Velt value"),
                );
                return CTy::Void;
            }
            return CTy::Buf { readonly };
        }
        _ => {}
    }
    let shown = cx.display(ty);
    if cx.is_c_struct_ty(ty) {
        return CTy::Struct;
    }
    let d = Diagnostic::error(
        format!(
            "parameter `{}` of C function `{name}` has type `{shown}`, which cannot cross to C",
            p.name.name
        ),
        p.ty.span,
    );
    let d = match out_refusal(cx, ty) {
        Some(why) => d.with_note(why),
        None => d.with_note(format!("a C function takes {ALLOWED}")),
    };
    cx.error(d);
    CTy::Void
}

impl Ctx<'_> {
    /// The initializer the compiler makes for global `d` (of type `ann`), if any: a symbol
    /// constant's or a C constant's.
    pub(crate) fn made_init(&mut self, d: DefId, ann: Option<TyId>) -> Option<crate::hir::Expr> {
        self.symbol_init(d, ann)
            .or_else(|| self.c_const_init(d, ann))
    }

    /// The initializer of global `d` (of type `ann`) when it is a `declare c const` or a C
    /// variable (`declare c("lib") let`): a placeholder never evaluated, as a constant's value
    /// comes from C headers after sema (`GlobalDef::c_const`) and a variable is read from C
    /// memory (`GlobalDef::c_global`), which lowering does. A type that can't hold one is
    /// reported.
    fn c_const_init(&mut self, d: DefId, ann: Option<TyId>) -> Option<crate::hir::Expr> {
        let g = self
            .global(d)
            .filter(|g| g.src.c_const || g.src.c_global.is_some())?;
        let (name, at, global) = (g.name.clone(), g.src.span, g.src.c_global);
        let t = ann?;
        let cty = value_ty(self, t);
        if cty.is_none() && t != self.ty.error {
            let shown = self.display(t);
            let (what, a) = match global {
                Some(_) => ("C variable", "a C variable"),
                None => ("C constant", "a C constant"),
            };
            self.error(
                Diagnostic::error(
                    format!("{what} `{name}` has type `{shown}`, which can't hold {a}"),
                    at,
                )
                .with_note(format!("{a} is an integer (`i8` … `u64`, `isize`, `usize`), `f32`, `f64`, `bool`, `Ptr<T>` or `Ptr<T> | null` (velt/ffi)")),
            );
        }
        let c_global = match (global, cty) {
            (Some((lib, writable)), Some(ty)) => Some(crate::hir::CGlobal {
                library: lib.library.clone(),
                symbol: name.clone(),
                ty,
                writable,
            }),
            _ => None,
        };
        if let crate::defs::DefInfo::Global(g) = &mut self.info[d.0 as usize] {
            match global {
                Some(_) => g.c_global = c_global,
                None => g.c_const = cty,
            }
        }
        Some(crate::hir::Expr {
            kind: crate::hir::ExprKind::Lit(crate::hir::Lit::Unit),
            ty: t,
            span: at,
        })
    }
}

/// What crosses for a parameter or result of a C function (`declare c`, `@export`) of type
/// `ty`: what [`value_ty`] says, or for a `@repr("transparent")` struct what crosses for its one
/// field (lowering passes the field: velt_vir `c_call.rs`, `c_export.rs`).
pub(crate) fn crossing_ty(cx: &mut Ctx, mut ty: TyId) -> Option<CTy> {
    // A transparent struct of a transparent struct of …, to any depth (`W<W<W<f64>>>`). A struct
    // can't hold itself by value (reported elsewhere): a type met again stops an erroneous
    // program, and the bound one whose generic arguments grow at each level.
    let mut seen: Vec<TyId> = vec![];
    while seen.len() < MAX_TRANSPARENT_DEPTH {
        if let Some(t) = value_ty(cx, ty) {
            return Some(t);
        }
        if seen.contains(&ty) {
            return None;
        }
        seen.push(ty);
        ty = crate::decorators::transparent_field(cx, ty)?;
    }
    None
}

/// How many transparent structs [`crossing_ty`] looks through: more than any type written by hand
/// nests, few enough that a type that never ends costs nothing.
const MAX_TRANSPARENT_DEPTH: usize = 1024;

/// What crosses for a value of type `ty` (`None`: nothing can).
pub(crate) fn value_ty(cx: &Ctx, ty: TyId) -> Option<CTy> {
    match cx.ty.kind(ty) {
        TyKind::Int(i) => Some(CTy::Int(*i)),
        TyKind::Float(FloatTy::F32) => Some(CTy::F32),
        TyKind::Float(FloatTy::F64) => Some(CTy::F64),
        TyKind::Bool => Some(CTy::Bool),
        // `Ptr<T> | null` (or `| undefined`): `NULL` is the nothing.
        TyKind::Option(inner, n) if *n != Nothing::Both && is_c_ptr(cx, *inner) => {
            Some(CTy::Ptr { nullable: true })
        }
        _ if is_c_ptr(cx, ty) => Some(CTy::Ptr { nullable: false }),
        _ => None,
    }
}

/// Does the written type `t` (in `module`) name velt/ffi's `StrBytes`, directly
/// (`StrBytes`, imported) or through a namespace (`ffi.StrBytes`)? A look-alike alias of
/// `string` does not.
fn is_str_bytes(cx: &Ctx, module: usize, t: &ast::TypeExpr) -> bool {
    names_ffi_alias(cx, module, t, ("StrBytes", STR_BYTES_MODULE))
}

/// Does the written type `t` (in `module`) name velt/ffi's `CVarArgs`, as `StrBytes` is named
/// ([`is_str_bytes`])?
pub(crate) fn is_c_var_args(cx: &Ctx, module: usize, t: &ast::TypeExpr) -> bool {
    names_ffi_alias(cx, module, t, ("CVarArgs", C_VAR_ARGS_MODULE))
}

/// Does the written type `t` (in `module`) name the std alias `alias` declared in std module
/// `defining`, directly or through a namespace? A look-alike alias does not.
fn names_ffi_alias(
    cx: &Ctx,
    module: usize,
    t: &ast::TypeExpr,
    (alias_name, defining): (&str, &str),
) -> bool {
    let ast::TypeExprKind::Named { path, args } = &t.kind else {
        return false;
    };
    args.is_empty() && names_ffi_item(cx, module, path, (alias_name, defining))
}

/// Does `path` (written in `module`) name the std alias `alias_name` declared in std module
/// `defining`, directly or through a namespace?
pub(super) fn names_ffi_item(
    cx: &Ctx,
    module: usize,
    path: &[ast::Ident],
    (alias_name, defining): (&str, &str),
) -> bool {
    // By the alias's own declaration, so a renamed import (`StrBytes as SB`) is it too.
    match path_item(cx, module, path) {
        Some(crate::ctx::Item::Alias(a)) => {
            let alias = &cx.aliases[a as usize];
            let m = alias.module;
            alias.decl.name.name == alias_name
                && cx.modules[m].is_std
                && cx.modules[m].path == defining
        }
        _ => false,
    }
}

/// The item `path` (written in `module`) names: a name in scope, or one a namespace's module
/// exports (`ffi.StrBytes`).
pub(super) fn path_item(cx: &Ctx, module: usize, path: &[ast::Ident]) -> Option<crate::ctx::Item> {
    match path {
        [n] => cx.scopes[module].items.get(&n.name).copied(),
        [ns, n] => {
            let m = *cx.scopes[module].namespaces.get(&ns.name)?;
            super::exports::export_of(cx, m, &n.name)
        }
        _ => None,
    }
}

/// Why C may not write C struct `s` in place (an element of an `S[]` C writes), `depth` structs
/// deep: a `bool` field, which C could write as another byte, or a non-null pointer field, which C
/// could write `NULL` into. `None` when every field takes any bits C writes.
fn c_unwritable(cx: &Ctx, s: TyId, depth: u32) -> Option<String> {
    let TyKind::Adt(d, _) = cx.ty.kind(s) else {
        return None;
    };
    let fields: Vec<(String, TyId)> = (cx.adt(*d)?.fields.iter())
        .map(|f| (f.name.clone(), f.declared))
        .collect();
    fields.into_iter().find_map(|(name, t)| match cx.ty.kind(t) {
        TyKind::Bool => Some(format!("a `bool` field (`{name}`)")),
        _ if is_c_ptr(cx, t) => Some(format!(
            "a non-null pointer field (`{name}`), which C could write `NULL` into: declare it `Ptr<T> | null`"
        )),
        _ if depth < 32 && cx.is_c_struct_ty(t) => c_unwritable(cx, t, depth + 1)
            .map(|why| format!("{why} in its field `{name}`")),
        _ => None,
    })
}

/// Is `ty` a number type an array of which C reads as a C array (integers, `f32`, `f64`)?
fn is_number(cx: &Ctx, ty: TyId) -> bool {
    matches!(
        cx.ty.kind(ty),
        TyKind::Int(_) | TyKind::Float(FloatTy::F32 | FloatTy::F64)
    )
}

/// The error for using a `Ptr<A>` where a `Ptr<B>` is expected (`expected`; `from` the value's
/// type), or `None` when `expected` is no `Ptr`: pointers to different C types never convert
/// implicitly, so the messages of other types' conversions don't fit.
pub(crate) fn ptr_conversion(
    cx: &Ctx,
    from: TyId,
    expected: TyId,
    at: velt_common::Span,
) -> Option<Diagnostic> {
    let TyKind::Ptr(target) = cx.ty.kind(expected) else {
        return None;
    };
    // The same pointee: what differs is the `null` (`Ptr<T> | null` for a `Ptr<T>`), which the
    // ordinary mismatch names.
    if matches!(cx.ty.kind(from), TyKind::Ptr(p) if p == target) {
        return None;
    }
    let (f, e) = (cx.display(from), cx.display(expected));
    let target = cx.display(*target);
    Some(
        Diagnostic::error(format!("a `{f}` is not a `{e}`"), at).with_note(format!(
            "pointers to different C types never convert implicitly: in `unsafe` code, `Ptr.cast<{target}>(p)` makes one, stating that a `{target}` is at that address"
        )),
    )
}

/// velt/ffi's `CString`, or `Out<T>` of what C may write into a word it is given the address of,
/// which cross as an address.
fn by_address(cx: &Ctx, ty: TyId) -> Option<CTy> {
    let TyKind::Adt(d, args) = cx.ty.kind(ty) else {
        return None;
    };
    match cx.adt(*d)?.qual_name.as_str() {
        C_STRING => Some(CTy::CString),
        OUT if args.first().is_some_and(|t| out_value(cx, *t)) => Some(CTy::Out),
        _ => None,
    }
}

/// Why an `Out<T>` C can't write is refused, when `ty` is one: a non-null pointer (C may write
/// `NULL`), or a value whose word C writing would forge (a class, a `symbol`, a `shared<T>`).
fn out_refusal(cx: &Ctx, ty: TyId) -> Option<&'static str> {
    let TyKind::Adt(d, args) = cx.ty.kind(ty) else {
        return None;
    };
    if cx.adt(*d)?.qual_name != OUT {
        return None;
    }
    let value = *args.first()?;
    Some(if is_c_ptr(cx, value) {
        "C may write `NULL` into an `Out` of a pointer: declare it `Out<Ptr<T> | null>`"
    } else {
        "C writes an `Out<T>` of a number, `bool`, `Ptr<T> | null` or a C struct: anything else C wrote would forge a Velt value (a reference, a symbol)"
    })
}

/// May C write the `value` of an `Out<T>` of type `ty`? A number, a `bool`, or a pointer that may
/// be `NULL` (`T **`: `Out<Ptr<T> | null>`, #3094). Not a non-null `Ptr<T>`, since C may write
/// `NULL` into it; not a class reference, a `symbol` or a `shared<T>`, one word too, which C
/// writing would forge a counted reference. A C struct too (`S *`, #2187): its fields are C's, and
/// its non-null pointers are checked where `value` is read (std/ffi/out.velt).
fn out_value(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Bool => true,
        TyKind::Option(inner, n) => *n != Nothing::Both && is_c_ptr(cx, *inner),
        _ => is_number(cx, ty) || cx.is_c_struct_ty(ty),
    }
}

/// Is `ty` a `Ptr<T>` C can hold: one to a C type (`declare c type`, `declare c struct`), a
/// number, `bool`, `void` or another such pointer (`Ptr<Ptr<u8>>` for `char **`)? `Ptr<string>`
/// means nothing in C.
pub(crate) fn is_c_ptr(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        // One whose pointee was refused where it was written is a pointer still, reported
        // once, there (`Ctx::ptr_type_written`).
        TyKind::Ptr(t) => c_pointee(cx, *t) || cx.type_level.ptr_refused_types.contains(&ty),
        _ => false,
    }
}

/// Can a C pointer point at a `ty`?
pub(crate) fn c_pointee(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Unit => true,
        // `CFunction<F>` (#2187 step 5): a C function pointer.
        TyKind::FnPtr { .. } => c_fn_refusal(cx, ty).is_none(),
        TyKind::Adt(d, _) => cx
            .adt(*d)
            .is_some_and(|a| a.decl.is_some_and(|t| t.c_type || t.c_struct)),
        TyKind::Ptr(_) => is_c_ptr(cx, ty),
        // A pointer that may be NULL (`char **environ`: `Ptr<Ptr<u8> | null>`), the same word.
        TyKind::Option(inner, n) => *n != Nothing::Both && is_c_ptr(cx, *inner),
        _ => false,
    }
}

/// Is `ty` the type `null` (an option of nothing)?
pub(crate) fn is_null(cx: &Ctx, ty: TyId) -> bool {
    matches!(cx.ty.kind(ty), TyKind::Option(inner, Nothing::Null) if *inner == cx.ty.never)
}

/// A `struct` an extern takes is the caller's storage, never a copy of it (#641): the runtime or
/// the C function fills a runtime layout through it (a runtime function writes one it names
/// `out` or `slot`).
///
/// A runtime function std declares writes the `string` it takes as `out` or `buf`: a string
/// builder it appends to, or the slot it puts its result in (https://veltlang.com/docs/reference/modules/
/// "Runtime declarations"). Its argument is a mutable borrow, so the owner of the place is
/// modified too: a `StringBuilder` param of a function that appends to it is no read-only
/// (`frozen`) one whose fields the optimizer may read once.
pub(super) fn extern_struct_params(
    cx: &Ctx,
    (kind, module): (FnKind, usize),
    intrinsic: bool,
    ps: &mut [ParamSig],
) {
    if kind != FnKind::Extern || intrinsic {
        return;
    }
    if cx.scopes[module].is_std {
        for p in &mut *ps {
            let written = p.name == "out" || p.name == "buf";
            if written && p.mode == PassMode::Borrow && matches!(cx.ty.kind(p.ty), TyKind::Str) {
                p.mode = PassMode::BorrowMut;
            }
        }
    }
    for p in ps {
        if p.mode == PassMode::Copy && cx.declared_struct(p.ty) {
            let written = p.name == "out" || p.name == "slot";
            p.mode = if written {
                PassMode::BorrowMut
            } else {
                PassMode::Borrow
            };
        }
    }
}

/// Why the function type `f` is no C function's (the `F` of `CFunction<F>`, #2187 step 5), or
/// `None` when C can call a function of it: its parameters and result cross by value as a
/// `declare c` function's ([`value_ty`]: numbers, `bool`, pointers, other `CFunction`s), the result
/// may be `void`, and it has no rest parameter. A type parameter (checked where
/// it is instantiated) and an error pass.
pub(crate) fn c_fn_refusal(cx: &Ctx, f: TyId) -> Option<String> {
    const CROSSES: &str = "numbers, `bool`, `Ptr<T>`, `Ptr<T> | null` and other `CFunction`s cross, and `void` as the result";
    match cx.ty.kind(f) {
        TyKind::Param(_) | TyKind::Error => None,
        // What the type says it throws is not C's: a call through the pointer throws nothing, and a
        // Velt function converted to one reports its errors as uncaught (velt_vir c_thunk.rs).
        TyKind::FnPtr {
            params, ret, rest, ..
        } => {
            if *rest {
                return Some("a C function pointer has no rest parameter: C's variadic functions can't be called back".into());
            }
            for (k, p) in params.iter().enumerate() {
                if value_ty(cx, *p).is_none() && !matches!(cx.ty.kind(*p), TyKind::Error) {
                    return Some(format!(
                        "parameter {} is `{}`, which can't cross to or from C: {CROSSES}",
                        k + 1,
                        cx.display(*p)
                    ));
                }
            }
            if cx.is_c_str(*ret) {
                return Some("its result is a `CStr`, a string Velt would have to keep alive for C: return a `Ptr<u8>` to memory you manage".into());
            }
            match cx.ty.kind(*ret) {
                TyKind::Unit | TyKind::Error => None,
                _ if value_ty(cx, *ret).is_some() => None,
                _ => Some(format!(
                    "its result is `{}`, which can't cross to or from C: {CROSSES}",
                    cx.display(*ret)
                )),
            }
        }
        _ => Some(format!(
            "`{}` is not a function type: a C function pointer is written `CFunction<(a: i32) => i32>`",
            cx.display(f)
        )),
    }
}

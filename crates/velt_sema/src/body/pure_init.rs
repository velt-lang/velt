//! Module constants initialized by a call (`const Counter = component(...)`, #383). Such a
//! constant is not stored: like every module constant, its initializer is evaluated at each use
//! (VIR `global()`). That matches TypeScript's evaluate-once only when the call is pure (no
//! effects, bounded, cannot throw, reads no constant the program changes) and its result is a
//! value, so this module checks both. Where "a new value at each use" would show (a comparison
//! by identity, a change through another name), the constant is kept in the module state
//! instead (`crate::kept_consts::keep`).

use std::sync::Arc;

use rustc_hash::FxHashMap;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::{BodyState, FnKind, ThrowSrc};
use crate::hir::{
    self, AdtKind, Callee, DefId, Expr, ExprKind as H, Intrinsic, StmtKind as S, TyId, TyKind,
};
use crate::visit::{self, VisitMut};

/// Why a function cannot initialize a module constant: what it does, where, and the calls that
/// lead there from the function the initializer calls.
#[derive(Clone, Debug)]
pub(crate) struct Impure {
    what: String,
    span: Span,
    via: Option<Arc<Via>>,
    /// It is async: the value can never be known before `main` runs, so the constant cannot
    /// be kept as module state either. (One that may throw is kept: an error thrown while the
    /// module state is initialized ends the process, as in Node.)
    fatal: bool,
}

/// The calls that lead to an [`Impure`] reason, outermost first: a shared list, so each caller
/// adds its own name in constant time however deep the chain is.
#[derive(Debug)]
struct Via {
    name: String,
    rest: Option<Arc<Via>>,
}

impl Impure {
    fn via(&self) -> impl Iterator<Item = &str> {
        std::iter::successors(self.via.as_deref(), |v| v.rest.as_deref()).map(|v| v.name.as_str())
    }
}

/// One of [`check_init`]'s own diagnostics: why an initializer is not a constant value. The
/// caller drops them when the constant is kept as module state instead, unless one is `fatal`
/// (the initializer is async: module state is initialized where nothing can await it). Diagnostics of the functions it calls are never among them.
pub(crate) struct NotConstant {
    pub(crate) diag: Diagnostic,
    pub(crate) fatal: bool,
}

fn own(out: &mut Vec<NotConstant>, diag: Diagnostic) {
    out.push(NotConstant { diag, fatal: false });
}

/// Memoized purity of functions (`None` while being decided: a call back into it is recursion).
pub(crate) type PurityMemo = FxHashMap<DefId, Option<Result<(), Impure>>>;

/// Check the initializer of module constant `name` (type `ty`): constant expressions, and calls
/// of pure named functions with constant arguments.
pub(crate) fn check_init(
    cx: &mut Ctx,
    name: &str,
    init: &Expr,
    ty: TyId,
    out: &mut Vec<NotConstant>,
) {
    // A table: an array literal as the whole initializer (not inside a struct, a tuple, …).
    if let H::ArrayLit(xs) = &init.kind {
        table_ok(cx, name, init, xs, out);
        return;
    }
    // Number literals, each a table element: only the element type is checked.
    if let H::ConstArray(_) = &init.kind {
        table_ok(cx, name, init, &[], out);
        return;
    }
    if !init_ok(cx, name, init, out) || !has_call(init) {
        return;
    }
    if let Some(what) = reference_part(cx, value_ty(init, ty), 0) {
        own(
            out,
            Diagnostic::error(
                format!(
                    "module constant `{name}` has type `{}` ({what}): initialized by a call, it would be a new object at each use",
                    cx.display(ty)
                ),
                init.span,
            )
            .with_note("module constants are evaluated at each use; only values (numbers, strings, structs, tuples, enums and functions) can come from a call")
            .with_note("create it in `main` and pass it where it is needed"),
        );
    }
}

/// The type whose values `init` (of type `ty`) makes: an interface value made from an object
/// literal (`body/expr/iface_object.rs`) is its struct of functions and values, which a new one
/// at each use doesn't tell from the last (its fields can't be written through the interface,
/// and `===` on the constant is rejected: `check_identity`).
fn value_ty(init: &Expr, ty: TyId) -> TyId {
    let mut x = init;
    while let H::WrapSome(i) | H::Upcast(i) | H::Cast(i) = &x.kind {
        x = i;
    }
    match &x.kind {
        H::ToDyn { expr, .. } if x.ty == ty => expr.ty,
        _ => ty,
    }
}

/// Does `init` compute a new value at each use (a call, a closure or a function reference), so
/// that a use by value is another reference to it and identity shows?
pub(crate) fn has_call(e: &Expr) -> bool {
    match &e.kind {
        H::Call { .. } | H::Closure(_) | H::FnRef(..) => true,
        H::Unary { expr, .. }
        | H::Cast(expr)
        | H::WrapSome(expr)
        | H::Upcast(expr)
        | H::ToDyn { expr, .. } => has_call(expr),
        H::Binary { lhs, rhs, .. } | H::Logical { lhs, rhs, .. } => has_call(lhs) || has_call(rhs),
        H::If { cond, then, els } => has_call(cond) || has_call(then) || has_call(els),
        H::AdtLit { fields: xs, .. } | H::Variant { args: xs, .. } | H::Tuple(xs) => {
            xs.iter().any(has_call)
        }
        _ => false,
    }
}

/// Is module constant `d` a table (an array literal stored once as read-only data)? Not once it
/// is module state (`crate::kept_consts::keep`).
pub(crate) fn is_table(cx: &Ctx, d: DefId) -> bool {
    cx.global(d)
        .filter(|g| !g.stored)
        .and_then(|g| g.init.as_ref())
        .is_some_and(|init| matches!(init.kind, H::ArrayLit(_) | H::ConstArray(_)))
}

/// The error `msg` for table `name` used where the compiler cannot follow what is done with
/// it: it could be modified there.
pub(crate) fn table_escapes(name: &str, msg: String, span: velt_common::Span) -> Diagnostic {
    Diagnostic::error(msg, span)
        .with_note("a table is read-only data, and this use could modify it")
        .with_note(format!("use a copy: `{name}.slice()`"))
}

/// Is a use by value of module constant `d` another reference to a function it computes? Only
/// functions, and interface values made from object literals (whose fields can't be written
/// through the interface: [`value_ty`]): a struct or object constant moved into a variable
/// would be a copy that the constant doesn't see changes to (TypeScript aliases it), so those
/// are kept in the module state instead (`crate::kept_consts::keep`).
pub(crate) fn shares_on_move(cx: &mut Ctx, d: DefId) -> bool {
    let Some(g) = cx.global(d) else { return false };
    let ty = g.ty;
    let Some(init) = g.init.as_ref().filter(|i| has_call(i)) else {
        return false;
    };
    let literal = value_ty(init, ty) != ty;
    let shared = literal || matches!(cx.ty.kind(ty), TyKind::FnPtr { .. } | TyKind::Closure(_));
    shared && !cx.is_copy(ty)
}

/// Report what in `e` is not allowed; false when something was reported.
fn init_ok(cx: &mut Ctx, name: &str, e: &Expr, out: &mut Vec<NotConstant>) -> bool {
    match &e.kind {
        H::Lit(_) | H::Global(_) | H::Closure(_) | H::FnRef(..) => true,
        H::Unary { expr, .. }
        | H::Cast(expr)
        | H::WrapSome(expr)
        | H::Upcast(expr)
        | H::ToDyn { expr, .. }
        | H::Field { base: expr, .. } => init_ok(cx, name, expr, out),
        H::Binary { lhs, rhs, .. } | H::Logical { lhs, rhs, .. } => {
            init_ok(cx, name, lhs, out) && init_ok(cx, name, rhs, out)
        }
        H::If { cond, then, els } => {
            init_ok(cx, name, cond, out)
                && init_ok(cx, name, then, out)
                && init_ok(cx, name, els, out)
        }
        H::AdtLit { fields: xs, .. } | H::Variant { args: xs, .. } | H::Tuple(xs) => {
            xs.iter().all(|x| init_ok(cx, name, x, out))
        }
        H::Call {
            callee: Callee::Def(f, _),
            args,
        } => call_ok(cx, name, *f, args, e.span, out),
        H::Call {
            callee: Callee::Intrinsic(i),
            args,
        } => match effect_of(*i) {
            None => args.iter().all(|x| init_ok(cx, name, x, out)),
            Some(what) => {
                own(
                    out,
                    Diagnostic::error(
                        format!("cannot initialize module constant `{name}`: it {what}"),
                        e.span,
                    )
                    .with_note(fix_note(name)),
                );
                false
            }
        },
        H::Call {
            callee: Callee::Indirect(_),
            ..
        } => {
            own(
            out,
                Diagnostic::error(
                    format!("cannot initialize module constant `{name}` from a function value: only named functions can be called here"),
                    e.span,
                )
                .with_note(fix_note(name)),
            );
            false
        }
        _ => {
            own(
            out,
                Diagnostic::error(
                    "module-level constants must be constant expressions or pure calls",
                    e.span,
                )
                .with_note("use literals, struct literals of constants, other module constants, or a call of a named function without effects whose arguments are constants or closures")
                .with_note(fix_note(name)),
            );
            false
        }
    }
}

/// An array literal as a module constant is a table: numbers or booleans that are known when
/// compiling, so that reading an element, the length or iterating reads data stored once
/// (lowering emits it; `velt_vir` `table_read`). Reports what in it is not allowed; false when
/// something was reported.
fn table_ok(cx: &mut Ctx, name: &str, e: &Expr, xs: &[Expr], out: &mut Vec<NotConstant>) -> bool {
    let scalar = match cx.ty.kind(e.ty) {
        TyKind::Array(x) => matches!(
            cx.ty.kind(*x),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
        ),
        _ => false,
    };
    if !scalar {
        own(
            out,
            Diagnostic::error(
                format!(
                    "module constant `{name}` is an array of `{}`: only arrays of numbers or booleans can be module constants",
                    match cx.ty.kind(e.ty) {
                        TyKind::Array(x) => cx.display(*x),
                        _ => cx.display(e.ty),
                    }
                ),
                e.span,
            )
            .with_note("its elements are stored once as read-only data; other elements would be new objects at each use")
            .with_note(fix_note(name)),
        );
        return false;
    }
    if let Some(bad) = xs.iter().find(|x| !table_elem(cx, x, 0)) {
        own(
            out,
            Diagnostic::error(
                format!("an element of module constant `{name}` is not a literal"),
                bad.span,
            )
            .with_note("each element is a number or boolean literal (also negated or with `as`), or a module constant that is one")
            .with_note(fix_note(name)),
        );
        return false;
    }
    true
}

/// Is `e` an element a table can hold: a number or boolean literal, negated or cast, or a
/// module constant that is one? Lowering folds exactly these (`velt_vir` `table_const`).
fn table_elem(cx: &Ctx, e: &Expr, depth: u32) -> bool {
    match &e.kind {
        H::Lit(hir::Lit::Int(_) | hir::Lit::Float(_) | hir::Lit::Bool(_)) => true,
        H::Unary {
            op: hir::UnOp::Neg,
            expr,
        } => matches!(expr.kind, H::Lit(hir::Lit::Int(_) | hir::Lit::Float(_))),
        H::Cast(inner) => table_elem(cx, inner, depth),
        H::Global(d) if depth < 16 => cx
            .global(*d)
            .and_then(|g| g.init.as_ref())
            .is_some_and(|init| table_elem(cx, init, depth + 1)),
        _ => false,
    }
}

fn fix_note(name: &str) -> String {
    format!("compute it in `main` and pass it on, or make `{name}` a function: `function {name}() {{ return ...; }}`")
}

/// A call `f(args)` in an initializer: constant arguments, pure `f`.
fn call_ok(
    cx: &mut Ctx,
    name: &str,
    f: DefId,
    args: &[Expr],
    span: Span,
    out: &mut Vec<NotConstant>,
) -> bool {
    let fname = short_name(cx, f);
    for (i, a) in args.iter().enumerate() {
        if !matches!(a.kind, H::Call { .. }) && !arg_ok(a) {
            own(
            out,
                Diagnostic::error(
                    format!("argument {} of `{fname}` is not constant: module constants take constant expressions, other module constants and closures", i + 1),
                    a.span,
                )
                .with_note(fix_note(name)),
            );
            return false;
        }
        if !init_ok(cx, name, a, out) {
            return false;
        }
    }
    match purity(cx, f) {
        Ok(()) => true,
        Err(imp) => {
            let mut d = Diagnostic::error(
                format!(
                    "`{fname}` cannot initialize module constant `{name}`: it {}",
                    imp.what
                ),
                span,
            )
            .with_label(imp.span, imp.what.clone());
            if imp.via.is_some() {
                let chain = std::iter::once(fname.as_str())
                    .chain(imp.via())
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(" -> ");
                d = d.with_note(format!("through {chain}"));
            }
            out.push(NotConstant {
                fatal: imp.fatal,
                diag: d.with_note("module constants are evaluated at each use, so a call that initializes one must have no effects, no loops or recursion, and must not throw or await")
                    .with_note(fix_note(name)),
            });
            false
        }
    }
}

/// A constant argument: constant expressions, module constants, function references, closures
/// (a module-level closure captures nothing), and nested calls (their purity is `init_ok`'s).
fn arg_ok(e: &Expr) -> bool {
    match &e.kind {
        H::Lit(_) | H::Global(_) | H::FnRef(..) | H::Closure(_) => true,
        H::Call {
            callee: Callee::Def(..),
            args,
        } => args.iter().all(arg_ok),
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => args.iter().all(arg_ok),
        H::Unary { expr, .. }
        | H::Cast(expr)
        | H::WrapSome(expr)
        | H::Upcast(expr)
        | H::Field { base: expr, .. } => arg_ok(expr),
        H::Binary { lhs, rhs, .. } | H::Logical { lhs, rhs, .. } => arg_ok(lhs) && arg_ok(rhs),
        H::If { cond, then, els } => arg_ok(cond) && arg_ok(then) && arg_ok(els),
        H::AdtLit { fields: xs, .. } | H::Variant { args: xs, .. } | H::Tuple(xs) => {
            xs.iter().all(arg_ok)
        }
        _ => false,
    }
}

/// The name of a function as written (without its module path).
fn short_name(cx: &Ctx, f: DefId) -> String {
    let n = &cx.fn_info(f).name;
    n.rsplit("::").next().unwrap_or(n).to_string()
}

/// Is `f` pure (memoized)? Its body is checked first if it isn't yet.
pub(crate) fn purity(cx: &mut Ctx, f: DefId) -> Result<(), Impure> {
    match cx.pure_fns.get(&f) {
        Some(Some(r)) => return r.clone(),
        Some(None) => {
            return Err(Impure {
                what: "calls itself".into(),
                span: cx.fn_info(f).name_span,
                via: None,
                fatal: false,
            })
        }
        None => {}
    }
    cx.pure_fns.insert(f, None);
    let r = decide(cx, f);
    cx.pure_fns.insert(f, Some(r.clone()));
    r
}

fn decide(cx: &mut Ctx, f: DefId) -> Result<(), Impure> {
    let info = cx.fn_info(f);
    let at = |what: &str, span| {
        Err(Impure {
            what: what.into(),
            span,
            via: None,
            fatal: false,
        })
    };
    let fatal = |what: &str, span| {
        Err(Impure {
            what: what.into(),
            span,
            via: None,
            fatal: true,
        })
    };
    let name_span = info.name_span;
    // `Symbol.for(key)` gives the same symbol for a key at every call, so a constant it
    // initializes is the same at each use (std's registry, std/lang/symbol/registry.velt, whose
    // map and lock are not the constant's).
    if info.kind != FnKind::Extern
        && info.name.rsplit([':', '.']).next() == Some("registeredSymbol")
        && cx.modules[info.module].path == velt_common::std_module!(lang_symbol_registry)
    {
        return Ok(());
    }
    match super::pure_hooks::of_hook(cx, f) {
        Some(true) => return Ok(()),
        Some(false) => return at("calls a std hook that may have effects", name_span),
        None => {}
    }
    if info.kind == FnKind::Extern {
        return at(
            "calls an external function, which may have effects",
            name_span,
        );
    }
    if info.is_async || info.is_async_gen {
        return fatal("is async", name_span);
    }
    if info.is_generator {
        return at("is a generator", name_span);
    }
    if info.state == BodyState::InProgress {
        return at("depends on the constant it initializes", name_span);
    }
    super::driver::ensure_body(cx, f);
    let info = cx.fn_info(f);
    for s in &info.throw_srcs {
        match s {
            ThrowSrc::Direct(t, span) if *t != cx.ty.never => return at("may throw", *span),
            // A call through `any` throws `any` in a program whose calls through `any` throw.
            ThrowSrc::AnyCall(span) if cx.any_calls_flagged() => return at("may throw", *span),
            ThrowSrc::Slot { span, .. } => return at("calls an interface method", *span),
            _ => {}
        }
    }
    let Some(hir::Def::Fn(def)) = cx.defs[f.0 as usize].as_ref() else {
        return Ok(());
    };
    let mut body = def.body.block.clone();
    let locals = def.body.locals.clone();
    let mut walk = Walk {
        found: None,
        calls: vec![],
        closures: vec![],
        globals: vec![],
    };
    visit::block(&mut body, &mut walk);
    if let Some(imp) = walk.found {
        return Err(imp);
    }
    // Module state (a module-level `let`, a kept constant) may change while the program runs;
    // Node evaluated the initializer once, before it did.
    let changing = walk
        .globals
        .iter()
        .find(|(g, _)| crate::kept_consts::changes(cx, *g));
    if let Some(&(_, span)) = changing {
        return at("reads module state that the program changes", span);
    }
    for (c, span) in walk.closures {
        if let Some(what) = kept_state(cx, c, &locals) {
            return at(&what, span);
        }
    }
    for (g, span) in walk.calls {
        if let Err(mut imp) = purity(cx, g) {
            // A reason about the callee as a whole points at the call.
            if imp.via.is_none() && imp.span == cx.fn_info(g).name_span {
                imp.span = span;
            }
            if g != f && cx.fn_info(g).kind != FnKind::Extern {
                let rest = imp.via.take();
                imp.via = Some(Arc::new(Via {
                    name: short_name(cx, g),
                    rest,
                }));
            }
            return Err(imp);
        }
    }
    Ok(())
}

/// A closure created while the initializer runs is kept in the constant, and Node keeps one
/// closure for the whole program: one that captures a variable it or its creator assigns, or an
/// object, would keep state that a new closure at each use loses.
fn kept_state(cx: &Ctx, c: DefId, locals: &[hir::LocalDef]) -> Option<String> {
    let Some(hir::Def::Fn(def)) = cx.defs[c.0 as usize].as_ref() else {
        return None;
    };
    for cap in &def.captures {
        let outer = locals.get(cap.outer.0 as usize)?;
        let inner_mut = def
            .body
            .locals
            .get(cap.inner.0 as usize)
            .is_some_and(|l| l.mutable || l.boxed);
        if outer.mutable || outer.boxed || inner_mut || reference_part(cx, outer.ty, 0).is_some() {
            return Some(format!(
                "returns a closure that keeps mutable state (`{}`)",
                outer.name
            ));
        }
    }
    None
}

/// The first effect found in a body, the named functions it calls, the closures it creates and
/// the module constants and `let`s it reads.
struct Walk {
    found: Option<Impure>,
    calls: Vec<(DefId, Span)>,
    closures: Vec<(DefId, Span)>,
    globals: Vec<(DefId, Span)>,
}

impl Walk {
    fn set(&mut self, what: &str, span: Span) {
        self.set_as(what, span, false);
    }

    fn set_as(&mut self, what: &str, span: Span, fatal: bool) {
        if self.found.is_none() {
            self.found = Some(Impure {
                what: what.into(),
                span,
                via: None,
                fatal,
            });
        }
    }
}

impl VisitMut for Walk {
    fn stmt(&mut self, s: &mut hir::Stmt) {
        if matches!(s.kind, S::While { .. } | S::ForOf { .. }) {
            self.set("has a loop", s.span);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            H::Call { callee, .. } => match callee {
                Callee::Def(g, _) => self.calls.push((*g, e.span)),
                Callee::Indirect(_) => self.set("calls a function value", e.span),
                Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                    self.set("calls a method chosen at run time", e.span)
                }
                Callee::Intrinsic(i) => {
                    if let Some(what) = effect_of(*i) {
                        self.set(&what, e.span);
                    }
                }
            },
            H::Closure(c) => self.closures.push((*c, e.span)),
            H::Global(g) => self.globals.push((*g, e.span)),
            H::Await(_) => self.set_as("awaits", e.span, true),
            H::Throw(_) => self.set("may throw", e.span),
            _ => {}
        }
    }
}

/// What an intrinsic does that a module constant's initializer may not (`None`: allowed).
fn effect_of(i: Intrinsic) -> Option<String> {
    use Intrinsic as I;
    let name = match i {
        I::Print => "console.log",
        I::PrintErr => "console.error",
        I::Exit => "process.exit",
        I::DateNow => "Date.now",
        I::PerfNow => "performance.now",
        I::SharedNew | I::SharedAdd | I::SharedGet | I::SharedSet | I::SharedRead => "shared",
        I::MutexNew | I::MutexWith => "Mutex",
        I::RwLockNew | I::LockRead => "RwLock",
        I::Spawn | I::SpawnHandled => "spawn",
        I::ToString
        | I::StrConcat
        | I::StrLen
        | I::StrByteLen
        | I::StrWord0
        | I::StrWord1
        | I::StrWord2
        | I::StrDataAddress
        | I::StrAt
        | I::StrCharCodeAt
        | I::StrByteAt
        | I::StrAsciiWords
        | I::StrBorrowedWords
        | I::StrFromWords
        | I::StrbufPushAsciiWords
        | I::StrbufPushAsciiWord
        | I::StrStoreWords
        | I::StrLoadU8x16
        | I::StrLoadPartialU8x16
        | I::Panic
        | I::ArrayWithCapacity
        | I::ArrayZeroed
        | I::ArrayLen
        | I::SpreadLen
        | I::MayBeUndefined
        | I::ArrayPush
        | I::ArrayPop
        | I::ArraySwap
        | I::ArrayRemove
        | I::ArrayTruncate
        | I::Hash
        | I::KeyEq
        | I::KeyOf
        | I::IncludesEq
        | I::Same
        | I::SameValue
        | I::Clone
        | I::Share
        | I::FieldAbsent
        | I::FieldPresent
        | I::SpreadObject
        | I::SpreadParam
        | I::KeyRead
        | I::KeyWrite
        | I::NeedsTransfer
        | I::NeedsDrop
        | I::ModuleStateUsed
        | I::MayAlias
        | I::HoldsNull
        | I::IsExactClass
        | I::NullAs
        | I::Truthy
        | I::IsNull
        | I::IsNullish
        | I::LooseEq
        | I::MayHoldPrimitive
        | I::AnyMethodCalled
        | I::NoteStdUse
        | I::StdUsed
        | I::HoldsDynamic
        | I::HoldsDynamicOrClass
        | I::FnCapturesNothing
        | I::FnLength
        | I::FnName
        | I::Sqrt
        | I::Floor
        | I::Ceil
        | I::Round
        | I::Trunc
        | I::FAbs
        | I::SourceLocation
        | I::SymbolStatic
        | I::SymbolRegistry
        | I::SymbolAddress
        | I::SymbolAt
        | I::TemplateToString => return None,
        _ => return Some("uses an operation with effects".into()),
    };
    Some(format!("calls `{name}`, which has effects"))
}

/// The part of `t` that is a reference (an object that would be new at each use), if any.
fn reference_part(cx: &Ctx, t: TyId, depth: u32) -> Option<&'static str> {
    if depth > 16 {
        return None;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Array(_) => Some("an array"),
        TyKind::Map(..) => Some("a map"),
        TyKind::Shared(_) => Some("a shared value"),
        TyKind::Promise(..) => Some("a promise"),
        TyKind::Dyn(..) => Some("an interface"),
        TyKind::Option(x, _) => reference_part(cx, x, depth + 1),
        TyKind::Tuple(xs) => xs.iter().find_map(|x| reference_part(cx, *x, depth + 1)),
        TyKind::Adt(d, args) => {
            if let Some(a) = cx.adt(d) {
                if a.kind == AdtKind::Class {
                    return Some("a class");
                }
                let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                return fields
                    .iter()
                    .chain(args.iter())
                    .find_map(|x| reference_part(cx, *x, depth + 1));
            }
            let e = cx.enum_info(d)?;
            let payloads: Vec<TyId> = e.variants.iter().flat_map(|v| v.payload.clone()).collect();
            payloads
                .iter()
                .chain(args.iter())
                .find_map(|x| reference_part(cx, *x, depth + 1))
        }
        _ => None,
    }
}

/// Can a change through one reference to a value of `t` show through another (an array, a map,
/// an object or class instance, in part)? A copy of such a value would be told from the
/// original; a function, a string or a number would not.
pub(crate) fn mutable_identity(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => false,
        TyKind::Option(x, _) => mutable_identity(cx, *x),
        TyKind::Tuple(xs) => xs.iter().any(|x| mutable_identity(cx, *x)),
        _ => identity_compared(cx, t, 0),
    }
}

/// Does `===` compare values of `t` by identity (in part)?
fn identity_compared(cx: &Ctx, t: TyId, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Array(_) | TyKind::Map(..) => true,
        TyKind::Dyn(..) | TyKind::Shared(_) | TyKind::Promise(..) => true,
        TyKind::Adt(d, _) => cx.adt(d).is_some(),
        TyKind::Option(x, _) => identity_compared(cx, x, depth + 1),
        TyKind::Tuple(xs) => xs.iter().any(|x| identity_compared(cx, *x, depth + 1)),
        _ => false,
    }
}

/// `===`, `!==` or `Object.is` with an operand that is a module constant, or a part of one,
/// compared by identity: the constant is kept in the module state (`crate::kept_consts::keep`),
/// or, where it can't be, is a new value at each use, so the comparison would always be false.
pub(crate) fn check_identity(cx: &mut Ctx, operands: [&Expr; 2]) {
    for e in operands {
        let mut x = e;
        while let H::Upcast(i) | H::WrapSome(i) | H::Cast(i) = &x.kind {
            x = i;
        }
        // A part of a constant (`K.inner === x`) is a part of the one object Node evaluates.
        let part = matches!(x.kind, H::Field { .. });
        let H::Global(d) = crate::body::places::root_expr(x).kind else {
            continue;
        };
        let Some(g) = cx.global(d) else { continue };
        let fresh = g
            .init
            .as_ref()
            .is_some_and(|i| !matches!(i.kind, H::Lit(_) | H::FnRef(..)));
        if !fresh || g.stored || !identity_compared(cx, x.ty, 0) {
            continue;
        }
        let name = g.name.clone();
        // The one object Node evaluates once, kept in the module state.
        if crate::kept_consts::keep(cx, d) {
            continue;
        }
        cx.error(
            Diagnostic::error(
                format!("`{name}` is evaluated at each use, so comparing it by identity is always false"),
                x.span,
            )
            .with_note("module constants are not stored: each use of one computes a new value")
            .with_note(match (part, cx.global(d).is_some_and(|g| matches!(cx.ty.kind(g.ty), TyKind::Array(_)))) {
                (true, _) => "compare a field that identifies it".to_string(),
                (false, true) => format!("compare the elements, or copy it once (`const c = {name}.slice();`) and compare that copy"),
                (false, false) => format!("copy it into a local first (`const c = {name};`) and compare that, or compare a field that identifies it"),
            }),
        );
        return;
    }
}

//! Leases of a `PinnedBuffer<T>` (velt/ffi, #2187 step 6, docs/internals/design/c-ffi.md
//! "Buffers C keeps"): what lets the compiler check, without any run-time cost, that Velt code
//! doesn't touch a buffer while C may be reading or writing it.
//!
//! - `buf.lend()` / `buf.lendReadonly()` borrow `buf` (a mutable or a shared borrow) for as long
//!   as the lease lives: passed straight to a call, for that call; bound to a `const`, until the
//!   variable's last use (to the end of a loop the variable is declared outside of and used in).
//!   A use of `buf` meanwhile is an error; a shared borrow allows other `lendReadonly()`s.
//! - A lease from `lend()` lives only for calls: it may be passed to calls and bound to a
//!   `const`, and its variable (or a parameter of type `Lease<T>` / `ReadonlyLease<T>`) only
//!   passed to calls. Returning one, storing it or capturing it is an error (`lendOwned` keeps
//!   one past the function).
//! - `lendOwned(buf)` takes the buffer: a use of `buf` after it, until `buf` is assigned again, is
//!   an error. (A use through another reference stops the program instead: std's run-time check.)
//!
//! What a place is, is read from the expressions as written (a variable, or fields of one), so a
//! second name for the same buffer is not followed: the run-time checks of owned leases and the
//! `SAFETY` comment of the `unsafe` block that lends cover those.
//!
//! The pass runs only when the program has `PinnedBuffer` (its std module is loaded), so it
//! costs nothing elsewhere.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, Expr, ExprKind as E, FnDef, LocalDef, LocalId, Stmt, StmtKind as S, TyId,
    TyKind,
};
use crate::visit_ref::{self, Visit};

const PINNED_BUFFER: &str = velt_common::std_item!(ffi_pinned_buffer, "PinnedBuffer");
const LEASE: &str = velt_common::std_item!(ffi_lease, "Lease");
const READONLY_LEASE: &str = velt_common::std_item!(ffi_readonly_lease, "ReadonlyLease");

/// What a call lends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lend {
    /// `buf.lend()`.
    Mut,
    /// `buf.lendReadonly()`.
    Readonly,
    /// `lendOwned(buf)`.
    Owned,
    /// `owned.lease` of an `OwnedLease`: borrows `owned`, so its `end()` waits for the lease.
    Held,
}

impl Lend {
    /// A shared borrow: other leases of the same kind may live at the same time.
    fn shared(self) -> bool {
        matches!(self, Lend::Readonly | Lend::Held)
    }
}

/// A place as written: a variable and the fields read from it.
type Path = (LocalId, Vec<u32>);

/// Checks every function of the unit that uses a `PinnedBuffer`'s leases.
pub(crate) fn check_leases(cx: &mut Ctx) {
    if cx.std_def(PINNED_BUFFER).is_none() {
        return;
    }
    let Some(modules) = Modules::of(cx) else {
        return;
    };
    let mut errors = vec![];
    for d in cx.unit_fns() {
        if cx.modules[cx.fn_info(d).module].is_std {
            continue;
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            check_fn(cx, &modules, f, &mut errors);
        }
    }
    for e in errors {
        cx.error(e);
    }
}

/// The std modules that declare the lending functions.
struct Modules {
    buffer: usize,
    owned: usize,
}

impl Modules {
    fn of(cx: &Ctx) -> Option<Modules> {
        let module = |item: &str| {
            let (m, _) = item.rsplit_once("::")?;
            crate::collect::exports::std_module(cx, m)
        };
        Some(Modules {
            buffer: module(PINNED_BUFFER)?,
            owned: module(velt_common::std_item!(ffi_owned_lease, "lendOwned"))
                .unwrap_or(usize::MAX),
        })
    }

    /// What call `e` lends, and the buffer it lends.
    fn lend<'e>(&self, cx: &Ctx, e: &'e Expr) -> Option<(Lend, &'e Expr)> {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &strip(e).kind
        else {
            return None;
        };
        let info = cx.try_fn(*d)?;
        let name = info.name.rsplit("::").next()?;
        let lend = match (info.module, name) {
            (m, "PinnedBuffer.lend") if m == self.buffer => Lend::Mut,
            (m, "PinnedBuffer.lendReadonly") if m == self.buffer => Lend::Readonly,
            (m, "lendOwned") if m == self.owned => Lend::Owned,
            (m, "OwnedLease.lease" | "OwnedLease.get lease") if m == self.owned => Lend::Held,
            _ => return None,
        };
        Some((lend, args.first()?))
    }
}

/// `e` without the blocks around it that only give its value (`unsafe { buf.lend() }`).
fn strip(mut e: &Expr) -> &Expr {
    while let E::Block(Block {
        stmts,
        value: Some(v),
        ..
    }) = &e.kind
    {
        if !stmts.is_empty() {
            break;
        }
        e = v;
    }
    e
}

/// The place `e` is, if it is a variable or fields of one.
fn path(e: &Expr) -> Option<Path> {
    match &e.kind {
        E::Local(l, _) => Some((*l, vec![])),
        E::Field { base, index, .. } => {
            let (l, mut fields) = path(base)?;
            fields.push(*index);
            Some((l, fields))
        }
        E::UnwrapSome(base, _) => path(base),
        _ => None,
    }
}

/// Does a use of place `used` reach place `lent`: the same place, a part of it, or a place
/// holding it?
fn overlaps(used: &Path, lent: &Path) -> bool {
    let n = used.1.len().min(lent.1.len());
    used.0 == lent.0 && used.1[..n] == lent.1[..n]
}

/// Is `s` inside `within` from `lo` to `hi` (of `within`'s file)?
fn within(s: Span, of: Span, lo: u32, hi: u32) -> bool {
    s.file == of.file && s.lo >= lo && s.hi <= hi
}

/// A place read in the function.
struct Use {
    path: Path,
    /// The place as written.
    shown: String,
    span: Span,
    /// The buffer of a `lendReadonly()`, which a shared borrow allows.
    readonly_lend: bool,
    /// The place an assignment writes.
    assigned: bool,
}

/// A lend in the function.
struct Lent {
    lend: Lend,
    /// The buffer (the owned lease, for `Held`) as a place; none for a temporary.
    buffer: Option<Path>,
    /// The buffer as written (`buf`, `this.#logits`).
    shown: String,
    buffer_span: Span,
    at: Span,
    /// The lend is an argument of the call of this span.
    arg_of: Option<Span>,
    /// The lease is bound to this variable.
    bound: Option<LocalId>,
}

/// What a walk of one function gathers.
#[derive(Default)]
struct Walk {
    uses: Vec<Use>,
    lends: Vec<Lent>,
    /// Uses of variables (span, variable, passed straight to a call).
    locals: Vec<(Span, LocalId, bool)>,
    /// Closures made: the variables they capture.
    closures: Vec<(Span, Vec<LocalId>)>,
    loops: Vec<Span>,
    /// The expressions (by address) that are a part of a place recorded already, a call's
    /// argument, a `const`'s initializer, the buffer of a `lendReadonly()`, an assigned place.
    inner: FxHashSet<usize>,
    args: FxHashSet<usize>,
    inits: FxHashMap<usize, LocalId>,
    readonly_lends: FxHashSet<usize>,
    assigned: FxHashSet<usize>,
    /// Lends that are neither an argument nor a `const`'s initializer.
    escaping: Vec<Span>,
    /// Calls by span, for lends that are their arguments.
    call_of_arg: FxHashMap<usize, Span>,
}

fn addr(e: &Expr) -> usize {
    e as *const Expr as usize
}

struct Walker<'a, 'c, 'm> {
    cx: &'c Ctx<'m>,
    modules: &'a Modules,
    locals: &'a [LocalDef],
    w: Walk,
}

impl Visit for Walker<'_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                self.w.inits.insert(addr(strip(init)), *local);
            }
            S::While { .. } | S::ForOf { .. } => self.w.loops.push(s.span),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        let a = addr(e);
        let inner = self.w.inner.contains(&a);
        if let E::Field { base, .. } | E::UnwrapSome(base, _) = &e.kind {
            if inner || path(e).is_some() {
                self.w.inner.insert(addr(base));
            }
        }
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            self.w.assigned.insert(addr(place));
        }
        if !inner {
            if let Some(p) = path(e) {
                self.w.uses.push(Use {
                    path: p,
                    shown: super::validate::place_text(self.cx, self.locals, e),
                    span: e.span,
                    readonly_lend: self.w.readonly_lends.contains(&a),
                    assigned: self.w.assigned.contains(&a),
                });
            }
        }
        match &e.kind {
            E::Local(l, _) => {
                let passed = self.w.args.contains(&a);
                self.w.locals.push((e.span, *l, passed));
            }
            E::Call { callee, args } => {
                for (k, arg) in args.iter().enumerate() {
                    if takes_lease(self.cx, callee, k) {
                        self.w.args.insert(addr(strip(arg)));
                        self.w.args.insert(addr(arg));
                    }
                    self.w.call_of_arg.insert(addr(strip(arg)), e.span);
                }
            }
            E::Closure(def) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[def.0 as usize] {
                    let captured = f.captures.iter().map(|c| c.outer).collect();
                    self.w.closures.push((e.span, captured));
                }
            }
            _ => {}
        }
        if let Some((lend, buffer)) = self.modules.lend(self.cx, e) {
            if lend.shared() {
                self.w.readonly_lends.insert(addr(buffer));
            }
            let arg_of = self.w.call_of_arg.get(&a).copied();
            let bound = self.w.inits.get(&a).copied();
            let passed = self.w.args.contains(&a);
            if lend != Lend::Owned && !passed && bound.is_none() {
                self.w.escaping.push(e.span);
            }
            self.w.lends.push(Lent {
                lend,
                buffer: path(buffer),
                shown: super::validate::place_text(self.cx, self.locals, buffer),
                buffer_span: buffer.span,
                at: e.span,
                arg_of,
                bound,
            });
        }
    }
}

/// May argument `k` of a call of `callee` be a lease? A C function's, or a parameter typed
/// `Lease<T>` / `ReadonlyLease<T>` of a Velt function that is neither async nor a generator: its
/// body is checked as this one is, and it returns before the call does. Not a generic parameter,
/// a function value's or a dynamically dispatched method's, which could keep it.
fn takes_lease(cx: &Ctx, callee: &Callee, k: usize) -> bool {
    let Callee::Def(d, _) = callee else {
        return false;
    };
    // A declared function's is built after the checks: its signature says whether it is C's.
    if cx.try_fn(*d).is_some_and(|f| f.c.is_some()) {
        return true;
    }
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => {
            !f.is_async && !f.is_generator && f.params.get(k).is_some_and(|p| is_lease(cx, p.ty))
        }
        _ => false,
    }
}

/// Is `t` a lease type (`Lease<T>`, `ReadonlyLease<T>`)?
fn is_lease(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx
            .adt(*d)
            .is_some_and(|a| a.qual_name == LEASE || a.qual_name == READONLY_LEASE),
        _ => false,
    }
}

fn check_fn(cx: &Ctx, modules: &Modules, f: &FnDef, errors: &mut Vec<Diagnostic>) {
    // Most functions lend nothing: one look at their calls, without the walk's tables.
    let mut any = f.params.iter().any(|p| is_lease(cx, p.ty));
    if !any {
        visit_ref::exprs(&f.body.block, &mut |e| {
            any = any || modules.lend(cx, e).is_some();
        });
    }
    if !any {
        return;
    }
    let mut v = Walker {
        cx,
        modules,
        locals: &f.body.locals,
        w: Walk::default(),
    };
    visit_ref::block(&f.body.block, &mut v);
    let w = v.w;
    let name = |l: LocalId| f.body.locals[l.0 as usize].name.clone();
    for at in &w.escaping {
        errors.push(escaping(*at, "a lease"));
    }
    // The variables holding a lease: passed to calls only.
    let mut lease_vars: Vec<LocalId> = (w.lends.iter())
        .filter(|l| l.lend != Lend::Owned)
        .filter_map(|l| l.bound)
        .collect();
    lease_vars.extend(
        f.params
            .iter()
            .filter(|p| is_lease(cx, p.ty))
            .map(|p| p.local),
    );
    for &(span, l, passed) in &w.locals {
        if lease_vars.contains(&l) && !passed {
            errors.push(escaping(span, &format!("`{}` holds a lease: it", name(l))));
        }
    }
    for (span, captured) in &w.closures {
        if let Some(l) = captured.iter().find(|l| lease_vars.contains(l)) {
            errors.push(escaping(
                *span,
                &format!("`{}` holds a lease: it", name(*l)),
            ));
        }
    }
    for lent in &w.lends {
        let buffer = &lent.shown;
        let Some(place) = &lent.buffer else {
            // A temporary buffer lives to the end of its statement: a lease bound to a `const`
            // would outlive it.
            if lent.bound.is_some() && lent.lend != Lend::Owned {
                errors.push(temporary(lent));
            }
            continue;
        };
        match (lent.lend, lent.bound, lent.arg_of) {
            (Lend::Owned, ..) => owned(&w, lent, place, buffer, errors),
            (_, Some(var), _) => {
                // From the lend to the variable's last use, and to the end of a loop that use is
                // in and the variable is declared outside of.
                let Some(last) = (w.locals.iter())
                    .filter(|(s, l, _)| *l == var && s.lo >= lent.at.hi)
                    .map(|(s, ..)| *s)
                    .max_by_key(|s| s.hi)
                else {
                    continue;
                };
                let hi = (w.loops.iter())
                    .filter(|lp| {
                        within(last, **lp, lp.lo, lp.hi) && !within(lent.at, **lp, lp.lo, lp.hi)
                    })
                    .map(|lp| lp.hi)
                    .max()
                    .unwrap_or(last.hi);
                let lease = name(var);
                for (u, holder) in borrowed_uses(&w, lent, place, lent.at.hi, hi) {
                    let what = match holder {
                        Some(h) => format!("`{h}` holds `{buffer}`, which is lent to native code until `{lease}` ends; it can't be used here"),
                        None => format!("`{buffer}` is lent to native code until `{lease}` ends; it can't be read here"),
                    };
                    errors.push(
                        Diagnostic::error(what, u)
                            .with_label(last, format!("`{lease}` ends here"))
                            .with_note(note(lent.lend)),
                    );
                }
                for (span, captured) in &w.closures {
                    if within(*span, lent.at, lent.at.hi, hi) && captured.contains(&place.0) {
                        errors.push(
                            Diagnostic::error(
                                format!("`{buffer}` is lent to native code until `{lease}` ends; a closure can't capture it here"),
                                *span,
                            )
                            .with_label(last, format!("`{lease}` ends here")),
                        );
                    }
                }
            }
            (_, None, Some(call)) => {
                for (u, holder) in borrowed_uses(&w, lent, place, call.lo, call.hi) {
                    let what = match holder {
                        Some(h) => format!("`{h}` holds `{buffer}`, which is lent to native code for this call; it can't be used here"),
                        None => format!("`{buffer}` is lent to native code for this call; it can't be read here"),
                    };
                    errors.push(
                        Diagnostic::error(what, u)
                            .with_label(lent.at, "lent here")
                            .with_note(note(lent.lend)),
                    );
                }
            }
            _ => {}
        }
    }
}

/// The uses of `lent`'s buffer between `lo` and `hi` its borrow forbids, each with what it
/// names when that is a place holding the buffer (`this` of `this.#logits`).
fn borrowed_uses<'w>(
    w: &'w Walk,
    lent: &'w Lent,
    place: &'w Path,
    lo: u32,
    hi: u32,
) -> impl Iterator<Item = (Span, Option<&'w str>)> + 'w {
    (w.uses.iter())
        .filter(move |u| u.span != lent.buffer_span && within(u.span, lent.at, lo, hi))
        .filter(move |u| overlaps(&u.path, place))
        .filter(move |u| !(lent.lend.shared() && u.readonly_lend && &u.path == place))
        .map(move |u| {
            let holder = (u.path.1.len() < place.1.len()).then_some(u.shown.as_str());
            (u.span, holder)
        })
}

fn note(lend: Lend) -> &'static str {
    match lend {
        Lend::Held => "C may use the elements while the lease lives: `end()` gives the buffer back, so it waits for the lease's last use",
        Lend::Readonly => "C reads the elements while the lease lives; only other `lendReadonly()` leases of the buffer may be made meanwhile",
        _ => "C may read and write the elements while the lease lives: use the buffer after the lease's last use",
    }
}

/// `lendOwned(buf)`: the uses of `buf` after it, until `buf` is assigned again.
fn owned(w: &Walk, lent: &Lent, place: &Path, buffer: &str, errors: &mut Vec<Diagnostic>) {
    let after = lent.at.hi;
    let until = (w.uses.iter())
        .filter(|u| u.assigned && &u.path == place && u.span.lo >= after)
        .map(|u| u.span.lo)
        .min()
        .unwrap_or(u32::MAX);
    for u in &w.uses {
        if u.assigned
            || u.span.file != lent.at.file
            || u.span.lo < after
            || u.span.hi > until
            // The buffer or a part of it; what holds it may still be used (`this` of
            // `this.#buf`): the buffer was taken from it.
            || u.path.0 != place.0
            || !u.path.1.starts_with(&place.1)
        {
            continue;
        }
        errors.push(
            Diagnostic::error(
                format!("`{buffer}` was lent to native code by `lendOwned`; it can't be used after"),
                u.span,
            )
            .with_label(lent.at, "lent here")
            .with_note("the lease took the buffer: use the buffer its `end()` gives back (`buf = lease.end()`)"),
        );
    }
}

/// A lease of a temporary buffer bound to a `const`.
fn temporary(lent: &Lent) -> Diagnostic {
    Diagnostic::error(
        "this lease would outlive its buffer, which is dropped at the end of the statement",
        lent.at,
    )
    .with_note("keep the buffer in a variable or a field and lend that, or pass the lease straight to the C function")
}

fn escaping(at: Span, what: &str) -> Diagnostic {
    Diagnostic::error(
        format!("{what} can only be passed to C functions"),
        at,
    )
    .with_note("a lease borrows its buffer for the calls it is passed to: bind it to a `const` and pass it to C functions, or to a Velt function (neither async nor a generator) whose parameter is a `Lease<T>` or `ReadonlyLease<T>`; `lendOwned(buf)` lends a buffer past the function")
}

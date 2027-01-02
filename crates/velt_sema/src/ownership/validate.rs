//! After ownership inference: every move must come out of something owned. Reports moves out
//! of array elements, class-instance fields, borrowed parameters / `this`, `for...of` elements
//! and captured variables (each with a `.clone()` hint), and functions used as values whose
//! parameters are owned (a function value's ABI borrows).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::body::places::place_root;
use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId, PassMode, Pat,
    PatKind, UseMode,
};
use crate::visit;
use crate::visit_ref;

use super::soft;

pub(crate) fn validate_moves(cx: &mut Ctx) {
    let fns: Vec<DefId> = cx.unit_fns();
    for d in fns {
        let Some(f) = cx.defs.lend(d) else {
            continue;
        };
        let mut errors = vec![];
        // The places to share, by their turn in the walk: the body is changed after it, and only then
        // is it one of its own where copies of the table share it.
        let mut shares = vec![];
        let mut copied_captures = vec![];
        let kinds = cx.fn_info(d).local_kinds.clone();
        let fixed = cx.has_fixed_modes(d);
        let keeps_fn_params = cx.fn_info(d).keeps_fn_params;
        let soft: FxHashSet<Span> = cx.fn_info(d).soft_moves.iter().copied().collect();
        let shared = match super::creates_no_closure(cx, d) {
            true => FxHashMap::default(),
            false => shared_captures_in(cx, &f.body.block),
        };
        keep_moved_constants(cx, &f.body.block, &soft);
        let borrowed = borrowed_names(&f.body.block);
        let copy: Vec<bool> = f.body.locals.iter().map(|l| cx.is_copy(l.ty)).collect();
        let v = Validator {
            cx,
            d,
            f: &f,
            kinds: &kinds,
            copy: &copy,
            fixed,
            keeps_fn_params,
            shared: &shared,
            borrowed: &borrowed,
        };
        let mut turn = 0;
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            let at = turn;
            turn += 1;
            if soft.contains(&e.span) && soft::is_moved_place(e) {
                // A `using` variable keeps its value until the end of its block (except for its
                // `await using` cleanup call, which carries the declared name's span), also when
                // it is read narrowed or downcast (`if (m) { const { a } = m; return a; }`).
                if let Some(l) = super::shares::whole_local(e) {
                    let using = kinds.get(l.0 as usize) == Some(&LocalKind::Using);
                    if using && e.span != f.body.locals[l.0 as usize].span {
                        return shares.push(at);
                    }
                }
                let mut invalid = vec![];
                v.check(e, &mut invalid);
                // A string taken out of a value a name refers to (`const { o = "" } = xs[0]`).
                let refers = place_root(e).is_some_and(|l| borrowed.contains(&l));
                if !invalid.is_empty() || refers {
                    match super::fn_values::borrowed_fn_copy(
                        v.cx,
                        d,
                        v.f,
                        v.kinds,
                        v.keeps_fn_params,
                        e,
                    ) {
                        Some(err) => errors.push(err),
                        // Anything else is shared, a capture of an async closure that may
                        // run on another thread too: each call's state owns a copy of what the
                        // closure captured (velt_vir async_fn/ctor.rs), so two reads of a
                        // capture in one call are one object, as in JS (#1504).
                        None => shares.push(at),
                    }
                    return;
                }
            }
            if let (E::Closure(c), true) = (&e.kind, soft.contains(&e.span)) {
                let pinned = v.shared_captures_pinned(*c);
                if !pinned.is_empty() {
                    copied_captures.push((*c, pinned));
                }
            }
            v.check(e, &mut errors)
        });
        cx.diags.extend(errors);
        cx.defs.give(d, f);
        share_places(cx, d, &shares);
        for (c, pinned) in copied_captures {
            super::shares::share_captures(cx, c, &pinned);
        }
    }
}

/// Makes shares of the places of function `d` whose turns in a walk of its body are `shares`, in order.
fn share_places(cx: &mut Ctx, d: DefId, shares: &[usize]) {
    if shares.is_empty() {
        return;
    }
    let Some(Def::Fn(f)) = &mut cx.defs[d.0 as usize] else {
        return;
    };
    let (mut turn, mut shared) = (0, false);
    visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| {
        // The place itself, now inside its share: it had its turn.
        if std::mem::take(&mut shared) {
            return;
        }
        if shares.binary_search(&turn).is_ok() {
            soft::make_share(e);
            shared = true;
        }
        turn += 1;
    });
}

/// A part moved out of a module constant (`return K.inner`, `const a = K.inner`): the constant is
/// the one object the module state keeps (`crate::kept_consts::keep`), and lowering shares the
/// part from it, as Node refers to it. A soft move shares a part of a new evaluation of the
/// constant otherwise, which only shows for a part with identity (an object, an array).
fn keep_moved_constants(cx: &mut Ctx, b: &crate::hir::Block, soft: &FxHashSet<Span>) {
    let mut roots = vec![];
    visit_ref::exprs(b, &mut |e: &Expr| {
        if soft.contains(&e.span) && !crate::body::pure_init::mutable_identity(cx, e.ty) {
            return;
        }
        let (E::Field {
            base,
            mode: UseMode::Move,
            ..
        }
        | E::UnwrapSome(base, UseMode::Move)
        | E::UnwrapVariant {
            expr: base,
            mode: UseMode::Move,
            ..
        }) = &e.kind
        else {
            return;
        };
        let mut cur: &Expr = base;
        loop {
            match &cur.kind {
                E::Field { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base) => cur = base,
                E::Global(d) => return roots.push(*d),
                _ => return,
            }
        }
    });
    for d in roots {
        crate::kept_consts::keep(cx, d);
    }
}

/// The shared captures (`super::shares::shared_captures`) of every closure created in `b`.
fn shared_captures_in(cx: &mut Ctx, b: &crate::hir::Block) -> FxHashMap<DefId, Vec<LocalId>> {
    let mut closures = vec![];
    visit_ref::exprs(b, &mut |e: &Expr| {
        if let E::Closure(c) = e.kind {
            closures.push(c);
        }
    });
    closures
        .into_iter()
        .map(|c| (c, super::shares::shared_captures(cx, c)))
        .collect()
}

/// The names a pattern in `b` still binds by reference into the value taken apart: a string a
/// closure captures, or one taken out of the name's own parts, leaves its binding so
/// (`super::infer`, `moved_roots`).
fn borrowed_names(b: &crate::hir::Block) -> FxHashSet<LocalId> {
    struct Names(FxHashSet<LocalId>);
    impl crate::visit_ref::Visit for Names {
        fn pat(&mut self, p: &Pat) {
            if let PatKind::Binding(l, UseMode::Borrow | UseMode::BorrowMut) = p.kind {
                self.0.insert(l);
            }
        }
    }
    let mut v = Names(FxHashSet::default());
    crate::visit_ref::block(b, &mut v);
    v.0
}

struct Validator<'a, 'c, 'm> {
    cx: &'c Ctx<'m>,
    d: DefId,
    f: &'a FnDef,
    kinds: &'a [LocalKind],
    /// Shared captures per closure created in the body.
    shared: &'a FxHashMap<DefId, Vec<LocalId>>,
    /// The names bound by reference ([`borrowed_names`]).
    borrowed: &'a FxHashSet<LocalId>,
    /// Per local: is its type copyable?
    copy: &'a [bool],
    fixed: bool,
    /// See `FnInfo::keeps_fn_params`.
    keeps_fn_params: bool,
}

impl Validator<'_, '_, '_> {
    fn check(&self, e: &Expr, errors: &mut Vec<Diagnostic>) {
        match &e.kind {
            E::Local(l, UseMode::Move) => self.root(*l, None, e.span, errors),
            E::Field {
                base,
                mode: UseMode::Move,
                ..
            }
            | E::UnwrapSome(base, UseMode::Move)
            | E::UnwrapVariant {
                expr: base,
                mode: UseMode::Move,
                ..
            } => self.projection(e, base, errors),
            E::Index {
                mode: UseMode::Move,
                ..
            } => errors.push(array_move(e.span)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Clone | Intrinsic::Share),
                args,
            } => {
                if let [a] = args.as_slice() {
                    errors.extend(super::fn_values::borrowed_fn_copy(
                        self.cx,
                        self.d,
                        self.f,
                        self.kinds,
                        self.keeps_fn_params,
                        a,
                    ));
                }
            }
            E::Closure(def) => {
                if let Some(Def::Fn(c)) = &self.cx.defs[def.0 as usize] {
                    let shared = self.shared.get(def).cloned().unwrap_or_default();
                    for cap in c.captures.iter().filter(|c| c.mode == PassMode::Owned) {
                        // An escaping closure keeps its by-value captures: a borrowed function
                        // parameter may be a closure living in a caller's frame
                        // (https://veltlang.com/docs/reference/functions/ "Captures"). A local
                        // one ends with the call, like the parameter.
                        let escaping = self.cx.fn_info(*def).escaping;
                        let outer = Expr {
                            kind: E::Local(cap.outer, UseMode::Copy),
                            ty: self.f.body.locals[cap.outer.0 as usize].ty,
                            span: e.span,
                        };
                        let kept = escaping
                            .then(|| {
                                super::fn_values::borrowed_fn_copy(
                                    self.cx,
                                    self.d,
                                    self.f,
                                    self.kinds,
                                    self.keeps_fn_params,
                                    &outer,
                                )
                            })
                            .flatten();
                        // A copyable variable the closure assigns: copied, or shared in a cell
                        // when the assignment must reach it (`crate::moves`, #904).
                        let copied = self.copy[cap.outer.0 as usize];
                        if let Some(err) = kept {
                            errors.push(err);
                        } else if !shared.contains(&cap.outer) && !copied {
                            self.root(cap.outer, None, e.span, errors);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Moving out of `e` = `base.<field>` / payload of `base`: the path must not go through an
    /// array element, a class instance or a constant, and its root must be owned.
    fn projection(&self, e: &Expr, base: &Expr, errors: &mut Vec<Diagnostic>) {
        let mut cur = base;
        loop {
            if self.cx.class_of(cur.ty).is_some() {
                let note = "use `.clone()` to copy the field's value";
                return errors.push(
                    Diagnostic::error("cannot move a field out of a class instance", e.span)
                        .with_note(note),
                );
            }
            match &cur.kind {
                E::Local(l, _) => {
                    let what = place_text(self.cx, &self.f.body.locals, e);
                    return self.root(*l, Some(&what), e.span, errors);
                }
                E::Index { .. } => return errors.push(array_move(e.span)),
                E::Field { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base) => cur = base,
                // A part of a module-level `let`: lowering shares it, as the state keeps it.
                E::Global(d) if self.cx.global(*d).is_some_and(|g| g.stored) => return,
                E::Global(_) => {
                    return errors.push(
                        Diagnostic::error("cannot move out of a module constant", e.span)
                            .with_note("use `.clone()` for an owned copy"),
                    )
                }
                _ => return,
            }
        }
    }

    /// The shared variables closure `c` captures by value but may not move (those captures
    /// become shares): a borrowed one, or a name that refers into another value.
    fn shared_captures_pinned(&self, c: DefId) -> Vec<LocalId> {
        let shared = self.shared.get(&c).cloned().unwrap_or_default();
        shared
            .into_iter()
            .filter(|&outer| {
                let mut invalid = vec![];
                self.root(outer, None, Span::default(), &mut invalid);
                !invalid.is_empty() || self.borrowed.contains(&outer)
            })
            .collect()
    }

    fn param_mode(&self, l: LocalId) -> Option<PassMode> {
        self.f.params.iter().find(|p| p.local == l).map(|p| p.mode)
    }

    /// Moving out of local `l` (or out of `what`, a place rooted at it).
    fn root(&self, l: LocalId, what: Option<&str>, span: Span, errors: &mut Vec<Diagnostic>) {
        let name = &self.f.body.locals[l.0 as usize].name;
        let (msg, note) = match self.kinds.get(l.0 as usize) {
            Some(LocalKind::Param | LocalKind::This) => {
                if matches!(self.param_mode(l), Some(PassMode::Owned | PassMode::Copy)) {
                    return;
                }
                let why = if self.fixed {
                    "parameters of closures and of overridden or interface methods are always borrowed"
                } else {
                    "it is borrowed from the caller"
                };
                let w = what.unwrap_or(name);
                let msg = match what {
                    Some(w) => format!("cannot move `{w}` out of `{name}`, which is borrowed"),
                    None => format!("cannot move out of `{name}`, which is borrowed"),
                };
                (msg, format!("{why}; use `{w}.clone()` for an owned copy"))
            }
            // A mutable element binding is a copy of a copyable element (`for (let x of [1, 2])`,
            // `body/pattern.rs`), not a borrow of it: a closure capturing it by value (one
            // assigning it) takes a copy.
            Some(LocalKind::Elem) if self.f.body.locals[l.0 as usize].mutable => return,
            Some(LocalKind::Elem) => (
                format!(
                    "cannot move out of `{}`, which borrows an array element",
                    what.unwrap_or(name)
                ),
                format!(
                    "use `{}.clone()`, or index the array and `pop()`/swap the element out",
                    what.unwrap_or(name)
                ),
            ),
            Some(LocalKind::Capture) => (
                format!("cannot move captured variable `{name}` out of the closure"),
                format!(
                    "the closure may run more than once; use `{}.clone()`",
                    what.unwrap_or(name)
                ),
            ),
            _ => return,
        };
        errors.push(Diagnostic::error(msg, span).with_note(note));
    }
}

/// Source-like text of a place (`t.name`, `p.pair.0`, `xs[..]`).
pub(super) fn place_text(cx: &Ctx, locals: &[LocalDef], e: &Expr) -> String {
    match &e.kind {
        E::Local(l, _) => locals[l.0 as usize].name.clone(),
        E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
            place_text(cx, locals, base)
        }
        E::Index { base, .. } => format!("{}[..]", place_text(cx, locals, base)),
        E::Field { base, index, .. } => {
            let field = match cx.ty.kind(base.ty) {
                crate::hir::TyKind::Adt(d, _) => cx
                    .adt(*d)
                    .and_then(|a| a.fields.get(*index as usize))
                    .map(|f| f.name.clone()),
                _ => None,
            };
            let field = field.unwrap_or_else(|| index.to_string());
            format!("{}.{field}", place_text(cx, locals, base))
        }
        // A `shared<T>` read in place: named by its handle.
        E::Call {
            callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::SharedRead),
            args,
        } if !args.is_empty() => place_text(cx, locals, &args[0]),
        _ => "the value".into(),
    }
}

fn array_move(span: Span) -> Diagnostic {
    Diagnostic::error(
        "cannot move out of an array element; use .clone() or pop()",
        span,
    )
    .with_note("elements stay owned by the array; `xs[i].clone()` makes an owned copy")
}

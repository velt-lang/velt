//! Ownership and mutation inference (https://veltlang.com/docs/reference/memory/ "Ownership",
//! "Mutation is inferred"), a fixpoint over all checked bodies:
//! - a non-Copy parameter (or `this`) that its body moves from becomes `Owned`, unless the
//!   function's ABI is fixed (closures, dynamically dispatched methods, externs);
//! - params, `this` and closure captures whose contents the body modifies become `BorrowMut`
//!   (`super::mutation`), and methods sharing a dispatch slot are joined;
//! - a `match` / destructuring binding into a place that is moved from becomes a `Move`
//!   binding, and the matched place is then moved (`UseMode::Move`);
//! - every call site follows the callee's modes (`super::patch`).
//!
//! Each step only turns borrows into mutable borrows or moves, so the iteration terminates
//! (at the least fixpoint, whatever the visiting order); `super::worklist` schedules it so
//! that only the bodies reading a changed function are visited again.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::body::places::{is_place, place_root, set_place_mode};
use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Pat,
    PatKind, Stmt, StmtKind, UseMode,
};
use crate::visit::{self, VisitMut};

pub(crate) fn infer_modes(cx: &mut Ctx) {
    infer_noting(cx, None);
}

/// [`infer_modes`]; `note` gets what a kept check asks of single functions later (`super::again`).
pub(super) fn infer_noting(cx: &mut Ctx, mut note: Option<&mut super::again::Noted>) {
    crate::std_known::modes(cx);
    // The unit's functions (`crate::units`): a finished unit's modes are settled.
    let fns: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|d| cx.defs[d.0 as usize].is_some())
        .collect();
    let dispatch = super::mutation::Dispatch::new(cx);
    super::kept_fns::find_parents(cx, &fns);
    settle(cx, &fns, &dispatch, None);
    let on = match &mut note {
        Some(n) => n.first_run(cx, &fns),
        None => super::kept_fns::any_kept(cx, &fns) || super::kept_fns::settlers_wait(cx),
    };
    if on {
        settle_kept_fns(cx, &fns, &dispatch);
    }
    if let Some(n) = note {
        n.settled(cx);
    }
    super::finish::demote_fn_values(cx);
    fns.iter().for_each(|&d| finish_body(cx, d));
}

/// [`settle`] again in a program that keeps borrowed function values.
pub(super) fn settle_kept_fns(cx: &mut Ctx, fns: &[DefId], dispatch: &super::mutation::Dispatch) {
    // A program that keeps borrowed function values runs again under the rules that make
    // keeping them sound (`super::kept_fns`); modes only grow, so the second run continues
    // from the first one's. It starts from the bodies the rules may visit differently: every
    // other body is at the first run's fixpoint, and is visited again only when what it reads
    // changes.
    cx.kept_fns.on = true;
    let before = cx.diags.len();
    let ruled = super::kept_fns::ruled(cx, fns);
    settle(cx, fns, dispatch, Some(&ruled));
    // What the first run reported is reported once.
    let again: Vec<Diagnostic> = cx.diags.drain(before..).collect();
    for e in again {
        let seen = cx.diags[..before].iter().any(|o| {
            o.message == e.message
                && o.labels.first().map(|l| l.span) == e.labels.first().map(|l| l.span)
        });
        if !seen {
            cx.diags.push(e);
        }
    }
}

/// What is done of `d`'s body once every mode is settled.
pub(super) fn finish_body(cx: &mut Ctx, d: DefId) {
    velt_common::give_up::point();
    with_body(cx, d, |cx, f| {
        super::finish::reassigned_fixed_params(cx, d, f);
        super::finish::soft_args(cx, d, f);
        super::finish::frozen_bindings(cx, f);
        sync_params(cx, d, f);
        false
    });
}

/// [`fixpoint`], and by units again for the bodies that call a std function it made change what
/// it is given (`super::std_callers`), until there is no more of them.
pub(super) fn settle(
    cx: &mut Ctx,
    fns: &[DefId],
    dispatch: &super::mutation::Dispatch,
    from: Option<&FxHashSet<DefId>>,
) {
    let mut reported = FxHashSet::default();
    fixpoint(cx, fns, dispatch, from, &mut reported);
    let mut std = super::std_callers::StdCallers::default();
    loop {
        let raised = std.raise(cx);
        if raised.is_empty() {
            return;
        }
        let calls =
            |d: &DefId| (super::std_callers::called_by(cx, *d).iter()).any(|c| raised.contains(c));
        let again: FxHashSet<DefId> = fns.iter().copied().filter(calls).collect();
        fixpoint(cx, fns, dispatch, Some(&again), &mut reported);
    }
}

/// Visit the bodies of `fns` until no mode changes, starting from those of `from` (`None`:
/// all of them). `reported`: the spans errors were reported at.
fn fixpoint(
    cx: &mut Ctx,
    fns: &[DefId],
    dispatch: &super::mutation::Dispatch,
    from: Option<&FxHashSet<DefId>>,
    reported: &mut FxHashSet<Span>,
) {
    let mut work = super::worklist::Worklist::new(cx, fns, dispatch, from);
    let position: FxHashMap<DefId, usize> = fns.iter().copied().zip(0..).collect();
    // Errors found while patching, reported in definition order (not visiting order).
    let mut errors = vec![];
    let mut changed = vec![];
    let disposes = super::exclusive::Disposes::default();
    // Bodies are revisited only after a real mode change, and modes only grow, so this ends
    // after a few visits per body; the cap only stops a runaway loop (an ICE).
    let (mut visits, cap) = (0, 64 * fns.len() + 10_000);
    while let Some(d) = work.next_body() {
        velt_common::give_up::point();
        visits += 1;
        if visits > cap {
            // Reported in every build: bodies not visited again keep modes that are too weak,
            // which would surface as confusing errors in unrelated code.
            let info = cx.fn_info(d);
            let e = Diagnostic::error(
                format!(
                    "ICE: ownership inference does not settle (still changing `{}`)",
                    info.name
                ),
                info.name_span,
            )
            .with_note("this is a compiler bug; please report it with this program");
            errors.push((position[&d], e));
            break;
        }
        let before = cx.diags.len();
        let mut forced = vec![];
        let mut flipped = false;
        cx.kept_fns.visited = Some(d);
        let body_changed = with_body(cx, d, |cx, f| {
            let borrowed = super::fn_values::borrowed_fn_locals(cx, d, f);
            let patched =
                super::patch::patch_calls(cx, (&mut f.body.block, f.is_async), &borrowed, reported);
            let inferred = infer_body(cx, d, f, &disposes, &mut flipped) | patched;
            forced = super::kept_fns::force_roots(cx, d, f);
            inferred
        });
        cx.kept_fns.visited = None;
        forced.into_iter().for_each(|r| work.changed(r));
        errors.extend(cx.diags.drain(before..).map(|e| (position[&d], e)));
        // A binding `Flip` turned into a move is read by the next visit's `moved_roots`.
        if flipped {
            work.changed(d);
        } else if body_changed {
            work.visited_changed(d);
        }
        while let Some((g, members)) = work.next_join() {
            dispatch.join(cx, g, members.as_deref(), &mut changed);
            changed.drain(..).for_each(|m| work.changed(m));
        }
    }
    errors.sort_by_key(|(at, _)| *at);
    cx.diags.extend(errors.into_iter().map(|(_, e)| e));
}

/// Run `op` on def `d`'s body (taken out of the context meanwhile).
pub(super) fn with_body(
    cx: &mut Ctx,
    d: DefId,
    op: impl FnOnce(&mut Ctx, &mut FnDef) -> bool,
) -> bool {
    let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
        return false;
    };
    // Diagnostics name the body's type parameters as written, not `T0`.
    let names = match &cx.info[d.0 as usize] {
        DefInfo::Fn(i) => i.generics.names.clone(),
        _ => vec![],
    };
    let saved = std::mem::replace(&mut cx.display_params, names);
    let r = op(cx, &mut f);
    cx.display_params = saved;
    cx.defs[d.0 as usize] = Some(Def::Fn(f));
    r
}

/// Locals moved from (wholly or partially), incl. by escaping-closure captures. Soft moves
/// (async-call arguments, `soft`) do not count: they become clones rather than take ownership.
/// Neither do strings taken out of a larger value or captured by a closure: they become copies
/// when the root stays alive (`super::strings`), so `return this.name` borrows `this`; nor do
/// fields taken out of a class instance, which become shares.
///
/// The same walk returns the locals assigned as a whole (`items = […]`, `n += 1`) in `b`
/// itself, for `Flip`. (One a closure assigns lives in a cell, which owns its value.) The
/// passes between this walk and `Flip` change use modes only, never an assignment's place.
fn moved_roots(
    cx: &Ctx,
    b: &Block,
    soft: &FxHashSet<Span>,
) -> (FxHashSet<LocalId>, FxHashSet<LocalId>) {
    let mut out = FxHashSet::default();
    let mut assigned = FxHashSet::default();
    crate::visit_ref::exprs(b, &mut |e: &Expr| match &e.kind {
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
            if let E::Local(l, _) = place.kind {
                assigned.insert(l);
            }
        }
        // A copy of a function value outlives the call: a function-typed param that is copied
        // (`.clone()`, an async-call argument) must own its closure (`super::fn_values`).
        E::Local(l, UseMode::Move) if super::fn_values::is_fn(cx, e.ty) => {
            out.insert(*l);
        }
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone | Intrinsic::Share),
            args,
        } => {
            if let [a @ Expr {
                kind: E::Local(l, _),
                ..
            }] = args.as_slice()
            {
                if super::fn_values::is_fn(cx, a.ty) {
                    out.insert(*l);
                }
            }
        }
        _ if soft.contains(&e.span) && super::soft::is_moved_place(e) => {}
        E::Field { .. } | E::UnwrapSome(..) | E::UnwrapVariant { .. }
            if cx.is_string_value(e.ty) => {}
        // A field can't leave a class instance: the move becomes a share (`super::validate`),
        // so it takes nothing from the root (`get signal() { return this.ctl.sig; }` borrows
        // `this`).
        E::Field { .. } | E::UnwrapSome(..) | E::UnwrapVariant { .. } if through_class(cx, e) => {}
        E::Local(l, UseMode::Move) => {
            out.insert(*l);
        }
        E::Field {
            mode: UseMode::Move,
            ..
        }
        | E::UnwrapSome(_, UseMode::Move)
        | E::UnwrapVariant {
            mode: UseMode::Move,
            ..
        } => {
            if let Some(l) = place_root(e) {
                out.insert(l);
            }
        }
        E::Closure(def) => {
            if let Some(Def::Fn(f)) = &cx.defs[def.0 as usize] {
                let owned = f.captures.iter().filter(|c| c.mode == PassMode::Owned);
                for c in owned {
                    if !cx.is_string_value(f.body.locals[c.inner.0 as usize].ty) {
                        out.insert(c.outer);
                    }
                }
            }
        }
        _ => {}
    });
    (out, assigned)
}

/// Does place `e` lie inside a class instance (a field reached through one)?
fn through_class(cx: &Ctx, e: &Expr) -> bool {
    let mut cur = e;
    loop {
        cur = match &cur.kind {
            E::Field { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base) => base,
            _ => return false,
        };
        if cx.class_of(cur.ty).is_some() {
            return true;
        }
    }
}

/// Infers `d`'s modes from its body `f`. `flipped`: whether a borrowed binding became a move,
/// which only the next visit's `moved_roots` sees.
fn infer_body(
    cx: &mut Ctx,
    d: DefId,
    f: &mut FnDef,
    disposes: &super::exclusive::Disposes,
    flipped: &mut bool,
) -> bool {
    let soft: FxHashSet<Span> = cx.fn_info(d).soft_moves.iter().copied().collect();
    let (mut moved, assigned) = moved_roots(cx, &f.body.block, &soft);
    // Parameters that must own their closure (`super::kept_fns`).
    moved.extend(
        f.params
            .iter()
            .map(|p| p.local)
            .filter(|l| cx.kept_fns.forced.contains(&(d, *l))),
    );
    // A param only moved into a cursor `let` stays borrowed (`exclusive::cursor_params`).
    let cursor_roots = super::exclusive::cursor_param_moves(cx, disposes, f);
    let mut changed = false;
    let fixed = cx.has_fixed_modes(d);
    let has_this = cx.fn_info(d).this.is_some();
    // `new` keeps the object it constructs: a constructor only borrows `this`, and what it
    // keeps of it (a closure capturing `this`, `list.push(this)`) becomes a share (#328).
    let ctor = cx.fn_info(d).kind == crate::defs::FnKind::Ctor;
    let first = f.captures.len();
    for (i, p) in f.params.iter().enumerate().skip(first) {
        let borrowed = matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut);
        if fixed
            || !borrowed
            || !moved.contains(&p.local)
            || cursor_roots.contains(&p.local)
            || (ctor && has_this && i == 0)
        {
            continue;
        }
        // The HIR params keep their checked modes until `sync_params`: only a change of the
        // inferred signature counts, or the fixpoint never settles.
        let info = cx.fn_info_mut(d);
        let slot = if has_this && i == 0 {
            info.this.as_mut().map(|t| &mut t.mode)
        } else {
            info.params
                .get_mut(i - usize::from(has_this))
                .map(|p| &mut p.mode)
        };
        if let Some(m) = slot.filter(|m| **m != PassMode::Owned) {
            *m = PassMode::Owned;
            changed = true;
        }
    }
    let ev = super::evidence::collect_in(cx, d, f);
    changed |= super::mutation::apply(cx, d, f, &ev, &moved);
    let kinds = &cx.fn_info(d).local_kinds;
    let mut flip = Flip {
        moved: &moved,
        assigned: &assigned,
        kinds,
        changed: false,
    };
    visit::block(&mut f.body.block, &mut flip);
    *flipped = flip.changed;
    changed | flip.changed
}

/// Turns borrowed bindings that are moved from, or assigned, into moves (and moves the matched
/// place). An assigned binding holds a value of its own from then on, which it drops; so it
/// owns the one it is bound to as well (#998: bound by reference, the new value was nobody's).
struct Flip<'a> {
    moved: &'a FxHashSet<LocalId>,
    assigned: &'a FxHashSet<LocalId>,
    kinds: &'a [LocalKind],
    changed: bool,
}

impl Flip<'_> {
    /// Returns whether the pattern has a `Move` binding afterwards.
    fn pat(&mut self, p: &mut Pat) -> bool {
        let mut any = false;
        let (moved, assigned, kinds) = (self.moved, self.assigned, self.kinds);
        let mut changed = false;
        visit::pat(
            p,
            &mut PatFn(&mut |x: &mut Pat| {
                if let PatKind::Binding(l, m) = &mut x.kind {
                    let bind = kinds.get(l.0 as usize) == Some(&LocalKind::Bind);
                    let owns = moved.contains(l) || assigned.contains(l);
                    if *m == UseMode::Borrow && bind && owns {
                        *m = UseMode::Move;
                        changed = true;
                    }
                    any |= *m == UseMode::Move;
                }
            }),
        );
        self.changed |= changed;
        any
    }

    /// Move the matched place. Reports a change only when its mode really changes (an array
    /// element `xs[i]` included), or the fixpoint never settles; a module constant (no mode)
    /// is left alone.
    fn consume(&mut self, scrutinee: &mut Expr) {
        if current_mode(scrutinee).is_some_and(|m| m != UseMode::Move) {
            set_place_mode(scrutinee, UseMode::Move);
            self.changed = true;
        }
    }
}

struct PatFn<'a>(&'a mut dyn FnMut(&mut Pat));

impl VisitMut for PatFn<'_> {
    fn pat(&mut self, p: &mut Pat) {
        (self.0)(p);
    }
}

impl VisitMut for Flip<'_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::Match { scrutinee, arms } = &mut e.kind {
            let mut any = false;
            for a in arms.iter_mut() {
                any |= self.pat(&mut a.pat);
            }
            if any {
                self.consume(scrutinee);
            }
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        if let StmtKind::LetPat { pat, init } = &mut s.kind {
            if self.pat(pat) {
                self.consume(init);
            }
        }
    }
}

/// Consume place `e` (through `Upcast` / `WrapSome`); returns whether a mode changed.
pub(crate) fn force_move(cx: &mut Ctx, e: &mut Expr, errors: &mut Vec<Diagnostic>) -> bool {
    // The closures a converted or chosen function value is made of are kept with it.
    let mut escaped = false;
    if let E::Block(_) | E::If { .. } | E::Match { .. } = &e.kind {
        let made = super::fn_values::made_of(e);
        for &def in &made {
            escaped |= super::fn_values::escape_closure(cx, def);
        }
        if matches!(e.kind, E::Block(_)) && !made.is_empty() {
            return escaped;
        }
    }
    // So is the function a choice gives, `f!` and `typeof f === "function" ? f : o.get` too, and
    // the one a union is made of: a parameter it comes from must own its closure.
    if super::fn_values::holds_fn(cx, e.ty) {
        match &mut e.kind {
            E::If { then, els, .. } => {
                escaped |= force_move(cx, then, errors);
                return escaped | force_move(cx, els, errors);
            }
            E::Match { arms, .. } => {
                for a in arms {
                    escaped |= force_move(cx, &mut a.body, errors);
                }
                return escaped;
            }
            E::Variant { args, .. } => {
                for a in args {
                    if super::fn_values::holds_fn(cx, a.ty) {
                        escaped |= force_move(cx, a, errors);
                    }
                }
                return escaped;
            }
            _ => {}
        }
    }
    match &mut e.kind {
        E::Upcast(inner) | E::Downcast(inner) | E::WrapSome(inner) => force_move(cx, inner, errors),
        E::Closure(def) => super::fn_values::escape_closure(cx, *def),
        E::Global(d) => {
            let (ty, name) = cx
                .global(*d)
                .map(|g| (g.ty, g.name.clone()))
                .unwrap_or((cx.ty.error, String::new()));
            let mutable = cx.global(*d).is_some_and(|g| g.stored);
            if mutable && cx.is_copy(ty) {
                return false;
            }
            // A function computed at each use is shared as it is; any other constant taken over
            // is the one object the module state keeps (`crate::kept_consts::keep`).
            let shared_fn = crate::body::pure_init::shares_on_move(cx, *d);
            let kept = !shared_fn
                && !cx.is_copy(ty)
                && ty != cx.ty.str_
                && crate::kept_consts::keep(cx, *d);
            if mutable || shared_fn || kept {
                // A function computed at each use, or a module-level `let` the module state
                // keeps: another reference to it is owned.
                let read = std::mem::replace(&mut e.kind, E::Lit(crate::hir::Lit::Null));
                let read = Expr {
                    kind: read,
                    ty: e.ty,
                    span: e.span,
                };
                e.kind = E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args: vec![read],
                };
                return true;
            }
            if crate::body::moved_const::reported(cx, *d, e.span) {
                return false;
            }
            if crate::body::pure_init::is_table(cx, *d) {
                let msg = format!("cannot move out of module constant `{name}`");
                errors.push(crate::body::pure_init::table_escapes(&name, msg, e.span));
            } else if !cx.is_copy(ty) && ty != cx.ty.str_ {
                errors.push(crate::body::moved_const::error(&name, Some(&name), e.span));
            }
            false
        }
        _ => {
            // A part of a module constant evaluated at each use, kept by the callee
            // (`m.set("x", N.a)`, `new Box(K!.a)`): a copy where TypeScript shares it.
            per_use_part(cx, e, errors);
            if !is_place(e) {
                return escaped;
            }
            let m = if cx.is_copy(e.ty) {
                UseMode::Copy
            } else {
                UseMode::Move
            };
            if current_mode(e) == Some(m) {
                return false;
            }
            set_place_mode(e, m);
            true
        }
    }
}

/// `e`, taken over by value, is a part of a module constant evaluated at each use, whose value
/// is not copied: the constant is kept in the module state, or it is the error of
/// `const a = N.a`.
fn per_use_part(cx: &mut Ctx, e: &Expr, errors: &mut Vec<Diagnostic>) {
    use crate::body::moved_const as mc;
    if mc::copied_value(cx, e.ty) {
        return;
    }
    let Some((d, part)) = mc::hir_root(cx, e) else {
        return;
    };
    // Taken over, the constant is the one object the module state keeps, as in Node.
    if mc::reported(cx, d, e.span) || crate::kept_consts::keep(cx, d) {
        return;
    }
    let Some(name) = cx.global(d).map(|g| g.name.clone()) else {
        return;
    };
    errors.push(mc::error(&name, part.as_deref(), e.span));
}

/// `e`, passed to parameter `param` of `f`, which `f` borrows: when `f` shares it into what it
/// keeps (`fill(value)` storing `share(value)`, or a function handing it to `fill`),
/// the callee keeps the argument as an owned parameter would, so a part of a module constant
/// evaluated at each use is taken over.
pub(super) fn kept_by_share(
    cx: &mut Ctx,
    f: &super::patch::Target,
    param: usize,
    e: &Expr,
    errors: &mut Vec<Diagnostic>,
) {
    use crate::body::moved_const as mc;
    if mc::copied_value(cx, e.ty) || mc::hir_root(cx, e).is_none() {
        return;
    }
    if target_shares(cx, f, param) {
        per_use_part(cx, e, errors);
    }
}

/// Does `f`, or for an interface's method one that implements it, share its borrowed parameter
/// `param` into what it keeps?
pub(super) fn target_shares(cx: &Ctx, f: &super::patch::Target, param: usize) -> bool {
    let shares = |f| shares_param(cx, f, param, &mut FxHashSet::default());
    match f {
        super::patch::Target::Fn(f) => shares(*f),
        super::patch::Target::Iface(i, slot) => {
            (super::patch::implementing(cx, *i, *slot).into_iter()).any(shares)
        }
    }
}

/// The module constant evaluated at each use that `e` is or is a part of, where `e` is a tuple of
/// copied values (`[1, 2]`) given to parameter `param` of `f`, and `f` changes it or uses it as a
/// whole, so that it may keep it: a tuple is passed by value, but it is one object, as an array is.
pub(super) fn tuple_taken(
    cx: &Ctx,
    f: &super::patch::Target,
    param: usize,
    e: &Expr,
) -> Option<DefId> {
    if !matches!(cx.ty.kind(e.ty), crate::hir::TyKind::Tuple(_)) {
        return None;
    }
    let mut root = e;
    let d = loop {
        match &root.kind {
            E::Global(d) => break *d,
            E::Field { base, .. } | E::Index { base, .. } | E::Upcast(base) => root = base,
            _ => return None,
        }
    };
    if cx.global(d).is_none_or(|g| g.stored) {
        return None;
    }
    let takes = |f: DefId| {
        let changed = param >= 64 || cx.fn_info(f).modified_params & (1 << param) != 0;
        changed || used_whole(cx, f, param)
    };
    let takes = match f {
        super::patch::Target::Fn(f) => takes(*f),
        super::patch::Target::Iface(i, slot) => {
            (super::patch::implementing(cx, *i, *slot).into_iter()).any(takes)
        }
    };
    takes.then_some(d)
}

/// Does the body of `f` use its parameter `param` other than by reading a part of it?
fn used_whole(cx: &Ctx, f: DefId, param: usize) -> bool {
    let Some(Def::Fn(def)) = cx.defs.get(f.0 as usize).and_then(|d| d.as_ref()) else {
        return false;
    };
    let Some(l) = def.params.get(param).map(|p| p.local) else {
        return false;
    };
    let (mut all, mut parts) = (0, 0);
    crate::visit_ref::exprs(&def.body.block, &mut |x: &Expr| match &x.kind {
        E::Local(m, _) if *m == l => all += 1,
        E::Field { base, .. } if matches!(base.kind, E::Local(m, _) if m == l) => parts += 1,
        _ => {}
    });
    all > parts
}

/// Does `f` share its borrowed parameter `param` (`share(p)`), directly or by
/// passing it on to a borrowed parameter of a function that does? (`seen`: the functions and
/// parameters already followed.)
fn shares_param(cx: &Ctx, f: DefId, param: usize, seen: &mut FxHashSet<(DefId, usize)>) -> bool {
    if !seen.insert((f, param)) {
        return false;
    }
    let (mut shares, mut next) = (false, Vec::new());
    param_shares(cx, f, &mut |k, to| match to {
        _ if k != param => {}
        None => shares = true,
        Some(on) => next.push(on),
    });
    shares || next.into_iter().any(|(g, i)| shares_param(cx, g, i, seen))
}

/// Calls `on` with each parameter of `f` that its body shares or will (`None`), or passes on to a borrowed
/// parameter of a function (that and the parameter's index).
pub(super) fn param_shares(cx: &Ctx, f: DefId, on: &mut dyn FnMut(usize, Option<(DefId, usize)>)) {
    // Read in place: `f` may be a finished unit's function (std's, in a check by units).
    let Some(Def::Fn(def)) = cx.defs.get(f.0 as usize).and_then(|d| d.as_ref()) else {
        return;
    };
    let param = |a: &Expr| match a.kind {
        E::Local(l, _) => def.params.iter().position(|p| p.local == l),
        _ => None,
    };
    crate::visit_ref::exprs(&def.body.block, &mut |x: &Expr| match &x.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => {
            if let Some(k) = args.first().and_then(param) {
                on(k, None);
            }
        }
        // Taken over, though the parameter is borrowed (an interface's method says so for all that
        // implement it): the soft moves make it a share (`super::shares`).
        E::Local(_, UseMode::Move) => {
            let borrowed = |k: &usize| def.params[*k].mode == PassMode::Borrow;
            if let Some(k) = param(x).filter(borrowed) {
                on(k, None);
            }
        }
        E::Call { callee, args } => {
            let target = super::patch::call_target(cx, callee, args);
            let Some(super::patch::Target::Fn(g)) = target else {
                return;
            };
            if crate::body::lazy_std::never_runs_in(cx, f, g) {
                return;
            }
            let mut modes = None;
            for (i, a) in args.iter().enumerate() {
                let Some(k) = param(a) else { continue };
                let modes = modes.get_or_insert_with(|| super::patch::modes_of(cx, g));
                if modes.get(i) == Some(&PassMode::Borrow) {
                    on(k, Some((g, i)));
                }
            }
        }
        _ => {}
    });
}

fn current_mode(e: &Expr) -> Option<UseMode> {
    match e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => Some(m),
        E::Downcast(ref x) | E::Upcast(ref x) => current_mode(x),
        _ => None,
    }
}

/// Copy the inferred modes into the HIR params (closure captures are updated in place).
fn sync_params(cx: &Ctx, d: DefId, f: &mut FnDef) {
    let info = cx.fn_info(d);
    let mut modes: Vec<PassMode> = info.this.iter().map(|t| t.mode).collect();
    modes.extend(info.params.iter().map(|p| p.mode));
    let skip = f.params.len().saturating_sub(modes.len());
    for (p, m) in f.params.iter_mut().skip(skip).zip(modes) {
        p.mode = m;
    }
}

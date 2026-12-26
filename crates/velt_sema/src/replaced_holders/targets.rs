//! The assignments whose target an object literal or a tuple stored inline holds, with the places
//! that hold it.
//!
//! An element of a tuple (`t[1] = v`), or a field of an object literal a variable or an element
//! holds (`o.v = v`, #5608): Velt stores one nothing else names in that place, and would write
//! into the one `v` puts there. The type is counted then (`Program::counted_objects`), as one the
//! program writes and names twice is (velt_vir `boxing`): lowering holds the tuple or object the
//! target named, writes into it and gives it back. Of a type with type parameters, lowering counts
//! each instance it makes.
//!
//! A class object is held by its pointer, which stays good while its array moves it, but one that
//! nothing else names is dropped with an element taken out (`xs[1].s = xs.pop()!.s`, #5688). Its
//! class is counted where the value may move an element the target is reached through.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::effects_of;
use super::{adt_kind, contains_itself, field_keys, field_name, has_params, is_class, text};
use super::{Candidate, Layer, Scan};
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Callee, Def, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, TyKind};

/// The assignment `place op= value` as a [`Candidate`], when its target lies in an object
/// literal read as a field of another value and the right-hand side may run code.
pub(super) fn candidate(
    scan: &mut Scan<'_, '_>,
    span: Span,
    place: &Expr,
    value: &Expr,
) -> Option<Candidate> {
    let cx = scan.cx;
    let E::Field { base, index, .. } = &place.kind else {
        return None;
    };
    let holder = base.ty;
    let &TyKind::Adt(d, _) = cx.ty.kind(holder) else {
        return None;
    };
    if adt_kind(cx, d) != Some(AdtKind::Anon) {
        return None;
    }
    let mut path = Vec::new();
    let h = peel(cx, base, &mut path);
    let E::Field { base: parent, .. } = &h.kind else {
        return None;
    };
    let fx = effects_of(scan, value);
    if !fx.runs_code() || contains_itself(cx, d) {
        return None;
    }
    holders(scan, parent, &mut path, false);
    // A constructor gives a `readonly` field its object.
    path.iter_mut().for_each(|l| l.readonly &= !scan.ctor);
    let names = scan.names;
    Some(Candidate {
        span,
        value_span: value.span,
        value: fx,
        path,
        holder_text: text(cx, names, h),
        parent_text: text(cx, names, parent),
        target_text: format!("{}.{}", text(cx, names, h), field_name(cx, holder, *index)),
        counted: None,
    })
}

/// Is `base` a tuple, an object literal or a class object reached through an element, and may
/// evaluating `value`, assigned to a part of it, run code or assign a variable?
pub(super) fn may_be_counted(cx: &Ctx, base: &Expr, value: &Expr) -> bool {
    let inline = match cx.ty.kind(base.ty) {
        TyKind::Tuple(_) => true,
        TyKind::Adt(d, _) => match adt_kind(cx, *d) {
            Some(AdtKind::Anon) => true,
            Some(AdtKind::Class) => !elements(cx, base).is_empty(),
            _ => false,
        },
        _ => false,
    };
    let mut runs = false;
    if inline {
        crate::visit_ref::exprs_in(value, &mut |e| {
            runs |= match &e.kind {
                E::Call { callee, .. } => match callee {
                    Callee::Intrinsic(i) => {
                        matches!(i, Intrinsic::Yield | Intrinsic::YieldDelegate)
                            || crate::effects::runs_user_code(*i)
                            || super::effects::moves_elements(*i)
                    }
                    _ => true,
                },
                E::New { .. } | E::Await(_) | E::Assign { .. } | E::CompoundAssign { .. } => true,
                _ => false,
            }
        });
    }
    runs
}

/// Is `base` a tuple or an object literal that a variable of `f` alone holds, which only `value`
/// itself could assign while it is evaluated, and does not (`const o = make(); o.v = read();`)?
/// `Program::may_assign` says no of such a candidate, whatever the rest of the program does.
/// `captured`: what the closures of `f` capture, looked for once.
pub(super) fn only_a_variable_holds(
    cx: &Ctx,
    f: &FnDef,
    (base, value): (&Expr, &Expr),
    captured: &mut Option<FxHashSet<LocalId>>,
) -> bool {
    let E::Local(l, _) = unnarrowed(base).kind else {
        return false;
    };
    let own = f.body.locals.get(l.0 as usize).is_some_and(|d| !d.boxed)
        && f.params.iter().all(|p| p.local != l);
    if !own || is_class(cx, base.ty) {
        return false;
    }
    let mut alone = true;
    crate::visit_ref::exprs_in(value, &mut |e| {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            alone &= !matches!(place.kind, E::Local(x, _) if x == l);
        }
    });
    // A closure that captures it may assign it.
    alone && !(captured.get_or_insert_with(|| captured_in(cx, f))).contains(&l)
}

/// The variables of `f` that its closures capture.
pub(super) fn captured_in(cx: &Ctx, f: &FnDef) -> FxHashSet<LocalId> {
    let mut out = FxHashSet::default();
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        if let E::Closure(d) = e.kind {
            if let Some(Some(Def::Fn(c))) = cx.defs.get(d.0 as usize) {
                out.extend(c.captures.iter().map(|c| c.outer));
            }
        }
    });
    out
}

/// The assignment `place op= value` as a [`Candidate`], when its target lies in a tuple, or in an
/// object literal that is no field of another value, and the right-hand side may run code.
pub(super) fn counted_candidate(
    scan: &mut Scan<'_, '_>,
    span: Span,
    place: &Expr,
    value: &Expr,
) -> Option<Candidate> {
    let E::Field { base, .. } = &place.kind else {
        return None;
    };
    if !may_be_counted(scan.cx, base, value) {
        return None;
    }
    let class = is_class(scan.cx, base.ty);
    if let (TyKind::Adt(d, _), false) = (scan.cx.ty.kind(base.ty), class) {
        // One held in a field is an error or pinned ([`candidate`]).
        if contains_itself(scan.cx, *d) || matches!(unnarrowed(base).kind, E::Field { .. }) {
            return None;
        }
    }
    let mut fx = effects_of(scan, value);
    // What takes the generator on may do anything before the value is there.
    crate::visit_ref::exprs_in(value, &mut |e| {
        let E::Call { callee, .. } = &e.kind else {
            return;
        };
        fx.anything |= matches!(
            callee,
            Callee::Intrinsic(Intrinsic::Yield | Intrinsic::YieldDelegate)
        );
    });
    if !fx.runs_code() {
        return None;
    }
    let mut path = Vec::new();
    match class {
        true => path = elements(scan.cx, base),
        false => holders(scan, base, &mut path, true),
    }
    path.iter_mut().for_each(|l| l.counted = true);
    Some(Candidate {
        span,
        value_span: value.span,
        value: fx,
        path,
        holder_text: String::new(),
        parent_text: String::new(),
        target_text: String::new(),
        counted: Some(base.ty),
    })
}

/// The array elements `e` is reached through, of which only a move matters: one assigned over
/// drops the old object, which nothing can look at again.
fn elements(cx: &Ctx, mut e: &Expr) -> Vec<Layer> {
    let mut out = Vec::new();
    loop {
        match &unnarrowed(e).kind {
            E::Field { base, .. } => e = base,
            E::Index { base, .. } => {
                let ty = unnarrowed(e).ty;
                out.push(Layer {
                    ty,
                    field: None,
                    generic: has_params(cx, ty),
                    local: None,
                    counted: false,
                    moved_only: true,
                    readonly: false,
                });
                e = base;
            }
            _ => return out,
        }
    }
}

/// The places `e` is stored in, into `path`: its own and the holders above, up to a class object
/// (pinned by lowering), or an element, or with `arrays` the array holding that too. One element
/// of an array counts as any.
fn holders(scan: &Scan<'_, '_>, mut e: &Expr, path: &mut Vec<Layer>, arrays: bool) {
    let cx = scan.cx;
    loop {
        if is_class(cx, e.ty) {
            break;
        }
        let start = path.len();
        let inner = peel(cx, e, path);
        match &inner.kind {
            E::Field { base, .. } => e = base,
            E::Index { base, .. } if arrays => e = base,
            &E::Local(l, _) => {
                // Another function reaches a variable only through a capture.
                let own = !scan.params.contains(&l)
                    && scan.locals.get(l.0 as usize).is_some_and(|d| !d.boxed);
                if own {
                    for x in &mut path[start..] {
                        x.local = Some(l);
                    }
                }
                break;
            }
            _ => break,
        }
    }
}

/// Is field `index` of `base` a `readonly` field of a class?
fn is_readonly(cx: &Ctx, base: &Expr, index: u32) -> bool {
    let TyKind::Adt(d, _) = cx.ty.kind(base.ty) else {
        return false;
    };
    is_class(cx, base.ty)
        && cx
            .adt(*d)
            .and_then(|a| a.fields.get(index as usize))
            .is_some_and(|f| f.readonly)
}

/// `e` without the narrowing around it (`o.inner!`).
pub(super) fn unnarrowed(mut e: &Expr) -> &Expr {
    while let E::UnwrapSome(x, _) | E::Downcast(x) | E::UnwrapVariant { expr: x, .. } = &e.kind {
        e = x;
    }
    e
}

/// `e` without the narrowing around it (`o.inner!`), recording a layer for each type it is
/// seen as, all in the field `e` reads (if it reads one).
fn peel<'e>(cx: &Ctx, mut e: &'e Expr, path: &mut Vec<Layer>) -> &'e Expr {
    let start = path.len();
    loop {
        path.push(Layer {
            ty: e.ty,
            field: None,
            generic: has_params(cx, e.ty),
            local: None,
            counted: false,
            moved_only: false,
            readonly: false,
        });
        match &e.kind {
            E::UnwrapSome(x, _) | E::Downcast(x) | E::UnwrapVariant { expr: x, .. } => e = x,
            _ => break,
        }
    }
    if let E::Field { base, index, .. } = &e.kind {
        let k = (!has_params(cx, base.ty))
            .then(|| field_keys(cx, base.ty, *index, e.ty))
            .flatten();
        let readonly = is_readonly(cx, base, *index);
        for l in &mut path[start..] {
            (l.field, l.readonly) = (k, readonly);
        }
    }
    e
}

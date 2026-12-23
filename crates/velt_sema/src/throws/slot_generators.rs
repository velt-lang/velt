//! Generators that share a vtable slot. Calling a generator throws nothing: what its body
//! throws is the `E` of the value it returns (`Generator<T, E>`), so generators are no members
//! of the dispatch groups (`groups`). But `next()`'s result is laid out by `E`, and a call
//! through the base class reads it as the base method's type has it, so an override's `E` has
//! to be the same (#5935).
//!
//! Where the types are written without errors, as in TypeScript, the generators of a slot share
//! one `E`, what any of them throws ([`share`]): each counts the others' errors among its own.
//! An abstract method's `Generator<T>` takes the errors of what implements it, as such a type
//! takes those of any generator stored there (`generator_sites`). What is written differently
//! is reported ([`check`]).

use velt_common::Diagnostic;

use super::groups::Groups;
use super::infer::member_final;
use crate::ctx::Ctx;
use crate::defs::{DeclaredThrows, ThrowSrc};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind, LocalDef, LocalId, Stmt, StmtKind, TyId};
use crate::ownership::local_closures::walk;

/// Generator `over` (result `ret`) overrides `base` (result `want`), whose type parameters are
/// `args` in its class: gives them one error type, and returns `ret` to compare with `want`.
///
/// A generator's signature keeps its result with `E = never` and a written `E` as its `throws`
/// (`generator_sig`), so against a method that is none it is the result as written.
pub(crate) fn share(
    cx: &mut Ctx,
    (over, ret): (DefId, TyId),
    (base, want): (DefId, TyId),
    args: &[TyId],
) -> TyId {
    let (o, b) = (cx.fn_info(over), cx.fn_info(base));
    if !o.is_generator {
        return ret;
    }
    let (written, span) = (o.declared_throws, o.name_span);
    if !b.is_generator {
        let e = match written {
            Some(t) => t.ty,
            None => {
                let e = cx
                    .generator_result_kind(want)
                    .and_then(|(_, a, _)| a.get(1).copied());
                let e = cx.canon_error(e);
                let src = e.map(|e| ThrowSrc::Direct(e, span));
                cx.fn_info_mut(over).throw_srcs.extend(src);
                e
            }
        };
        return cx.with_generator_error(ret, e.unwrap_or(cx.ty.never));
    }
    // A finished unit's generator is final: `check` compares the two.
    if cx.is_frozen(base) {
        return ret;
    }
    match (written, b.declared_throws) {
        (Some(_), Some(_)) => {}
        (None, Some(t)) => {
            let ty = t.ty.map(|t| cx.subst(t, args));
            cx.fn_info_mut(over).declared_throws = Some(DeclaredThrows { ty, ..t });
        }
        (Some(t), None) => {
            let src = t.ty.map(|e| ThrowSrc::Direct(e, span));
            cx.fn_info_mut(base).throw_srcs.extend(src);
        }
        (None, None) => {
            // `over`'s type parameters as `base` has them, where it does.
            let n = cx.fn_info(over).generics.len() as u32;
            let back = (0..n)
                .map(|k| {
                    let p = cx.ty.param(k);
                    let at = args.iter().position(|a| *a == p);
                    at.map_or(cx.ty.never, |i| cx.ty.param(i as u32))
                })
                .collect();
            let base_span = cx.fn_info(base).name_span;
            let src = ThrowSrc::Call(base, args.to_vec(), span);
            cx.fn_info_mut(over).throw_srcs.push(src);
            let src = ThrowSrc::Call(over, back, base_span);
            cx.fn_info_mut(base).throw_srcs.push(src);
        }
    }
    ret
}

/// Reports each override of a slot whose generator throws other errors than the method it
/// overrides gives. `solved` writes the solved error-set variables into an error type.
pub(super) fn check(
    cx: &mut Ctx,
    groups: &Groups,
    solved: impl Fn(&mut Ctx, Option<TyId>) -> Option<TyId>,
) {
    for &(slot, base, over) in &groups.overrides {
        let generator = |d: DefId| cx.try_fn(d).is_some_and(|f| f.is_generator);
        let made = generator(over);
        if !generator(base) && !made {
            continue;
        }
        // Refused for its signature already (`collect::classes`).
        let at = cx.fn_info(over).name_span;
        let refused =
            |d: &Diagnostic| d.is_error() && d.labels.first().is_some_and(|l| l.span == at);
        if cx.diags.iter().any(refused) {
            continue;
        }
        let (Some(b), Some(o)) = (value_errors(cx, base), value_errors(cx, over)) else {
            continue;
        };
        let b = b.and_then(|t| in_class_of(cx, over, base, t));
        let (b, o) = (solved(cx, b), solved(cx, o));
        if b == o || (made && seed(cx, base, (b, o))) || subclass(cx, (b, o)) {
            continue;
        }
        if read_as_base(cx, slot, over) {
            report(cx, (base, b), (over, o));
        }
    }
}

/// Is the override's error `o` a subclass of the base method's `b`? Both are one pointer in the
/// result, and what a caller does with the base class it may do with the subclass.
fn subclass(cx: &mut Ctx, (b, o): (Option<TyId>, Option<TyId>)) -> bool {
    let (Some(b), Some(o)) = (b, o) else {
        return false;
    };
    let mut cur = Some(o);
    while let Some(t) = cur.filter(|t| cx.class_of(*t).is_some()) {
        if t == b {
            return true;
        }
        cur = cx.base_of(t);
    }
    false
}

/// Does the program call vtable slot `slot` on a value typed as a base class of the class of
/// `over`, which may be an `over`'s? Without such a call nothing reads its result as the overridden method's.
fn read_as_base(cx: &Ctx, slot: u32, over: DefId) -> bool {
    let mut bases = vec![];
    let mut cur = (cx.fn_info(over).owner.and_then(|d| cx.adt(d))).and_then(|a| a.base);
    while let Some((d, _)) = cur.and_then(|t| cx.class_of(t)) {
        bases.push(d);
        cur = cx.adt(d).and_then(|a| a.base);
    }
    let mut calls = Calls {
        cx,
        slot,
        bases,
        locals: &[],
        exact: vec![],
        found: false,
    };
    for def in cx.defs.iter() {
        let Some(Def::Fn(f)) = def else { continue };
        calls.locals = &f.body.locals;
        calls.exact.clear();
        walk::block(&f.body.block, &mut calls);
    }
    calls.found
}

/// Finds the calls of vtable slot `slot` on a value of one of the classes `bases` that may be
/// of a subclass.
struct Calls<'a, 'c> {
    cx: &'a Ctx<'c>,
    slot: u32,
    bases: Vec<DefId>,
    locals: &'a [LocalDef],
    /// The body's constants that hold a `new C(…)`: of class `C` itself.
    exact: Vec<LocalId>,
    found: bool,
}

impl walk::Visit for Calls<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Let { local, init } = &s.kind {
            let new = (init.as_ref()).is_some_and(|e| matches!(e.kind, ExprKind::New { .. }));
            let kept = self.locals.get(local.0 as usize);
            if new && kept.is_some_and(|l| !l.mutable) {
                self.exact.push(*local);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let ExprKind::Call { callee, args } = &e.kind else {
            return;
        };
        if !matches!(callee, Callee::Virtual { slot } if *slot == self.slot) {
            return;
        }
        let Some(on) = args.first() else { return };
        let exact = match &on.kind {
            ExprKind::New { .. } => true,
            ExprKind::Local(l, _) => self.exact.contains(l),
            _ => false,
        };
        // A receiver that is no class (a type parameter's value) may be of any.
        let class = self.cx.class_of(on.ty);
        self.found |= !exact && class.is_none_or(|(d, _)| self.bases.contains(&d));
    }
}

/// Method `base`, no generator, gives a `Generator<T>` written without an error type: it takes
/// the errors `o` of the override beside its own `b`, and the program is checked again. False
/// when it can't.
fn seed(cx: &mut Ctx, base: DefId, (b, o): (Option<TyId>, Option<TyId>)) -> bool {
    if cx.fn_info(base).is_generator || cx.error_outside(b, o).is_none() {
        return false;
    }
    let f = cx.fn_info(base);
    let site = f.ret_span.and_then(|s| cx.site_in(s, f.ret));
    match (site, o) {
        (Some(site), Some(o)) => cx.seed_site_with(site, o),
        _ => false,
    }
}

/// What the values of the generator or iterator method `d` returns throw (`Some(None)`:
/// nothing); `None` when it returns neither.
fn value_errors(cx: &mut Ctx, d: DefId) -> Option<Option<TyId>> {
    let f = cx.fn_info(d);
    let (generator, ret) = (f.is_generator, f.ret);
    if generator {
        return Some(member_final(cx, d));
    }
    let (_, args, _) = cx.generator_result_kind(ret)?;
    let e = args.get(1).copied();
    Some(cx.canon_error(e))
}

/// Error type `t` of method `base`, which may mention its class's type parameters, as the class
/// of its override `over` has it.
fn in_class_of(cx: &mut Ctx, over: DefId, base: DefId, t: TyId) -> Option<TyId> {
    if !cx.mentions_params(t) {
        return Some(t);
    }
    let (of, owner) = (cx.fn_info(over).owner?, cx.fn_info(base).owner?);
    let mut cur = cx.adt(of)?.base;
    while let Some((d, args)) = cur.and_then(|c| cx.class_of(c)) {
        if d == owner {
            let t = cx.subst(t, &args);
            return cx.canon_error(Some(t));
        }
        cur = cur.and_then(|c| cx.base_of(c));
    }
    Some(t)
}

fn report(cx: &mut Ctx, (base, b): (DefId, Option<TyId>), (over, o): (DefId, Option<TyId>)) {
    let name = |cx: &Ctx, d: DefId| {
        let n = &cx.fn_info(d).name;
        n.rsplit("::").next().unwrap_or(n).to_string()
    };
    let params = cx.fn_info(over).generics.names.clone();
    let throws = |cx: &Ctx, e: Option<TyId>| match e {
        Some(e) => format!("throws `{}`", cx.display_in(e, &params)),
        None => "throws nothing".to_string(),
    };
    let (bn, on) = (name(cx, base), name(cx, over));
    let (bt, ot) = (throws(cx, b), throws(cx, o));
    let never = cx.ty.never;
    let both = cx.join_errors(b, o).unwrap_or(never);
    let ret = cx.fn_info(over).ret;
    let want = cx.with_generator_error(ret, both);
    let want = cx.display_in(want, &params);
    let (at, base_at) = (cx.fn_info(over).name_span, cx.fn_info(base).name_span);
    cx.error(
        Diagnostic::error(
            format!("the generator of `{on}` {ot}, but that of `{bn}`, which it overrides, {bt}"),
            at,
        )
        .with_label(base_at, "the overridden method")
        .with_note(format!(
            "TypeScript allows this; Velt doesn't yet because the error type is part of a generator's type, and a call through the base class reads the result of either method: write the same one in both results, `{want}`"
        )),
    );
}

//! Conversions `crate::object_copies` finds a program could tell from a copy, in a program with
//! typed proxies: rewritten to the conversion through `any` a view comes from (velt_vir
//! lower/any_view.rs), which keeps the one object as Node does. And dynamic values holding an
//! `Object.freeze` result, which have no view of being frozen.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::frozen_generics::{instance_shaped, literals_in_generics};
use crate::frozen_reach::Reach;
use crate::hir::{DefId, Expr, LocalId, TyId, TyKind};
use crate::object_copies::holders::Holders;
use crate::object_copies::{each_body, holds_by, related, Copy, Frozen, Seen, ViewCast, Write};
use crate::visit::{self, VisitMut};

/// Why a conversion can't stay a copy (`check`).
#[derive(Clone, Copy)]
pub(crate) enum Why<'w> {
    Write(&'w Write),
    Seen(TyId, Span, Seen),
    /// Its objects are seen as another type through a view (`object_copies::view_spreads`).
    Viewed,
}

/// Make the conversions `viewed` conversions through `any`, each of the object its fields were
/// read from (`AnyTo(to, ToDyn(Share(source)))`), and return those it found.
pub(crate) fn convert_to_views(cx: &mut Ctx, viewed: &[(&Copy, Why)]) -> FxHashSet<(Span, TyId)> {
    use crate::hir::{
        Callee, Conversion, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind, UseMode,
    };
    struct Mark<'a> {
        viewed: &'a [(&'a Copy, Why<'a>)],
        any: TyId,
        imp: u32,
        done: FxHashSet<(Span, TyId)>,
        /// The source of the literal this block makes, read by the fields it sets after it.
        block_source: Option<Expr>,
    }
    /// The first `base.f` in `e` with `base` of type `from`: where the literal reads its fields.
    struct FieldOf {
        from: TyId,
        base: Option<Expr>,
    }
    impl VisitMut for FieldOf {
        fn expr(&mut self, e: &mut Expr) {
            if let E::Field { base, .. } = &e.kind {
                if base.ty == self.from && self.base.is_none() {
                    self.base = Some((**base).clone());
                }
            }
        }
    }
    impl Mark<'_> {
        fn copy_at(&self, e: &Expr) -> Option<&Copy> {
            let E::AdtLit {
                converted: Conversion::Copy,
                ..
            } = &e.kind
            else {
                return None;
            };
            let at = |v: &&(&Copy, Why)| v.0.span == e.span && v.0.to == e.ty;
            self.viewed.iter().find(at).map(|v| v.0)
        }
    }
    impl VisitMut for Mark<'_> {
        fn expr(&mut self, e: &mut Expr) {
            // The optional fields a copy sets after the literal (`copy_object`): a view has them.
            if let E::Block(b) = &mut e.kind {
                let made = b.stmts.iter().find_map(|s| match &s.kind {
                    StmtKind::Let {
                        local,
                        init: Some(i),
                    } => self.copy_at(i).map(|c| (*local, c.from)),
                    _ => None,
                });
                if let Some((l, from)) = made {
                    let mut find = FieldOf { from, base: None };
                    for s in b.stmts.iter_mut().filter(|s| sets_field_of(s, l)) {
                        visit::stmt(s, &mut find);
                    }
                    if find.base.is_some() || !b.stmts.iter().any(|s| sets_field_of(s, l)) {
                        b.stmts.retain(|s| !sets_field_of(s, l));
                    }
                    self.block_source = find.base;
                }
                // A literal that reads no field says so before it (`copy_object`).
                if let Some(from) = b
                    .value
                    .as_ref()
                    .and_then(|v| self.copy_at(v))
                    .map(|c| c.from)
                {
                    self.block_source = b.stmts.iter().find_map(|s| match &s.kind {
                        StmtKind::Expr(x) if x.ty == from => Some(x.clone()),
                        _ => None,
                    });
                }
                return;
            }
            let Some(from) = self.copy_at(e).map(|c| c.from) else {
                return;
            };
            let E::AdtLit { fields, .. } = &mut e.kind else {
                return;
            };
            let mut find = FieldOf { from, base: None };
            for f in fields.iter_mut() {
                visit::expr(f, &mut find);
            }
            let Some(mut src) = find.base.or_else(|| self.block_source.take()) else {
                // No field of the source is read: it stays a copy, and the error it was.
                return;
            };
            self.done.insert((e.span, e.ty));
            // A conversion nested in this one's fields goes with it.
            for f in fields.iter_mut() {
                visit::expr(f, self);
            }
            crate::body::places::set_place_mode(&mut src, UseMode::Borrow);
            let (span, ty) = (src.span, src.ty);
            let share = E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args: vec![src],
            };
            let boxed = E::ToDyn {
                expr: Box::new(Expr {
                    kind: share,
                    ty,
                    span,
                }),
                impl_index: self.imp,
            };
            e.kind = E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args: vec![Expr {
                    kind: boxed,
                    ty: self.any,
                    span,
                }],
            };
        }
    }
    /// `if (…) l.f = …`, as `copy_object` writes an optional field the source has.
    fn sets_field_of(s: &Stmt, l: LocalId) -> bool {
        let StmtKind::If { then, .. } = &s.kind else {
            return false;
        };
        let [Stmt {
            kind: StmtKind::Expr(a),
            ..
        }] = &then.stmts[..]
        else {
            return false;
        };
        let E::Assign { place, .. } = &a.kind else {
            return false;
        };
        let E::Field { base, .. } = &place.kind else {
            return false;
        };
        matches!(&base.kind, E::Local(x, _) if *x == l)
    }
    let (Some(imp), Some(defs)) = (cx.any_impl(), cx.any) else {
        return FxHashSet::default();
    };
    let any = cx.ty.intern(TyKind::Dyn(defs.any, vec![]));
    let mut mark = Mark {
        viewed,
        any,
        imp,
        done: FxHashSet::default(),
        block_source: None,
    };
    each_body(cx, viewed.iter().map(|v| v.0.span), &mut mark);
    mark.done
}

/// `Object.freeze(o)` converted to a dynamic type where the program assigns a field of its name on
/// a dynamic value, an object type a dynamic value is converted to ([`seen_as`]), or an interface
/// the object's type implements (`crate::frozen_reach`): Node's frozen object refuses the write. Where the
/// object's type carries no frozen mark, or the write tests none, this is reported here.
pub(crate) fn check_frozen_dynamic(
    cx: &mut Ctx,
    seen: &[(TyId, Span, Seen)],
    writes: &[Write],
    view_casts: &[ViewCast],
) {
    // `Object.defineProperty` of an `any` writes a field too, and asks std whether it may.
    let defines = cx.added_props;
    if cx.objects.frozen_defs.is_empty() || (writes.is_empty() && !defines) {
        return;
    }
    let frozen: Vec<crate::hir::DefId> = cx.objects.frozen_defs.iter().copied().collect();
    let mut freezable = vec![];
    let mut reach = Reach::default();
    let mut holders = Holders::default();
    // A value of another object type reaches a frozen object as a typed proxy or a view of it.
    let views = cx.sees_through_objects();
    for &(t, span, how) in seen {
        if !matches!(how, Seen::Dynamic(_)) {
            continue;
        }
        let any_frozen = &mut |cx: &mut Ctx, x: TyId| match cx.ty.kind(x) {
            TyKind::Adt(d, _) => frozen.contains(d),
            _ => false,
        };
        if !holders.holds(cx, t, any_frozen) {
            continue;
        }
        let mut found = None;
        let mut is = |cx: &mut Ctx, x: TyId| match cx.ty.kind(x) {
            TyKind::Adt(d, _) if frozen.contains(d) => {
                found = Some(*d);
                true
            }
            _ => false,
        };
        if !holds_by(cx, t, &mut is, &mut FxHashSet::default()) {
            continue;
        }
        let Some((d, names)) = found.and_then(|d| cx.adt(d).map(|a| (d, a))).map(|(d, a)| {
            let names = (a.fields.iter()).map(|f| f.name.clone());
            (d, names.collect::<Vec<String>>())
        }) else {
            continue;
        };
        let plain = cx.ty.intern(TyKind::Adt(d, vec![]));
        // A freezable object type's objects keep a frozen mark, which the write glue of `any`
        // tests (`crate::freezable`): only another write stays an error.
        let marked = Some(plain).filter(|&ft| cx.may_be_freezable(ft));
        let hit = writes.iter().find(|w| {
            (w.name.is_empty() || names.contains(&w.name))
                && (w.dynamic
                    || w.ty.is_none_or(|ty| {
                        cx.class_of(ty).is_none() && seen_as(cx, ty, plain, seen, view_casts)
                    }))
                && w.iface.is_none_or(|i| reach.reaches(cx, plain, i))
                // A field write of the type tests the mark (`FnCx::frozen_write_check`). One of
                // another object type reaches the object only through a typed proxy or a view, whose
                // write goes through `any` and tests it (velt_vir `any_view.rs`, `any_set.rs`): only in
                // a program that makes some; elsewhere the conversion copies the object.
                && !marked.is_some_and(|ft| {
                    w.dynamic
                        || (w.checkable
                            && w.ty.is_none_or(|t| match related(cx, t, ft)
                                || (cx.has_type_params(t) && instance_shaped(cx, t, &names))
                            {
                                true => cx.may_be_freezable(t),
                                false => views,
                            }))
                })
        });
        // The writes let through are tested from the next round on: the type (and those sharing
        // its storage, `close_over_views`) becomes freezable.
        if let (None, Some(ft)) = (hit, marked) {
            // One through `any` may add a key the type lacks, which a frozen object refuses too.
            let written = writes.iter().any(|w| {
                w.dynamic || (w.checkable && (w.name.is_empty() || names.contains(&w.name)))
            });
            if defines || written {
                freezable.push(ft);
                // Those of generic code (`x: Box<T>`) are tested as that type's.
                for t in writes.iter().filter_map(|w| w.ty.filter(|_| w.checkable)) {
                    if cx.has_type_params(t)
                        && instance_shaped(cx, t, &names)
                        && !freezable.contains(&t)
                    {
                        freezable.push(t);
                    }
                }
            }
        }
        if let Some(w) = hit {
            let what = match w.name.is_empty() {
                true => "a field through `any`".to_string(),
                false => format!("field `{}`", cx.shown_name(&w.name)),
            };
            let other = match (marked, w.ty) {
                (Some(ft), Some(t)) if w.checkable && !w.dynamic => !related(cx, t, ft),
                _ => false,
            };
            let why = match other {
                // Converted to an unrelated object type, the object is copied (no view of it,
                // `crate::view_refusal`): the write would reach the copy.
                true => format!(
                    "a value of `{}` converted from it is a copy in Velt, the object itself in Node",
                    cx.display(w.ty.unwrap_or(plain))
                ),
                false => unchecked(cx, w, marked.is_some()),
            };
            cx.error(
                Diagnostic::error(
                    format!("an `Object.freeze` result converted to a dynamic type, in a program that assigns {what}, is not supported yet"),
                    span,
                )
                .with_label(w.span, "assigned here")
                .with_note(format!("Node refuses a write to a frozen object; {why}: pass it where a `Readonly<T>` is expected")),
            );
        }
    }
    crate::freezable::close_over_views(cx, &freezable);
}

/// Why write `w` of a frozen object is refused: what Velt doesn't test a frozen mark at yet, for
/// an object of a type that carries the mark (`marked`, `crate::freezable`) or not.
fn unchecked(cx: &mut Ctx, w: &Write, marked: bool) -> String {
    let not_yet = match (marked, w.ty) {
        (false, _) => {
            return "Velt tests a frozen mark only on objects of object types without type parameters".into()
        }
        (true, None) => "a write through an interface or a type parameter".to_string(),
        (true, Some(t)) if matches!(cx.ty.kind(t), TyKind::Dyn(..)) => {
            format!("a write through an interface (`{}`)", cx.display(t))
        }
        (true, Some(_)) if !w.checkable => "a write into what one of its fields holds".to_string(),
        (true, Some(_)) => "a write of a field of an object type with type parameters".to_string(),
    };
    format!("Velt tests a frozen mark at a write `o.f = v` of an object type and at a write through `any`, not yet at {not_yet}")
}

/// May an object of type `ft` converted to a dynamic type be written through a value of object
/// type `u`: one sharing its storage, a dynamic value converted to `u` (or to a type whose
/// conversion converts parts to it, [`converts_by`]), or a cast making a view
/// (`Copies::view_casts`)?
fn seen_as(
    cx: &mut Ctx,
    u: TyId,
    ft: TyId,
    seen: &[(TyId, Span, Seen)],
    view_casts: &[ViewCast],
) -> bool {
    if related(cx, u, ft) || view_casts.iter().any(|v| related(cx, v.to, u)) {
        return true;
    }
    // A write of generic code (`x: Box<T>`) is one of an instance's fields.
    let generic: Option<Vec<String>> = match *cx.ty.kind(u) {
        TyKind::Adt(d, _) if cx.has_type_params(u) => {
            (cx.adt(d)).map(|a| a.fields.iter().map(|f| f.name.clone()).collect())
        }
        _ => None,
    };
    seen.iter().any(|&(t, _, how)| {
        let mut is = |cx: &mut Ctx, x: TyId| {
            matches!(cx.ty.kind(x), TyKind::Param(_))
                || related(cx, x, u)
                || generic
                    .as_ref()
                    .is_some_and(|names| instance_shaped(cx, x, names))
        };
        how == Seen::FromDynamic && converts_by(cx, t, &mut is, &mut FxHashSet::default())
    })
}

/// Does a dynamic value converted to `t` convert a value to a type `is` accepts: `t` itself, or
/// a type its conversion converts parts to (an array's elements, a record's values, an object's
/// fields, a union's members)? A class instance is converted to its exact class (one of other type
/// arguments is a `TypeError`, velt_vir `any_unbox_slow.rs`), so what it holds is never converted.
fn converts_by(
    cx: &mut Ctx,
    t: TyId,
    is: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
    seen: &mut FxHashSet<TyId>,
) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if is(cx, t) {
        return true;
    }
    if cx.class_of(t).is_some() {
        return false;
    }
    if let Some(base) = cx.brand_base(t) {
        return converts_by(cx, base, is, seen);
    }
    let kind = cx.ty.kind(t).clone();
    let mut parts = crate::types::contents(&kind);
    if let Some(members) = cx.union_members(t) {
        parts.extend(members);
    }
    if let TyKind::Adt(d, args) = kind {
        let fields: Vec<TyId> = (cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().map(|f| f.ty))
            .collect();
        parts.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
    }
    parts.into_iter().any(|p| converts_by(cx, p, is, seen))
}

/// The types that a dynamic value in a field of an object cast to one of `targets` is converted to, with
/// those of its parts ([`converts_by`]).
pub(crate) fn held_by_fields(cx: &mut Ctx, targets: &[TyId]) -> FxHashSet<TyId> {
    let mut held = FxHashSet::default();
    for &t in targets {
        for (_, field, _) in cx.view_fields(t).into_iter().flatten() {
            converts_by(cx, field, &mut |_, _| false, &mut held);
        }
    }
    held
}

/// Is a value holding frozen object `f` converted to a dynamic type?
fn made_dynamic(cx: &mut Ctx, f: &Frozen, seen: &[(TyId, Span, Seen)]) -> bool {
    let mut is = |cx: &mut Ctx, x: TyId| related(cx, x, f.from) || related(cx, x, f.to);
    // What one value's type holds none of is not looked at for the next.
    let mut looked = FxHashSet::default();
    (seen.iter()).any(|&(t, _, how)| {
        matches!(how, Seen::Dynamic(_)) && holds_by(cx, t, &mut is, &mut looked)
    })
}

/// Does the program see as `any` a value that holds one of an instance-shaped type
/// (`instance_shaped`)?
fn dynamic_shaped(cx: &mut Ctx, seen: &[(TyId, Span, Seen)], names: &[String]) -> bool {
    let mut is = |cx: &mut Ctx, x: TyId| instance_shaped(cx, x, names);
    let mut looked = FxHashSet::default();
    (seen.iter()).any(|&(t, _, how)| {
        matches!(how, Seen::Dynamic(_)) && holds_by(cx, t, &mut is, &mut looked)
    })
}

/// Is write `w` one a frozen mark is tested at, on a freezable type: a field assignment of the
/// type (`FnCx::frozen_write_check`), or a write through `any` or a record view, whose glue tests
/// it (`velt_vir` `any_set.rs`)?
fn checked_write(w: &Write) -> bool {
    w.dynamic || w.checkable
}

/// `frozen` with `Object.freeze(x)` of an interface value `x` given as one record per type
/// implementing the interface (or one extending it), seen as the interface: the objects `x` may
/// be. Such a value carries no frozen mark, so any write reaching one of them is an error
/// (`check_frozen`); an interface nothing implements freezes nothing. The writes followed are
/// those of object types and through interfaces, which are all the writes of an object type or
/// of a literal with methods (whose own type is hidden: its methods see `this` as the
/// interface). A class's or a struct's own field writes are not followed, so freezing an
/// interface one of them implements is refused here.
fn implementations(cx: &mut Ctx, frozen: &[Frozen]) -> Vec<Frozen> {
    let mut out = vec![];
    for f in frozen {
        let TyKind::Dyn(i, _) = *cx.ty.kind(f.from) else {
            out.push(f.clone());
            continue;
        };
        // `Object.isFrozen` of a value of this interface, or of one related to it, answers
        // `false` (`body::expr::object_frozen`): with no mark to read, it couldn't tell.
        let asked = (cx.objects.is_frozen_types.clone().into_iter()).find(|&t| {
            matches!(*cx.ty.kind(t), TyKind::Dyn(j, _)
                if j == i || cx.iface_extends_def(j, i, 0) || cx.iface_extends_def(i, j, 0))
        });
        if let Some(t) = asked {
            let (shown, asked) = (cx.display(f.to), cx.display(t));
            cx.error(
                Diagnostic::error(format!("`Object.freeze` of a `{shown}`, in a program that asks `Object.isFrozen` of a `{asked}`, is not supported yet"), f.span)
                    .with_note("Velt keeps no frozen mark on an interface value, so `Object.isFrozen` can't tell a frozen one: freeze an object literal, `Object.freeze({ ... })`, or use a `Readonly<T>` type"),
            );
            continue;
        }
        let impls: Vec<(TyId, crate::hir::DefId)> = (cx.impls.iter().filter(|m| cx.loads_impl(m)))
            .map(|m| (m.ty, m.iface))
            .collect();
        let mut types: Vec<TyId> = vec![];
        let mut unfollowed: Option<TyId> = None;
        for (t, j) in impls {
            if !(j == i || cx.iface_extends_def(j, i, 0)) || types.contains(&t) {
                continue;
            }
            let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
                continue;
            };
            // An adapter of an object made at `never` is there in case one is converted
            // (`iface_adapt_never`): no reason to refuse, and its fields aren't written through an
            // `any` (velt_vir `never_seen.rs`).
            if crate::body::expr::is_never_adapter(cx, d) {
                continue;
            }
            // `body::expr::iface_object`'s hidden type of a literal with methods, `I literal` (a
            // name no declared type has; a struct, or a class once its fields are written).
            let literal = cx.adt(d).is_some_and(|a| a.name.ends_with(" literal"));
            match cx.is_object_type(t) || literal {
                true => types.push(t),
                false => unfollowed = unfollowed.or(Some(t)),
            }
        }
        if let Some(t) = unfollowed {
            let (shown, by) = (cx.display(f.to), cx.display(t));
            cx.error(
                Diagnostic::error(format!("`Object.freeze` of a `{shown}` is not supported yet"), f.span)
                    .with_note(format!("Node throws a `TypeError` when a frozen object's field is written, and Velt doesn't follow the writes of `{by}`, which implements `{shown}`: freeze an object literal, `Object.freeze({{ ... }})`, or use a `Readonly<T>` type")),
            );
            continue;
        }
        out.extend(types.into_iter().map(|t| Frozen {
            from: t,
            ..f.clone()
        }));
    }
    out
}

/// `f` with an `Object.freeze` result where a union is expected seen as the union's member of
/// the frozen object's own type, when it has one (`object_copies::related`): the union holds that
/// object itself, so it is written, and keeps its frozen mark, as that member. Also a union in an
/// option (`A | B | null`). Without one, `f`.
fn union_member(cx: &mut Ctx, f: &Frozen) -> Frozen {
    let union = cx.present(f.to);
    let held = (cx.union_members(union).into_iter().flatten()).find(|&m| related(cx, m, f.from));
    Frozen {
        to: held.unwrap_or(f.to),
        ..f.clone()
    }
}

/// The type of the new object (`fresh_returns::fresh_value`: an object literal, `new`, …) the
/// `const` local `l` of function `d` (`Copies::defines`) is initialized with; a conversion to an
/// interface or `any` keeps the object, so its type is the converted value's.
fn new_object_type(cx: &Ctx, d: DefId, l: LocalId) -> Option<TyId> {
    let Some(Some(crate::hir::Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return None;
    };
    struct Init(LocalId, Option<Expr>);
    impl VisitMut for Init {
        fn stmt(&mut self, s: &mut crate::hir::Stmt) {
            if let crate::hir::StmtKind::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                if *local == self.0 {
                    self.1 = Some(e.clone());
                }
            }
        }
    }
    let mut body = f.body.block.clone();
    let mut init = Init(l, None);
    visit::block(&mut body, &mut init);
    let mut e = init.1?;
    if !crate::fresh_returns::fresh_value(cx, &e) {
        return None;
    }
    while let crate::hir::ExprKind::ToDyn { expr, .. } | crate::hir::ExprKind::Upcast(expr) = e.kind
    {
        e = *expr;
    }
    Some(e.ty)
}

/// Frozen objects seen as a type whose fields can be written (`Copies::frozen`): an
/// `Object.freeze` result where such a type is expected (`const d: Desc = Object.freeze({ ... })`),
/// or `Object.freeze(x)` of a value made before. Node throws when a frozen object's field is
/// written. A field write `o.f = v` of an object type without type parameters makes the type
/// freezable (`crate::freezable`): its objects keep a frozen mark the write tests. Any other
/// write of a field of that name on a value of either type is an error: through a type parameter
/// (which may be either), through an interface either type is converted to (`crate::frozen_reach`),
/// through `any` when a value holding one becomes an `any`, `Object.assign`, or a write of a
/// generic object type's field.
pub(crate) fn check_frozen(
    cx: &mut Ctx,
    frozen: &[Frozen],
    seen: &[(TyId, Span, Seen)],
    writes: &[Write],
    defines: &[crate::object_copies::Define],
) {
    let mut found = vec![];
    let mut reach = Reach::default();
    let frozen = implementations(cx, frozen);
    // A generic body asks `Object.isFrozen` of a type parameter's value (#5092): which types
    // reach it isn't followed, so every type `Object.freeze` is given keeps the mark, a frozen
    // literal's own type too (`Object.freeze({ ... })`, whose answer outside generics is known).
    let generic_asked =
        (cx.objects.is_frozen_types.clone().into_iter()).any(|t| cx.has_type_params(t));
    if generic_asked {
        let mut literals: Vec<crate::hir::DefId> = cx.objects.frozen_defs.iter().copied().collect();
        literals.sort_unstable();
        for d in literals {
            let t = cx.ty.intern(TyKind::Adt(d, vec![]));
            if cx.may_be_freezable(t) {
                found.push(t);
            }
        }
    }
    literals_in_generics(cx, writes, &mut found);
    // `Object.freeze(x)` of an interface value (`implementations`), whose mark `Object.freeze`
    // sets through the value: only where every type implementing the interface keeps one.
    let mut marked_ifaces: FxHashSet<Span> = FxHashSet::default();
    let mut unmarked: FxHashSet<Span> = FxHashSet::default();
    for f in &frozen {
        if !matches!(cx.ty.kind(f.to), TyKind::Dyn(..)) {
            continue;
        }
        match cx.marked_literal(f.from) || cx.may_be_freezable(f.from) {
            true => marked_ifaces.insert(f.span),
            false => unmarked.insert(f.span),
        };
    }
    marked_ifaces.retain(|s| !unmarked.contains(s));
    let mut found_ifaces: FxHashSet<Span> = FxHashSet::default();
    // The brands defined on a `const` local holding a new object: they write that object only,
    // whose type stays the one it was made with however it is held, so they reach a frozen
    // object only of a type related to that one.
    let own: Vec<(Span, TyId)> = (defines.iter())
        .filter_map(|&(s, _, at)| {
            let (d, l) = at?;
            new_object_type(cx, d, l).map(|t| (s, t))
        })
        .collect();
    let mut found_peers: Vec<TyId> = vec![];
    for f in &frozen {
        let f = &union_member(cx, f);
        // The brands defined on the frozen `const` local before the freeze: they define the
        // property of the object before Node freezes it (`const cell = { … };
        // Object.defineProperty(cell, KEY, …); Object.freeze(cell)`).
        let before: Vec<Span> = match f.place {
            Some(decl) => (defines.iter())
                .filter(|&&(s, d, _)| d == decl && s.file == f.span.file && s.lo < f.span.lo)
                .map(|&(s, ..)| s)
                .collect(),
            None => vec![],
        };
        let names: Vec<String> = match cx.ty.kind(f.from).clone() {
            TyKind::Adt(d, _) => (cx.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|x| x.name.clone()))
                .collect(),
            _ => continue,
        };
        // A value of an object type whose values reach `Object.isFrozen` keeps a mark
        // (`crate::freezable`). So does the object of a literal with methods frozen as its
        // interface value (`implementations`), which only its interface and `any` write: a write
        // through `any` tests the mark, one through the interface stays an error.
        let iface = matches!(cx.ty.kind(f.to), TyKind::Dyn(..));
        let freezable = match iface {
            true => marked_ifaces.contains(&f.span),
            false => cx.may_be_freezable(f.from) && cx.may_be_freezable(f.to),
        };
        let marked: &[TyId] = match iface {
            true => std::slice::from_ref(&f.from),
            false => &[f.from, f.to],
        };
        let peers = match freezable && !iface && cx.sees_through_objects() {
            true => crate::freezable::frozen_peers(cx, f.from, seen),
            false => vec![],
        };
        let is_peer = |cx: &mut Ctx, t: TyId| peers.iter().any(|&p| related(cx, t, p));
        let peer_asked = (cx.objects.is_frozen_types.clone().into_iter()).any(|t| is_peer(cx, t));
        let peer_written = peer_asked
            || (writes.iter()).any(|w| {
                // Of any field: the object may have some that the frozen type doesn't name.
                checked_write(w)
                    && match w.ty {
                        Some(t) => is_peer(cx, t),
                        None => !peers.is_empty(),
                    }
            });
        if peer_written {
            found.extend(marked);
        }
        // Of a generic type, asked of a type of an instance's shape too (below).
        let generic_shape = cx.has_type_params(f.from);
        let asked = generic_asked
            || (cx.objects.is_frozen_types.clone().into_iter()).any(|t| {
                related(cx, t, f.from)
                    || related(cx, t, f.to)
                    || (generic_shape && instance_shaped(cx, t, &names))
            });
        if freezable && (asked || peer_written) {
            found_peers.extend(&peers);
        }
        if freezable && asked {
            found.extend(marked);
            found_ifaces.extend(iface.then_some(f.span));
        }
        // A frozen object of a type with type parameters (a literal made in a generic function)
        // is seen, as `any` or as the type it converts to, as its instances, which `related`
        // doesn't match to it (#5021): a write may reach it through a type that may be one of
        // them (`instance_shaped`: an object type with the same fields), or through `any` where
        // a value of such a type is seen as `any`. Its instances keep the mark such a write
        // tests (`crate::freezable`).
        let generic = cx.has_type_params(f.from);
        // So may a write in generic code (`x: Box<T>`, `x.tag = t`), of a frozen `Box<number>`.
        let shaped = |cx: &mut Ctx, t: TyId| {
            (generic || cx.has_type_params(t)) && instance_shaped(cx, t, &names)
        };
        let mut dynamic_instance: Option<bool> = None;
        let mut dynamic: Option<bool> = None;
        let mut hits = writes.iter().filter(|w| {
            !before.contains(&w.span)
                && !own
                    .iter()
                    .any(|&(s, t)| s == w.span && !related(cx, t, f.from))
                // One through `any` may add a key the type lacks, which the mark refuses too.
                && (w.name.is_empty() || names.contains(&w.name) || (w.dynamic && freezable))
                && w.ty
                    .is_none_or(|t| shaped(cx, t) || related(cx, t, f.from) || related(cx, t, f.to))
                && (!w.dynamic
                    || *dynamic.get_or_insert_with(|| {
                        made_dynamic(cx, f, seen) || (freezable && crate::freezable::made_of_dynamic(cx, f, seen))
                    })
                    || (generic
                        && *dynamic_instance
                            .get_or_insert_with(|| dynamic_shaped(cx, seen, &names))))
                && w.iface
                    .is_none_or(|i| reach.reaches(cx, f.from, i) || reach.reaches(cx, f.to, i))
        });
        // Writes the next round tests against the mark make the type freezable; another write
        // (through `any`, a type parameter, `Object.assign`, …) stays an error.
        let mut checked = false;
        // The types they are of, where that isn't the frozen one's: it is tested as those.
        let mut written: Vec<TyId> = vec![];
        let hit = hits.find(|w| match freezable && checked_write(w) {
            true => {
                checked = true;
                written.extend(w.ty.filter(|t| !marked.contains(t)));
                false
            }
            false => true,
        });
        let Some(w) = hit else {
            // `Object.defineProperty` and the like change the object behind the `any` too.
            let defines = freezable && cx.changes_records_otherwise();
            let defined = defines && crate::freezable::made_of_dynamic(cx, f, seen);
            if checked || defined {
                found_peers.extend(&peers);
                found.extend(marked);
                for t in written {
                    if cx.may_be_freezable(t) && cx.has_type_params(t) && !found.contains(&t) {
                        found.push(t);
                    }
                }
                found_ifaces.extend(iface.then_some(f.span));
            }
            continue;
        };
        let what = match w.name.is_empty() {
            true => "a field whose name it knows only at run time".to_string(),
            false => format!("field `{}`", cx.shown_name(&w.name)),
        };
        let shown = cx.display(f.to);
        let as_iface = matches!(cx.ty.kind(f.to), TyKind::Dyn(..));
        let why = match (as_iface, as_iface && cx.may_be_freezable(f.from)) {
            (true, true) => format!("Velt tests a frozen mark on an object seen as its object type, not yet on one seen as an interface (`{shown}`)"),
            // An interface value frozen as it is (`implementations`): its objects carry no mark.
            (true, false) => format!("Velt keeps no frozen mark on an interface value (`{shown}`)"),
            (false, _) => unchecked(cx, w, freezable),
        };
        let d = match f.existing {
            true => Diagnostic::error(
                format!("`Object.freeze` of a `{shown}`, in a program that assigns {what}, is not supported yet"),
                f.span,
            )
            .with_note(format!("Node throws a `TypeError` when a frozen object's field is written; {why}: freeze an object literal, `Object.freeze({{ ... }})`, or use a `Readonly<T>` type")),
            false => Diagnostic::error(
                format!("an `Object.freeze` result where a `{shown}` is expected, in a program that assigns {what}, is not supported yet"),
                f.span,
            )
            .with_note(format!("Node throws a `TypeError` when a frozen object's field is written; {why}: pass it where a `Readonly<T>` is expected")),
        };
        cx.error(d.with_label(w.span, "assigned here"));
    }
    // Every type implementing an interface whose value is frozen keeps the mark together.
    found.extend(
        (frozen.iter())
            .filter(|f| {
                found_ifaces.contains(&f.span) && matches!(cx.ty.kind(f.to), TyKind::Dyn(..))
            })
            .map(|f| f.from),
    );
    crate::freezable::close_over_views(cx, &found);
    crate::freezable::found_peers(cx, &found_peers);
    crate::freezable::finish(cx);
}

/// A record cast of a type a cast makes a view of another object: a write to that object's own type
/// would not show as a write to the record's source.
pub(crate) fn check_record_sources(cx: &mut Ctx, copies: &[Copy], view_casts: &[ViewCast]) {
    for c in copies.iter().filter(|c| c.record) {
        if view_casts.iter().any(|v| related(cx, c.from, v.to)) {
            let (from, to) = (cx.display(c.from), cx.display(c.to));
            cx.error(
                Diagnostic::error(
                    format!("a value of type `{from}` converts to `{to}` by copying its fields, and a cast in this program makes a `{from}` a view of another object, whose writes the record would not see"),
                    c.span,
                )
                .with_note("build the record with the fields you need (`{ a: x.a }`)"),
            );
        }
    }
}

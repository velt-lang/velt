//! `instanceof` downcasts: a value of a base class (or an interface value) tested for a
//! subclass (or an implementing class). The test is `PatKind::InstanceOf`, a check of the
//! dynamic class (lowering compares the class id in the object's vtable with the range of ids
//! of the class and its subclasses); a local that passed it reads as the subclass
//! (`ExprKind::Downcast`, flow narrowing in `body::narrow`).
//!
//! The narrowed type keeps the static type's type arguments: a `Base<i64>` tested for
//! `class Derived<T> extends Base<T>` is a `Derived<i64>`. A generic class whose type
//! arguments do not follow from the tested type cannot be narrowed to, except where those it
//! leaves open are *erased* ([`FnCx::erased_args`]): each has a default, and no field, base or
//! override depends on them, so every instantiation of the class has one layout and one vtable, and an instance of
//! any of them reads safely as the class at `any`, as `tsc` narrows (std's `CustomEvent<T>`,
//! which keeps its `detail` as an `any`: `e instanceof CustomEvent` on an `Event` is a
//! `CustomEvent<any>`).

use velt_common::{Diagnostic, Span};

use crate::body::places::set_place_mode;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, DefId, LocalId, PatKind as P, TyId, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::units::asked::Question;

/// How a (non-null) value of some type relates to a class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Instance {
    /// Always an instance (the class itself or one of its subclasses).
    Yes,
    /// An instance when its dynamic class is: tested at run time; narrows to this type.
    Maybe(TyId),
    /// Never an instance.
    No,
}

impl FnCx<'_, '_> {
    /// How a value of type `t` relates to class `class`; `Err`: `class` is generic and its type
    /// arguments do not follow from `t`, so there is no type to narrow to.
    pub(crate) fn instance_kind(&mut self, t: TyId, class: DefId) -> Result<Instance, ()> {
        if self.cx.is_instance_of(t, class) {
            return Ok(Instance::Yes);
        }
        let n = self.cx.adt(class).map_or(0, |a| a.generics.len());
        // `any` / `unknown` tested for a generic class: its type arguments are known only at
        // run time, so the value stays dynamic (`dynamic_narrow`).
        if let Some(any) = self.dynamic_generic_instance(t, n > 0) {
            return Ok(Instance::Maybe(any));
        }
        let params: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let own = self.cx.ty.intern(TyKind::Adt(class, params));
        let mut from_class = None;
        let pattern = match self.cx.ty.kind(t).clone() {
            TyKind::Adt(d, _) if self.cx.class_of(t).is_some() => {
                if !self.cx.class_extends(class, d) {
                    return Ok(Instance::No);
                }
                from_class = Some(d);
                self.ancestor_type(own, d)
            }
            TyKind::Dyn(i, _) => {
                if !self.class_tree_implements(class, i) {
                    return Ok(Instance::No);
                }
                if n == 0 {
                    return Ok(Instance::Maybe(own));
                }
                match self.cx.impl_args(own, i) {
                    Some(args) => Some(self.cx.ty.intern(TyKind::Dyn(i, args))),
                    None => None,
                }
            }
            _ => return Ok(Instance::No),
        };
        let Some(pattern) = pattern else {
            return self.caught_generic(t);
        };
        let mut slots = vec![None; n];
        if !self.cx.match_ty(pattern, t, &mut slots) {
            return Ok(Instance::No);
        }
        if slots.iter().any(Option::is_none) && !self.erased_args(class, from_class, &mut slots) {
            return self.caught_generic(t);
        }
        Ok(Instance::Maybe(self.cx.subst_known(own, &slots)))
    }

    /// A caught error (`t`) tested for a generic class: which instance it is of is known only when it
    /// runs, so where the test holds it is an `any`, as an `any` so tested is.
    fn caught_generic(&mut self, t: TyId) -> Result<Instance, ()> {
        match self.is_plain_error(t) {
            true => self.any_ty().map(Instance::Maybe).ok_or(()),
            false => Err(()),
        }
    }

    /// `x as C` of a local `x` of a base class of class `C` (`target`, with its type
    /// arguments), as TypeScript allows it: `x instanceof C ? x : panic`, checked at run time as
    /// the other narrowing assertions are (`type assertion failed`). `C`'s type arguments are
    /// those `x`'s type gives it, or any when they are erased ([`Self::erased_args`]); `None`
    /// for any other assertion.
    pub(super) fn class_downcast_cast(
        &mut self,
        expr: &velt_syntax::ast::Expr,
        target: TyId,
        want: crate::body::Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let (class, args) = self.cx.class_of(target)?;
        let velt_syntax::ast::ExprKind::Ident(id) =
            &super::object_builtins::strip_parens(expr).kind
        else {
            return None;
        };
        let l = self.lookup_local(&id.name, id.span)?;
        // The type the local has here: narrowed by `instanceof` or a guard, the tests below see
        // that one, not the declared type.
        let from = match self.peek_ty(expr) {
            Some(t) => t,
            None => self.local_ty(l),
        };
        let from_class = match self.cx.class_of(from) {
            Some((d, _)) if d != class && self.cx.class_extends(class, d) => d,
            _ => return None,
        };
        let Ok(Instance::Maybe(narrowed)) = self.instance_kind(from, class) else {
            return None;
        };
        if narrowed != target {
            let mut open = vec![None; args.len()];
            if !self.erased_args(class, Some(from_class), &mut open) {
                return None;
            }
        }
        let test = self.expr(expr, None, crate::body::Want::Borrow);
        let cond = self.class_test(test, class, span)?;
        // The local stays usable after the cast, as after `instanceof`: a value taken is a
        // share of it, not a move.
        let value = self.expr(expr, None, crate::body::Want::Borrow);
        let value = self.downcast_value(value, l, want, span);
        let then = self.mk(hir::ExprKind::Downcast(Box::new(value)), target, span);
        let name = self.cx.display(target);
        let held = self.expr(expr, None, crate::body::Want::Borrow);
        let els = self.not_downcast(&name, held, span);
        let kind = hir::ExprKind::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        Some(self.mk(kind, target, span))
    }

    /// `e as C` of a checked value `h` of an interface type that class `C` (`target`)
    /// implements, or one of its subclasses, as TypeScript allows it (#4015): `h` is bound to a
    /// temporary, then `tmp instanceof C ? tmp : panic`, checked at run time as
    /// [`Self::class_downcast_cast`] checks a base class's local (`type assertion failed`). The
    /// operand may be any expression (`f.step(1).step(2) as Counter`). `Err` with `h` for any
    /// other assertion.
    pub(super) fn iface_class_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((class, _)) = self.cx.class_of(target) else {
            return Err(h);
        };
        if !matches!(self.cx.ty.kind(h.ty), TyKind::Dyn(..)) || self.cx.dynamic(h.ty).is_some() {
            return Err(h);
        }
        match self.instance_kind(h.ty, class) {
            Ok(Instance::Maybe(narrowed)) if narrowed == target => {}
            _ => return Err(h),
        }
        Ok(self.tested_downcast(h, &[(class, target)], target, span))
    }

    /// A value `h` of a base class of class `C` (`target`) as a `C`, checked as
    /// [`Self::iface_class_cast`] checks an interface value: any value but a local, which
    /// [`Self::class_downcast_cast`] takes (`make() as Sub`, `o.base as Sub`, `m.get(k) as Sub`
    /// once it is there, #6001), and an element of a tuple with an array rest whose array holds
    /// the base class (`readonly [Animal, ...Dog[]]`, #4885). `C` may be a union of subclasses
    /// too, as in [`Self::class_union_downcast`]. A place stays usable, as after
    /// `instanceof`. `Err` with `h` for any other value.
    pub(super) fn base_class_value_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((from, _)) = self.cx.class_of(h.ty) else {
            // `v as Sub` of a `boolean | Base` (`c && base`): the base class value it holds.
            let member = (self.cx.union_members(h.ty).unwrap_or_default().into_iter())
                .filter(|&m| self.cx.class_of(m).is_some())
                .collect::<Vec<_>>();
            let [member] = member[..] else {
                return Err(h);
            };
            let from = self.cx.class_of(member).map(|(d, _)| d);
            if from.is_none_or(|d| self.subclass_members(member, d, target).is_none()) {
                return Err(h);
            }
            let held = self.narrowing_assertion(h, member, span)?;
            return self.base_class_value_cast(held, target, span);
        };
        let Some(classes) = self.subclass_members(h.ty, from, target) else {
            return Err(h);
        };
        let h = self.share_if_place(h);
        Ok(self.tested_downcast(h, &classes, target, span))
    }

    /// `e as T` of a value `h` of a class that is no variable (`make() as B`, `xs[0] as B`, `o.a as
    /// B`, #5632), where `T` is a subclass or a union of some, checked at run time as such a cast
    /// of a variable: `h` is bound to one, another reference to it, so a field or an element stays
    /// where it is. A nothing that `T` has too stays (`o.a as B | null`).
    pub(super) fn any_base_class_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let core = |s: &Self, t: TyId| s.cx.ty.core(t).unwrap_or(t);
        let (from, to) = (core(self, h.ty), core(self, target));
        let kept = match (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(target)) {
            (None, _) => true,
            (Some(n), Some(m)) => n == m || m == hir::Nothing::Both,
            (Some(_), None) => false,
        };
        if !kept || !self.casts_down(from, to) {
            return Err(h);
        }
        let h = self.share_if_place(h);
        let mut cast = |s: &mut Self, v: hir::Expr| {
            let down = s.with_temp("<cast>", v, span, span, |s, v| {
                (s.class_downcast_cast(v, to, Want::Move, span))
                    .or_else(|| s.class_union_downcast(v, to, Want::Move, span))
                    .unwrap_or_else(|| s.error_expr(span))
            });
            s.try_coerce(down, target)
        };
        match self.cx.ty.nothing_of(h.ty) {
            Some(_) => self.by_state_with(h, target, None, &mut cast),
            None => cast(self, h),
        }
    }

    /// Is `to` a subclass of class `from` that a value of it can be tested for, or a union of
    /// such?
    fn casts_down(&mut self, from: TyId, to: TyId) -> bool {
        let Some((from_class, _)) = self.cx.class_of(from) else {
            return false;
        };
        let union = self.cx.union_members(to);
        let one = union.is_none();
        union.unwrap_or_else(|| vec![to]).into_iter().all(|m| {
            let Some((class, args)) = self.cx.class_of(m) else {
                return false;
            };
            if class == from_class || !self.cx.class_extends(class, from_class) {
                return false;
            }
            match self.instance_kind(from, class) {
                Ok(Instance::Maybe(narrowed)) if narrowed == m => true,
                Ok(Instance::Maybe(_)) if one => {
                    self.erased_args(class, Some(from_class), &mut vec![None; args.len()])
                }
                _ => false,
            }
        })
    }

    /// The class `target` is, or those of the union it is, each with its type: when each is a
    /// subclass of `from`, the class of type `ty`, which `instanceof` narrows `ty` to.
    fn subclass_members(
        &mut self,
        ty: TyId,
        from: DefId,
        target: TyId,
    ) -> Option<Vec<(DefId, TyId)>> {
        let members = (self.cx.union_members(target)).unwrap_or_else(|| vec![target]);
        let mut classes = vec![];
        for m in members {
            let (class, _) = self.cx.class_of(m)?;
            let narrows = class != from
                && self.cx.class_extends(class, from)
                && self.instance_kind(ty, class) == Ok(Instance::Maybe(m));
            if !narrows {
                return None;
            }
            classes.push((class, m));
        }
        Some(classes)
    }

    /// What a failed assertion of `held` (a borrowed read) to the type shown as `name` does: an error
    /// keeps the one it was as its `cause`, with one error type for all, where a `catch` takes
    /// what it throws; any other stops with the message (velt_vir throws that one too).
    fn not_downcast(&mut self, name: &str, held: hir::Expr, span: Span) -> hir::Expr {
        let msg = format!("type assertion failed: the value is not of type `{name}`");
        let never = self.cx.ty.never;
        let error = crate::error_message::error_class(self.cx, held.ty).is_some();
        if error && crate::throws::common::common().types {
            let m = self.str_lit(&msg, span);
            let held = self.share_borrowed(held);
            // No clause has to name it: the check is one TypeScript doesn't make.
            self.cx.hidden_throws.insert(span);
            return hooks::error_not_as(ty::Str::of(m), ty::Error::of(held))
                .emit(self, never, span);
        }
        let m = self.str_lit(&format!("TypeError: {msg}"), span);
        self.intrinsic(hir::Intrinsic::Panic, vec![m], never, span)
    }

    /// `h` bound to a temporary, then `tmp instanceof C ? tmp : panic` (`type assertion failed`)
    /// for each class `C` of `classes`, whose type is `target` or a member of it.
    fn tested_downcast(
        &mut self,
        h: hir::Expr,
        classes: &[(DefId, TyId)],
        target: TyId,
        span: Span,
    ) -> hir::Expr {
        let (ty, hspan) = (h.ty, h.span);
        let tmp = self.new_local("<cast>", ty, false, hspan, crate::body::LocalKind::Temp);
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(h),
            },
            span: hspan,
        };
        let read = |s: &mut Self, mode| s.mk(hir::ExprKind::Local(tmp, mode), ty, hspan);
        let name = self.cx.display(target);
        let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
        let m = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        let mut pick = self.intrinsic(hir::Intrinsic::Panic, vec![m], never, span);
        for &(class, member) in classes.iter().rev() {
            let test = read(self, hir::UseMode::Borrow);
            let Some(cond) = self.class_test(test, class, span) else {
                return self.error_expr(span);
            };
            let value = read(self, hir::UseMode::Move);
            let down = self.mk(hir::ExprKind::Downcast(Box::new(value)), member, span);
            let kind = hir::ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(self.coerce(down, target)),
                els: Box::new(pick),
            };
            pick = self.mk(kind, target, span);
        }
        self.with_temps_value(vec![stmt], pick)
    }

    /// `x as A | B` of a local `x` of a base class of the classes `A` and `B` (each one `x`'s
    /// type narrows to by `instanceof`), as TypeScript allows it: `x instanceof A ? x : x
    /// instanceof B ? x : panic`, each arm the value as that member of the union, checked at
    /// run time as [`Self::class_downcast_cast`] checks one class. `None` for another assertion.
    pub(super) fn class_union_downcast(
        &mut self,
        expr: &velt_syntax::ast::Expr,
        target: TyId,
        want: crate::body::Want,
        span: Span,
    ) -> Option<hir::Expr> {
        self.cx.union_members(target)?;
        let velt_syntax::ast::ExprKind::Ident(id) =
            &super::object_builtins::strip_parens(expr).kind
        else {
            return None;
        };
        let l = self.lookup_local(&id.name, id.span)?;
        // The type the local has here: narrowed by `instanceof` or a guard, the tests below see
        // that one, not the declared type.
        let from = match self.peek_ty(expr) {
            Some(t) => t,
            None => self.local_ty(l),
        };
        let (from_class, _) = self.cx.class_of(from)?;
        let classes = self.subclass_members(from, from_class, target)?;
        let name = self.cx.display(target);
        let held = self.expr(expr, None, crate::body::Want::Borrow);
        let mut out = self.not_downcast(&name, held, span);
        for (class, member) in classes.into_iter().rev() {
            let test = self.expr(expr, None, crate::body::Want::Borrow);
            let cond = self.class_test(test, class, span)?;
            // The local stays usable after the cast, as after `instanceof`.
            let value = self.expr(expr, None, crate::body::Want::Borrow);
            let value = self.downcast_value(value, l, want, span);
            let down = self.mk(hir::ExprKind::Downcast(Box::new(value)), member, span);
            let then = self.coerce(down, target);
            let kind = hir::ExprKind::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(out),
            };
            out = self.mk(kind, target, span);
        }
        Some(out)
    }

    /// The value of local `l` (`value`, a read of it) a downcast at `span` hands on, used per
    /// `want`: a share when it is taken, so the local stays usable as after `instanceof`, except
    /// for a `using` local, whose value is disposed at the end of its block: taking it is a move,
    /// an error (`crate::moves`) like `return m` (#3451). The initializer of a `const` that is
    /// another name for it ([`Self::note_using_alias`]) is a share.
    fn downcast_value(
        &mut self,
        mut value: hir::Expr,
        l: LocalId,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        match want {
            Want::Move
                if self.local_kind(l) == LocalKind::Using && self.f.using_alias != Some(span) =>
            {
                set_place_mode(&mut value, UseMode::Move);
                value
            }
            Want::Move => self.share_if_place(value),
            _ => value,
        }
    }

    /// `const s = m as Sub` (also to a union of subclasses, or a `let` the function never
    /// assigns) where `m` is a `using` local: `s` is another name for `m`, declared as `using`
    /// too, so neither can be moved away and `m` is disposed at the end of its block (#3451).
    /// Notes the cast for [`Self::downcast_value`] and returns its span; `None` for any other
    /// declaration.
    pub(crate) fn note_using_alias(&mut self, v: &velt_syntax::ast::VarDecl) -> Option<Span> {
        use velt_syntax::ast::{ExprKind as E, PatternKind, VarKind};
        let init = v.init.as_ref().map(super::object_builtins::strip_parens);
        let fixed = match (&v.kind, &v.pattern.kind) {
            (VarKind::Const, _) => true,
            (VarKind::Let, PatternKind::Ident(n)) => {
                !self.f.assign_ends.contains_key(&n.name)
                    && !self.f.closure_assigned.contains_key(&n.name)
            }
            _ => false,
        };
        let alias = match init.map(|e| (e, &e.kind)) {
            Some((e, E::Cast { expr, .. })) if fixed => {
                match &super::object_builtins::strip_parens(expr).kind {
                    E::Ident(id) => self
                        .declared_local(&id.name)
                        .filter(|&l| self.local_kind(l) == LocalKind::Using)
                        .map(|_| e.span),
                    _ => None,
                }
            }
            _ => None,
        };
        self.f.using_alias = alias;
        alias
    }

    /// Fills the open `slots` of class `class` (narrowed from a value of class `from`, its
    /// direct base) with `any`, as `tsc` does, when each such parameter is erased: it has a
    /// default (`class Box<T = number>`), neither a field `class` declares nor its base type
    /// mentions it, and no subclass overrides a method
    /// of `class` (a method may take or give a `T`). Every instantiation then has the same
    /// layout and vtable, so the narrowed value is sound at any.
    fn erased_args(
        &mut self,
        class: DefId,
        from: Option<DefId>,
        slots: &mut [Option<TyId>],
    ) -> bool {
        let Some(a) = self.cx.adt(class) else {
            return false;
        };
        let base = a.base;
        if from.is_none() || base.and_then(|b| self.cx.class_of(b)).map(|c| c.0) != from {
            return false;
        }
        let mut mentioned = vec![];
        for f in &a.fields[a.own_fields_start..] {
            crate::types::collect_params(&self.cx.ty, f.ty, &mut mentioned);
        }
        if let Some(b) = base {
            crate::types::collect_params(&self.cx.ty, b, &mut mentioned);
        }
        let methods: Vec<(String, DefId)> = (a.methods.iter())
            .filter(|(_, m)| !m.is_static)
            .map(|(k, m)| (k.clone(), m.def))
            .collect();
        let overridden = (self
            .cx
            .classes_asked(Question::Subclasses(class))
            .iter()
            .copied())
        .any(|d| {
            d != class
                && self.cx.class_extends(d, class)
                && self.cx.adt(d).is_some_and(|s| {
                    methods
                        .iter()
                        .any(|(k, def)| s.methods.get(k).is_some_and(|m| m.def != *def))
                })
        });
        if overridden {
            return false;
        }
        let Some(any) = self.any_ty() else {
            return false;
        };
        let defaults = self.cx.adt_param_defaults(class);
        for (i, slot) in slots.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            // Only a parameter with a default: one without stays an error to fix (the test of
            // a class that is not generic, or one that passes its parameters on).
            if mentioned.contains(&(i as u32)) || !matches!(defaults.get(i), Some(Some(_))) {
                return false;
            }
            *slot = Some(any);
        }
        true
    }

    /// The type of the class `ancestor` in the base chain of class type `t`.
    fn ancestor_type(&mut self, t: TyId, ancestor: DefId) -> Option<TyId> {
        let mut cur = t;
        for _ in 0..64 {
            match self.cx.class_of(cur) {
                Some((d, _)) if d == ancestor => return Some(cur),
                Some(_) => cur = self.cx.base_of(cur)?,
                None => return None,
            }
        }
        None
    }

    /// Does class `class` or one of its subclasses implement interface `iface`?
    pub(super) fn class_tree_implements(&mut self, class: DefId, iface: DefId) -> bool {
        let classes: Vec<DefId> = (self
            .cx
            .classes_asked(Question::Subclasses(class))
            .iter()
            .copied())
        .filter(|&d| {
            self.cx
                .adt(d)
                .is_some_and(|a| a.kind == hir::AdtKind::Class)
                && self.cx.class_extends(d, class)
        })
        .collect();
        classes.into_iter().any(|d| {
            let n = self.cx.adt(d).map_or(0, |a| a.generics.len());
            let params: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
            let t = self.cx.ty.intern(TyKind::Adt(d, params));
            self.cx.find_impl(t, iface).is_some()
        })
    }

    /// `e instanceof C` on a value of type `sty` with class or interface parts: the test
    /// (`None` after reporting an error).
    pub(crate) fn class_test(
        &mut self,
        s: hir::Expr,
        class: DefId,
        span: Span,
    ) -> Option<hir::Expr> {
        let sty = s.ty;
        let mut alts = vec![];
        for (p, t) in self.member_patterns(sty, span) {
            let Some(t) = t else { continue };
            match self.instance_kind(t, class) {
                Ok(Instance::Yes) => alts.push(p),
                Ok(Instance::Maybe(_)) => alts.push(instance_leaf(p, class)),
                Ok(Instance::No) => {}
                // Generated code asks only whether it is one (velt/generate `genericSubclasses`).
                Err(()) if self.cx.in_generated_file(span) => alts.push(instance_leaf(p, class)),
                Err(()) => {
                    self.undetermined_args(t, class, span);
                    return None;
                }
            }
        }
        if alts.is_empty() {
            if let Some(whole) = self.assigned_whole(&s) {
                return self.class_test(whole, class, span);
            }
            self.never_instance(sty, class, span);
            return None;
        }
        let yes = match alts.len() {
            1 => alts.pop(),
            _ => Some(self.pat(P::Or(alts), sty, span)),
        };
        Some(self.bool_match(s, yes, span))
    }

    /// `s`, a union local read as the member assigned to it, as the whole union: TypeScript
    /// takes a test of it for another member's class (`const y: A | B = x as A`, then
    /// `y instanceof B`).
    fn assigned_whole(&self, s: &hir::Expr) -> Option<hir::Expr> {
        let hir::ExprKind::UnwrapVariant { expr, .. } = &s.kind else {
            return None;
        };
        let mut root = expr;
        while let hir::ExprKind::UnwrapSome(expr, _) = &root.kind {
            root = expr;
        }
        let held = matches!(root.kind, hir::ExprKind::Local(l, _) if self.holds_assigned_member(l));
        held.then(|| (**expr).clone())
    }

    /// A generic class whose type arguments `t` does not determine.
    pub(super) fn undetermined_args(&mut self, t: TyId, class: DefId, span: Span) {
        let (cn, tn) = (self.class_def_name(class), self.cx.display(t));
        // The base class or interface `t` names, how `class` relates to it, and whether it has
        // type parameters to pass on.
        let (base, relation, generic) = match (self.cx.class_of(t), self.cx.ty.kind(t)) {
            (Some((d, args)), _) => (self.class_def_name(d), "extends", !args.is_empty()),
            (None, TyKind::Dyn(_, args)) => {
                let name = tn.split('<').next().unwrap_or(&tn).to_string();
                (name, "implements", !args.is_empty())
            }
            _ => (tn.clone(), "extends", false),
        };
        let fix = if generic {
            format!(
                "test for a class that is not generic, or give `{cn}` exactly the type parameters it passes to `{base}` (`class {cn}<T> {relation} {base}<T>`)"
            )
        } else {
            format!(
                "`{base}` has no type parameters to determine those of `{cn}`; test for a class that is not generic, such as a non-generic subclass of `{cn}`"
            )
        };
        self.cx.error(
            Diagnostic::error(
                format!("`instanceof {cn}` cannot narrow a `{tn}`: the type arguments of `{cn}` do not follow from it"),
                span,
            )
            .with_note(fix),
        );
    }

    /// "this `instanceof` test is always false".
    fn never_instance(&mut self, sty: TyId, class: DefId, span: Span) {
        let cn = self.class_def_name(class);
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        let tn = self.cx.display(inner);
        let (msg, note) = if self.cx.union_def(inner).is_some() {
            (
                format!("no member of `{}` is a `{cn}`", self.cx.display(sty)),
                None,
            )
        } else if let TyKind::Dyn(..) = self.cx.ty.kind(inner) {
            (
                format!("no `{tn}` value is a `{cn}`"),
                Some(format!(
                    "neither `{cn}` nor any of its subclasses implements `{tn}`"
                )),
            )
        } else {
            (
                format!("no `{tn}` value is a `{cn}`"),
                Some(format!(
                    "`{tn}` values are instances of `{tn}` or of its subclasses, and `{cn}` is neither"
                )),
            )
        };
        let mut d = Diagnostic::error(
            format!("this `instanceof` test is always false: {msg}"),
            span,
        );
        if let Some(n) = note {
            d = d.with_note(n);
        }
        if self.is_plain_error(inner) {
            d = d.with_note(
                "a thrown value that is no `Error` is itself only in `catch (e: unknown)`",
            );
        }
        self.cx.error(d);
    }
}

/// `p` (a member pattern ending in a wildcard) with the wildcard replaced by the test for
/// `class`.
pub(crate) fn instance_leaf(p: hir::Pat, class: DefId) -> hir::Pat {
    let kind = match p.kind {
        P::Wildcard => P::InstanceOf(class),
        P::Some(inner) => P::Some(Box::new(instance_leaf(*inner, class))),
        P::Variant {
            def,
            variant,
            mut args,
        } => {
            if let Some(a) = args.pop() {
                args.push(instance_leaf(a, class));
            }
            P::Variant { def, variant, args }
        }
        k => k,
    };
    hir::Pat { kind, ..p }
}

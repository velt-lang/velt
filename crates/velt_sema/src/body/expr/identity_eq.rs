//! `a === b` between values of two object types, as TypeScript compares them when one type is
//! assignable to the other.

use crate::body::FnCx;
use crate::defs::FieldInfo;
use crate::hir::{self, DefId, TyId, TyKind};
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// Is one of `l` and `r` a union and the other a type computed from a type parameter
    /// (`T["id"]`)? Which member that is, only an instance says, so the two are compared by what
    /// they hold (#5916).
    pub(super) fn union_beside_indexed(&self, l: TyId, r: TyId) -> bool {
        let union = |t: TyId| self.cx.union_def(t).is_some();
        let indexed = |t: TyId| matches!(self.cx.ty.kind(t), TyKind::Op(..));
        (union(l) && indexed(r)) || (indexed(l) && union(r))
    }

    /// `a === b` between an interface value and a class or struct value (or a base and a
    /// subclass value) whose types overlap, as TypeScript allows (#365): the side that converts to the other's type
    /// does (an interface value points at the object itself), so the two compare by identity.
    pub(super) fn identity_operands(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
    ) -> (hir::Expr, hir::Expr) {
        // An overload set is not the function it was made from (`overload_sets.rs`).
        if self.reject_set_identity(&l, &r) {
            return (self.error_expr(l.span), self.error_expr(r.span));
        }
        let object = |s: &Self, t: TyId| {
            let t = s.cx.ty.core(t).unwrap_or(t);
            s.cx.union_def(t).is_none()
                && matches!(s.cx.ty.kind(t), TyKind::Adt(..) | TyKind::Dyn(..))
        };
        // `xs === ys` of an `unknown[]` and an `any[]`: one type (`Ctx::same_but_any_unknown`).
        if self.cx.same_but_any_unknown(r.ty, l.ty) {
            let to = l.ty;
            return match self.try_coerce(r, to) {
                Ok(r) | Err(r) => (l, r),
            };
        }
        // A record view (`Record<string, any>`) and a value of an object type it may view
        // (`view === point`, `Object.is(view, xs)`): both as `any`, where a view is its source
        // (velt_vir record_view.rs), so the view and its source are one object (#3675). A module
        // constant is reported before the conversion hides it (`check_identity`).
        if self.view_and_source(l.ty, r.ty) || self.view_and_source(r.ty, l.ty) {
            if let Some(any) = self.any_ty() {
                crate::body::pure_init::check_identity(self.cx, [&l, &r]);
                return (self.coerce(l, any), self.coerce(r, any));
            }
        }
        // Two function types: one converts to the other, and the wrapper the conversion makes
        // is the function it wraps (`hir::Program::fn_wrappers`), as in JavaScript.
        let func = |s: &Self, t: TyId| matches!(s.cx.ty.kind(t), TyKind::FnPtr { .. });
        let funcs = func(self, l.ty) && func(self, r.ty);
        // A union of classes and a class they extend (`v === base` with `v: Dog | Cat`, #6016):
        // the union converts to that class.
        let base = self.union_as_base(l.ty, r.ty);
        if let Some(to) = base.or_else(|| self.union_as_base(r.ty, l.ty)) {
            return (self.coerce(l, to), self.coerce(r, to));
        }
        if l.ty == r.ty || !(funcs || object(self, l.ty) && object(self, r.ty)) {
            return (l, r);
        }
        let to = l.ty;
        let events = self.cx.fn_hiding.len();
        let both = match self.try_coerce(r, to) {
            Ok(r) => (l, r),
            Err(r) => {
                let to = r.ty;
                let l = self.try_coerce(l, to).unwrap_or_else(|l| l);
                (l, r)
            }
        };
        // Nothing calls a function converted to be compared: a widening here passes no
        // arguments (`crate::fn_hiding`).
        if funcs {
            let mut k = 0;
            self.cx.fn_hiding.retain(|e| {
                k += 1;
                k <= events || !matches!(e, crate::fn_hiding::Event::Widen { .. })
            });
        }
        both
    }

    /// The class `b`, with the nothings of both types, when `u` is a union of classes that all
    /// extend it: the type to compare the two at.
    fn union_as_base(&mut self, u: TyId, b: TyId) -> Option<TyId> {
        let nothing = match (self.cx.ty.nothing_of(u), self.cx.ty.nothing_of(b)) {
            (Some(x), Some(y)) => Some(x.join(y)),
            (x, y) => x.or(y),
        };
        let u = self.cx.ty.core(u).unwrap_or(u);
        let b = self.cx.ty.core(b).unwrap_or(b);
        let (base, _) = self.cx.class_of(b)?;
        let members = self.cx.union_members(u)?;
        let extend = members
            .iter()
            .all(|&m| (self.cx.class_of(m)).is_some_and(|(d, _)| self.cx.class_extends(d, base)));
        extend.then(|| match nothing {
            Some(n) => self.cx.ty.option_of(b, n),
            None => b,
        })
    }

    /// Is `v` a record type with `string` keys and `any` values (what `x as Record<string, any>`
    /// makes, a view of `x`), and `s` another object type a view's source may have: a class,
    /// struct, object literal type, interface, array or `Map`?
    fn view_and_source(&self, v: TyId, s: TyId) -> bool {
        let v = self.cx.ty.core(v).unwrap_or(v);
        let s = self.cx.ty.core(s).unwrap_or(s);
        if v == s || self.cx.union_def(s).is_some() {
            return false;
        }
        let viewing = matches!(
            self.record_args(v),
            Some((k, val)) if k == self.cx.ty.str_ && self.cx.dynamic(val).is_some()
        );
        viewing
            && self.cx.dynamic(s).is_none()
            && matches!(
                self.cx.ty.kind(s),
                TyKind::Adt(..) | TyKind::Dyn(..) | TyKind::Array(_)
            )
    }

    /// Are `a` and `b` (or what they hold besides `null`/`undefined`) two interfaces, one
    /// extending the other (`Node` and `Comment`)? Such values don't convert to each other
    /// implicitly (`iface_notes`); `as` checks one at run time ([`Self::related_iface_cast`]), and
    /// `===` compares them as `any` values: the object each points at.
    pub(super) fn related_ifaces(&self, a: TyId, b: TyId) -> bool {
        let iface = |t: TyId| {
            let t = self.cx.ty.core(t).unwrap_or(t);
            match self.cx.ty.kind(t) {
                TyKind::Dyn(d, _) if self.cx.union_def(t).is_none() => Some(*d),
                _ => None,
            }
        };
        let (Some(x), Some(y)) = (iface(a), iface(b)) else {
            return false;
        };
        x != y && (self.iface_extends(x, y, 0) || self.iface_extends(y, x, 0))
    }

    /// Does interface `d` extend `base`, directly or through others?
    fn iface_extends(&self, d: DefId, base: DefId, depth: u32) -> bool {
        let Some(i) = self.cx.iface(d) else {
            return false;
        };
        depth < 64
            && i.parents
                .iter()
                .any(|p| p.iface == base || self.iface_extends(p.iface, base, depth + 1))
    }

    /// `e as B` for an `A` value where `B` extends `A` (`shape as Named`), which `tsc` allows since
    /// one is assignable to the other: the value as an `any`, converted to `B` (`Err`: not such a
    /// pair). The conversion checks at run time that the object implements `B`, and a value that
    /// doesn't stops the program with a `TypeError` (#379). Node goes on there and fails only when
    /// a member `B` adds is used; so outside std's `lib.dom` (whose values a server never holds) `B`
    /// must add a required member, which such a value lacks. A `B` that adds only optional ones
    /// stays `cannot cast`: Node adds them when written, and a Velt object has no room for them.
    /// For `lib.dom`, `B` may be a union of such interfaces (`dom as HTMLInputElement |
    /// HTMLTextAreaElement`): the value converts to the first, as the member of the union it is
    /// then ([`Self::related_dom_union`]).
    pub(super) fn related_iface_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: velt_common::Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // `rq as { _input?: unknown }`: the interface with both's members, which extends `rq`'s.
        if let Some(meet) = self.optional_object_target(h.ty, target, span) {
            return self.related_iface_cast(h, meet, span);
        }
        if let Some(first) = self.related_dom_union(h.ty, target) {
            let h = self.related_iface_cast(h, first, span)?;
            return self.try_coerce(h, target);
        }
        if self.checked_union_downcast(h.ty, target, span) {
            let Some(any) = self.any_ty() else {
                return Err(h);
            };
            let a = self.compared_operand(h, any);
            let text = self.str_lit("type assertion failed", span);
            return Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![a, text], target, span));
        }
        if !self.related_ifaces(h.ty, target) || self.cx.ty.opt_payload(target).is_some() {
            return Err(h);
        }
        let dom = self.both_std_dom(h.ty, target);
        if !dom && !self.checked_downcast(h.ty, target, span) {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let a = self.compared_operand(h, any);
        // A checked assertion's failure, as the others say it (`downcast.rs`); a lib.dom value
        // never reaches the check on a server.
        let mut ops = vec![a];
        if !dom {
            ops.push(self.str_lit("type assertion failed", span));
        }
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, ops, target, span))
    }

    /// [`Self::related_iface_cast`] to an interface that extends `h`'s and adds a member, but for one
    /// adding methods that may all be missing.
    pub(super) fn extending_iface_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: velt_common::Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let adds = self.related_ifaces(h.ty, target)
            && (self.adds_required(h.ty, target)
                || self.added_optional_fields(h.ty, target).is_some());
        if !adds {
            return Err(h);
        }
        self.related_iface_cast(h, target, span)
    }

    /// `(x as Marked).mark = true` of an interface `Marked` that extends `x`'s and adds required
    /// fields: only the assignment sees the cast's value, so the fields may be missing before it, as
    /// in Node (#5159). The objects made as an `x` get them, absent (`crate::object_widen`), and are
    /// a `Marked` then; an object that can't have them is one only if it was.
    pub(super) fn written_iface_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: velt_common::Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let written = self.cx.added_keys.expects(span)
            && self.related_ifaces(h.ty, target)
            && self.cx.assigns(target, h.ty, self.module) == Some(true);
        let TyKind::Dyn(have, _) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let Some(fields) = (self.added_fields(h.ty, target)).filter(|fs| {
            written && fs.iter().any(|f| !f.optional) && !fs.iter().any(|f| f.readonly)
        }) else {
            return Err(h);
        };
        let cast = (self.cx.display(h.ty), self.cx.display(target));
        self.cx.note_iface_widen(have, fields, cast, span);
        self.related_iface_cast(h, target, span)
    }

    /// The first member of `target` when `target` is a union of std `lib.dom` interfaces each
    /// related to `from`'s (`related_ifaces`), and `from` is one too. Only there: converting to
    /// the first member would stop a program whose value is another member, and no `lib.dom`
    /// value exists on a server. Other unions stay `cannot cast` (no run-time test of an `any` for
    /// one of several interfaces yet, #924).
    fn related_dom_union(&mut self, from: TyId, target: TyId) -> Option<TyId> {
        if self.cx.ty.opt_payload(target).is_some() {
            return None;
        }
        let members = self.cx.union_members(target)?;
        let all = members
            .iter()
            .all(|&m| self.related_ifaces(from, m) && self.both_std_dom(from, m));
        match all {
            true => members.first().copied(),
            false => None,
        }
    }

    /// Is `from as to` (interface types, `to` extending `from`'s interface) a cast Velt checks at
    /// run time ([`Self::related_iface_cast`])? `from` holds no `undefined` (which Node passes on),
    /// `to` adds a required member, and a `to` is a `from` as it is (`Source<number>` takes no
    /// `Labeled<string>`, which `tsc` refuses too). Records the conversion: `to` as a target of
    /// conversions from `any`, and `from`'s interface as one cast from, so that every object type
    /// made as a `from` gets its implementation of `to` when it fits (`object_ifaces.rs`).
    fn checked_downcast(&mut self, from: TyId, to: TyId, span: velt_common::Span) -> bool {
        let TyKind::Dyn(have, _) = *self.cx.ty.kind(from) else {
            return false;
        };
        if self.cx.assigns(to, from, self.module) != Some(true) {
            return false;
        }
        if !self.adds_required(from, to) {
            // Only optional members: fields the objects made as a `from` are widened with.
            let Some(fields) = self.added_optional_fields(from, to) else {
                return false;
            };
            let (s, d) = (self.cx.display(from), self.cx.display(to));
            self.cx.note_iface_widen(have, fields, (s, d), span);
        }
        self.note_dynamic_iface(to, span);
        self.note_object_fill(to);
        self.note_fn_views(to, span);
        self.cx.note_dyn_object_target(to);
        self.cx.note_iface_downcast(have);
        if let TyKind::Dyn(want, args) = self.cx.ty.kind(to).clone() {
            self.cx.note_extension_upcasts(want, &args);
        }
        true
    }

    /// Are `a` and `b` two interfaces of the program (not std's) that one of its interfaces
    /// extends, or one of its object types or classes implements, both (`Both extends Named,
    /// Sided`)? A value made as such a type is held by a `Named | Sided` as the first member it
    /// implements (velt_vir `union_iface`), while it is a `Sided` too (#3073).
    pub(super) fn sibling_ifaces(&mut self, a: TyId, b: TyId) -> bool {
        let (&TyKind::Dyn(x, _), &TyKind::Dyn(y, _)) = (self.cx.ty.kind(a), self.cx.ty.kind(b))
        else {
            return false;
        };
        let std =
            |cx: &crate::ctx::Ctx, d: DefId| cx.iface(d).is_none_or(|i| cx.scopes[i.module].is_std);
        if x == y || std(self.cx, x) || std(self.cx, y) {
            return false;
        }
        for d in self.cx.types_asked(Question::Implementers(x)) {
            if d == x || d == y {
                continue;
            }
            if let Some(i) = self.cx.iface(d) {
                if !self.cx.scopes[i.module].is_std
                    && self.cx.iface_extends_def(d, x, 0)
                    && self.cx.iface_extends_def(d, y, 0)
                {
                    return true;
                }
                continue;
            }
            let Some(a) = self.cx.adt(d) else { continue };
            if !self.cx.scopes[a.module].is_std && self.implements(d, x) && self.implements(d, y) {
                return true;
            }
        }
        false
    }

    /// Value `v` of interface type `from` as interface `to`, the two [`Self::sibling_ifaces`]
    /// (another member of a union cast to its member `to`): the value as an `any`, converted to
    /// `to`, which tests at run time that the object implements `to`, as
    /// [`Self::related_iface_cast`] does for an extension; a value that doesn't stops the
    /// program with a `TypeError`. Records `to` as a target of conversions from `any`, so that
    /// each type implementing both gets its implementation of `to`.
    pub(super) fn sibling_iface_cast(
        &mut self,
        v: hir::Expr,
        to: TyId,
        span: velt_common::Span,
    ) -> hir::Expr {
        let TyKind::Dyn(have, _) = *self.cx.ty.kind(v.ty) else {
            return self.error_expr(span);
        };
        let Some(any) = self.any_ty() else {
            return self.error_expr(span);
        };
        self.note_dynamic_iface(to, span);
        self.note_object_fill(to);
        self.note_fn_views(to, span);
        self.cx.note_dyn_object_target(to);
        self.cx.note_iface_downcast(have);
        if let TyKind::Dyn(want, args) = self.cx.ty.kind(to).clone() {
            self.cx.note_extension_upcasts(want, &args);
        }
        let a = self.compared_operand(v, any);
        let text = self.str_lit("type assertion failed", span);
        self.intrinsic(hir::Intrinsic::AnyTo, vec![a, text], to, span)
    }

    /// Is `from as to` a cast to a union of interfaces each checked as [`Self::checked_downcast`]
    /// checks one (`s as Named | Sided`), or to one or such a union with `undefined` (`s as Named
    /// | undefined`, also from a `Shape | undefined`, whose `undefined` passes through), outside
    /// std's `lib.dom` (#3073)? The value converts to the first member it implements, in the
    /// union type's member order, not the order written (velt_vir `union_iface`), and one
    /// implementing none stops the program with a `TypeError`. Narrowing it by `in` on a member
    /// another implementation declares is refused (`other_holder_declaring`), as Node keeps the
    /// object.
    fn checked_union_downcast(&mut self, from: TyId, to: TyId, span: velt_common::Span) -> bool {
        let (payload, optional) = match self.cx.ty.opt_payload(to) {
            Some(p) => (p, true),
            None => (to, false),
        };
        let src = self.cx.ty.opt_payload(from);
        if src.is_some() && !optional {
            return false;
        }
        let from = src.unwrap_or(from);
        let members = match self.cx.union_members(payload) {
            Some(ms) => ms,
            None if optional => vec![payload],
            None => return false,
        };
        // Every member checked before any is recorded.
        for &m in &members {
            let fits = self.related_ifaces(from, m)
                && !self.both_std_dom(from, m)
                && self.cx.assigns(m, from, self.module) == Some(true)
                && (self.adds_required(from, m) || self.added_optional_fields(from, m).is_some());
            if !fits {
                return false;
            }
        }
        (members.iter()).all(|&m| self.checked_downcast(from, m, span))
    }

    /// For `from as to`, where `from` is an interface with methods and `to` an object type whose
    /// fields are all optional and none of `from`'s (`rq as { _input?: unknown }`), as tsc allows:
    /// the interface with the members of both (`synth_ifaces::meet_iface`), an extension of
    /// `from`'s interface, which the cast then asserts as [`Self::related_iface_cast`] does.
    fn optional_object_target(
        &mut self,
        from: TyId,
        to: TyId,
        span: velt_common::Span,
    ) -> Option<TyId> {
        if !self.cx.is_method_iface(from) || !self.cx.is_object_type(to) {
            return None;
        }
        let TyKind::Adt(d, _) = *self.cx.ty.kind(to) else {
            return None;
        };
        let have = self.object_members(from).unwrap_or_default();
        let fields = self.cx.adt(d)?.fields.clone();
        let fits = !fields.is_empty()
            && (fields.iter()).all(|f| f.optional && !have.iter().any(|h| h.0 == f.name));
        if !fits {
            return None;
        }
        match self.cx.meet_iface(from, to, self.module, span)? {
            Ok(t) if matches!(self.cx.ty.kind(t), TyKind::Dyn(..)) => Some(t),
            _ => None,
        }
    }

    /// The fields interface type `to` adds to `from`, when it adds only optional fields (no
    /// method, `__name?: string`), as `to` declares them; `None` otherwise.
    fn added_optional_fields(&mut self, from: TyId, to: TyId) -> Option<Vec<FieldInfo>> {
        let added = self.added_fields(from, to)?;
        (added.iter().all(|f| f.optional && !f.readonly)).then_some(added)
    }

    /// The fields interface type `to` adds to `from`, as `to` declares them; `None` when it adds
    /// none, or a method.
    fn added_fields(&mut self, from: TyId, to: TyId) -> Option<Vec<FieldInfo>> {
        let TyKind::Dyn(want, args) = self.cx.ty.kind(to).clone() else {
            return None;
        };
        let have = self.object_members(from).unwrap_or_default();
        let info = self.cx.iface(want)?;
        let (fields, methods) = (info.fields.clone(), info.methods.clone());
        let new = |n: &str| !have.iter().any(|h| h.0 == n);
        if methods.iter().any(|m| new(&m.name)) {
            return None;
        }
        let added: Vec<FieldInfo> = (fields.into_iter())
            .filter(|f| new(&f.name))
            .map(|mut f| {
                f.ty = self.cx.subst(f.ty, &args);
                f.declared = self.cx.subst(f.declared, &args);
                f
            })
            .collect();
        (!added.is_empty()).then_some(added)
    }

    /// Does interface type `to` declare a required member that `from` lacks (`name()` of `Named`
    /// over `Shape`)? A value lacking one is not a `to` in Node either ([`Self::related_iface_cast`]).
    pub(super) fn adds_required(&mut self, from: TyId, to: TyId) -> bool {
        let have = self.object_members(from).unwrap_or_default();
        let want = self.object_members(to).unwrap_or_default();
        (want.iter()).any(|m| !m.2 && !have.iter().any(|h| h.0 == m.0))
    }

    /// Are `a` and `b` (or what they hold besides `null`/`undefined`) both of std's `lib.dom`
    /// interfaces?
    fn both_std_dom(&self, a: TyId, b: TyId) -> bool {
        let dom = |t: TyId| {
            let t = self.cx.ty.core(t).unwrap_or(t);
            matches!(self.cx.ty.kind(t), TyKind::Dyn(d, _) if self.cx.std_dom_iface(*d))
        };
        dom(a) && dom(b)
    }
}

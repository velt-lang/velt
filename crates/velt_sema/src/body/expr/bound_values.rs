//! Values of a type parameter used as their bound's type (issue #1212): a function-type bound
//! as that function; a string, number, boolean or interface bound (#2788), an array-type bound,
//! and a union bound (#379), through an `any`, checked at run time (an array bound only of one
//! primitive element type where it may be written, #3062; a union bound whose arrays are
//! read-only and whose records have `string` keys, seen as views of the instantiation's value);
//! and `keyof M`, a nullable bound and another type parameter, where every value passes the test.

mod member;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// A value of a type parameter bounded by a function type (`f: F`, `F extends (x: number)
    /// => number`) as that function type: every call site makes `F` the bound itself
    /// (`check_call`), so it is the same value (issue #1212). `Err(h)` for any other value.
    pub(crate) fn fn_bound_value(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let Some(b) = self.cx.constraint_of(p) else {
            return Err(h);
        };
        if !self.cx.exact_fn_bound(b) {
            return Err(h);
        }
        let span = h.span;
        Ok(self.mk(H::Upcast(Box::new(h)), b, span))
    }

    /// A value of a type parameter bounded by a string type (`k: K`, with `K extends string`,
    /// `K extends "a" | "b"` or `K extends Names<E>`, `type Names<E> = … & string`), where a
    /// `string` is expected: the same value, every instantiation being a string.
    pub(super) fn string_bound_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        if *self.cx.ty.kind(exp) != TyKind::Str
            || !(self.cx.constraint_of(p)).is_some_and(|b| self.cx.string_bound(b))
        {
            return Err(h);
        }
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], exp, span))
    }

    /// The primitive bounding type parameter `t` (`f64` for `T extends number` and `T extends 1 |
    /// 2`, `string` for `T extends "a" | "b"`, `i64` for `T extends i64`), unless `t` also has
    /// interface bounds.
    pub(crate) fn primitive_bound(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::Param(p) = *self.cx.ty.kind(t) else {
            return None;
        };
        if self.bounds.get(p as usize).is_some_and(|b| !b.is_empty()) {
            return None;
        }
        // Down a chain of bounds (`B extends A`, `A extends number`) to its end: a circular one
        // (`A extends B`, `B extends A`) has none.
        let mut seen = vec![p];
        let mut c = self.cx.constraint_of(p)?;
        while let TyKind::Param(q) = *self.cx.ty.kind(c) {
            if seen.contains(&q) || self.bounds.get(q as usize).is_some_and(|b| !b.is_empty()) {
                return None;
            }
            seen.push(q);
            c = self.cx.constraint_of(q)?;
        }
        if self.cx.has_type_params(c) {
            return None;
        }
        let base = match self.cx.string_bound(c) {
            true => self.cx.ty.str_,
            false => self.cx.widened(c),
        };
        // Number literals (`T extends 1 | 2 | 3`) are TypeScript's `number`, whatever type the
        // literals default to here: the value is a number at run time either way.
        let base = match base != c && self.cx.ty.is_int(base) {
            true => self.cx.ty.f64,
            false => base,
        };
        matches!(
            self.cx.ty.kind(base),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_)
        )
        .then_some(base)
    }

    /// A receiver of a type parameter bounded by a primitive (`x.toFixed(1)` with `T extends
    /// number`, `s.toUpperCase()` with `T extends string`; #4025) as that primitive, whose
    /// methods TypeScript gives it: the value through an `any`, as every instantiation (the
    /// primitive, a literal type of it, a union of those) is that primitive there. `Err(h)` for
    /// any other value.
    pub(crate) fn primitive_bound_value(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let Some(base) = self.primitive_bound(h.ty) else {
            return Err(h);
        };
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], base, span))
    }

    /// A value of a type parameter bounded by a primitive (`x: T`, `T extends number`) where that
    /// primitive, or a union holding it, is expected (`const n: number = x`, `return x`,
    /// `Math.max(x, 2)`; #4025): `primitive_bound_value`, as TypeScript reads every instantiation
    /// as the bound there. `Err(h)` for any other value or expected type.
    pub(super) fn primitive_bound_target(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(base) = self.primitive_bound(h.ty) else {
            return Err(h);
        };
        if base != exp
            && !self
                .cx
                .union_members(exp)
                .is_some_and(|m| m.contains(&base))
        {
            return Err(h);
        }
        let v = self.primitive_bound_value(h)?;
        match v.ty == exp {
            true => Ok(v),
            false => self.try_coerce_value(v, exp),
        }
    }

    /// Is `t` a primitive with no `valueOf` method of its own (a string, a boolean, a number type
    /// or a literal type of one), whose `valueOf()` is itself?
    pub(crate) fn primitive_value(&mut self, t: TyId) -> bool {
        let base = self.cx.widened(t);
        matches!(
            self.cx.ty.kind(base),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_)
        ) && !self.method_exists(t, "valueOf")
    }

    /// `h` for a parameter std declares an integer (`declared`: `"ab".repeat(x)`): as its
    /// primitive bound, a `number` converted there as any (#4025); else as it is.
    pub(crate) fn bound_int_arg(&mut self, h: hir::Expr, declared: bool) -> hir::Expr {
        match declared {
            true => self.bound_operand(h),
            false => h,
        }
    }

    /// A `switch` scrutinee `h` of a type parameter bounded by a primitive: as its bound where
    /// that is a union of literals (`T extends "a" | "b"`, so the cases can cover every member),
    /// else as the primitive (`bound_operand`).
    pub(crate) fn bound_scrutinee(&mut self, h: hir::Expr) -> hir::Expr {
        let mut c = h.ty;
        let mut seen = vec![];
        while let TyKind::Param(p) = *self.cx.ty.kind(c) {
            match self.cx.constraint_of(p).filter(|_| !seen.contains(&p)) {
                Some(b) => (seen.push(p), c = b).1,
                None => break,
            }
        }
        if c != h.ty && self.cx.union_def(c).is_some() {
            if let Ok(u) = self.try_coerce(h.clone(), c) {
                return u;
            }
        }
        self.bound_operand(h)
    }

    /// `h` as its primitive bound (`primitive_bound_value`), else as it is.
    pub(crate) fn bound_operand(&mut self, h: hir::Expr) -> hir::Expr {
        match self.primitive_bound_value(h) {
            Ok(h) | Err(h) => h,
        }
    }

    /// A value of a type parameter bounded by a number or boolean type (`n: N`, with `N extends
    /// number`, `N extends 1 | 2` or `B extends boolean`), where that `number` or `boolean` is
    /// expected (a function's result widened to it, `(): N => n` as a `() => number`, #2788): the
    /// value through an `any`, as [`Self::string_bound_value`] converts a string bound's.
    pub(super) fn prim_bound_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let interface_bound = self.bounds.get(p as usize).is_some_and(|b| !b.is_empty());
        let Some(b) = self.cx.constraint_of(p).filter(|_| !interface_bound) else {
            return Err(h);
        };
        let of = |cx: &crate::ctx::Ctx, m: TyId| match (cx.ty.kind(m), cx.ty.kind(exp)) {
            (TyKind::Float(a), TyKind::Float(e)) => a == e,
            (TyKind::Bool, TyKind::Bool) => true,
            (TyKind::Literal(hir::LitValue::Float(a, _)), TyKind::Float(e)) => a == e,
            (TyKind::Literal(hir::LitValue::Int(..)), TyKind::Float(_)) => true,
            (TyKind::Literal(hir::LitValue::Bool(_)), TyKind::Bool) => true,
            _ => false,
        };
        let members = self.cx.union_members(b).unwrap_or_else(|| vec![b]);
        if !members.iter().all(|&m| of(self.cx, m)) {
            return Err(h);
        }
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], exp, span))
    }

    /// A value of a type parameter bounded by an interface (`v: T`, `T extends Shape`) where that
    /// interface is expected (`(): T => v` as a `() => Shape`, #2788): the value through an
    /// `any`, converted to the interface through the implementation of the type each
    /// instantiation gives it (velt_vir `any_iface.rs`), as Node keeps the object.
    pub(super) fn iface_bound_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let TyKind::Dyn(want, args) = self.cx.ty.kind(exp).clone() else {
            return Err(h);
        };
        if self.cx.dynamic(exp).is_some() || args.iter().any(|&a| self.cx.has_type_params(a)) {
            return Err(h);
        }
        let bounds = self.bounds.get(p as usize).cloned().unwrap_or_default();
        let bounded = (bounds.iter()).any(|b| b.iface == want && b.args == args)
            || self.cx.constraint_of(p) == Some(exp);
        if !bounded {
            return Err(h);
        }
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        self.note_dynamic_iface(exp, span);
        self.cx.note_dyn_object_target(exp);
        self.cx.note_extension_upcasts(want, &args);
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], exp, span))
    }

    /// A value of a type parameter bounded by an array type (`xs: T`, `T extends readonly
    /// number[]`) as that array type, where the body needs it as one (`for...of`, an argument
    /// of the bound's type; issue #1212): the value through an `any`, checked at run time as
    /// `AnyTo` checks it (an instantiation at a tuple type stops with a `TypeError`). `writes`:
    /// the value may be written through (not only read, as `for...of` reads it).
    /// `Err(h)` for any other value.
    pub(crate) fn array_bound_value(
        &mut self,
        h: hir::Expr,
        writes: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let interface_bound = self.bounds.get(p as usize).is_some_and(|b| !b.is_empty());
        let Some(b) = self.cx.constraint_of(p).filter(|_| !interface_bound) else {
            return Err(h);
        };
        let TyKind::Array(e) = *self.cx.ty.kind(b) else {
            return Err(h);
        };
        if self.cx.has_type_params(b) {
            return Err(h);
        }
        // An instantiation may be an array of a narrower element type (`number[]` for `(number |
        // string)[]`), whose view stops writes of the wider elements: where the value may be
        // written through, only an element type with one layout. A bound written read-only
        // doesn't make it safe: Velt doesn't check that a read-only array stays one (TS4104),
        // so a cast or a call can still write through it. Reading it (`for...of`) is the same
        // either way, unless its elements hold arrays, which the loop's variable can write
        // through (`exact_test`).
        if !self.one_layout(e) && (writes || !self.exact_test(e, 0)) {
            return Err(h);
        }
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], b, span))
    }

    /// A value of a type parameter bounded by a union (`k: K`, `K extends string | readonly
    /// unknown[]`) where a union holding every member of the bound is expected (the bound
    /// itself, or a wider union: `K | null` as `KeyValue | null`, #379): the value through an
    /// `any`, converted as `as` converts it, which picks the member the instantiation is.
    /// Only where every member of the bound has an exact run-time test (`exact_test`), so an
    /// instantiation passes the test: an interface or object type member would take a subtype
    /// that the test rejects, and an enum has no test (#924). An array member may be an array of
    /// a narrower element type (`number[]` for `(number | string)[]`, `"a"[]` for `string[]`),
    /// which converts as a view that stops writes of the wider elements, so a bound with an
    /// array member is refused, also one written read-only: Velt doesn't check that a read-only
    /// array stays one (TS4104, #3061), so a cast or a call can still write through it.
    /// A read-only array member, and a record member with `string` keys, are views
    /// (`view_safe`). `Err(h)` for any other value.
    pub(crate) fn union_bound_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let interface_bound = self.bounds.get(p as usize).is_some_and(|b| !b.is_empty());
        let Some(b) = self.cx.constraint_of(p).filter(|_| !interface_bound) else {
            return Err(h);
        };
        let wide = self.flat_union(exp);
        if self.cx.union_def(b).is_none() || self.cx.union_def(wide).is_none() {
            return Err(h);
        }
        let want = self.flat_members(exp);
        let have = self.flat_members(b);
        let fits = have.iter().all(|m| want.contains(m));
        if !fits || !have.iter().all(|&m| self.view_safe(m, &mut vec![])) {
            return Err(h);
        }
        // Tested as the bound, whose members all have exact tests, then widened to `exp` by
        // re-tagging, which needs no test of `exp`'s other members (an enum has none).
        let boxed = self.generic_as_any(h)?;
        let bound = self.cast_dynamic(boxed, b);
        self.try_coerce(bound, exp)
    }

    /// A value of a type parameter (`k: K`) where its bound is expected and none of the
    /// conversions above has it: `K extends keyof M` as `keyof M`, `K extends string | null`, `K
    /// extends T` as a `T` that is bounded by one of these, and a bound further up
    /// (`K extends J`, `J extends keyof M`), also where the bound is part of what is expected
    /// (`(keyof M) | undefined`). The value goes through an `any`, whose conversion tests for
    /// what the bound is at each instantiation. Only where that test takes every value
    /// (`exact_bound`): a wider object than `{ id: number }` would have to be copied, and a
    /// function sees its caller's object. `Err(h)` for any other value.
    pub(super) fn exact_bound_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let want = self.flat_members(exp);
        let fits = |s: &mut Self, b: TyId| {
            let nothing = match (s.cx.ty.nothing_of(b), s.cx.ty.nothing_of(exp)) {
                (Some(n), Some(m)) => n.within(m),
                (n, _) => n.is_none(),
            };
            let holds =
                |cx: &mut crate::ctx::Ctx, m| want.contains(&m) || want.contains(&cx.widened(m));
            let members = s.flat_members(b);
            b == exp || (nothing && members.into_iter().all(|m| holds(s.cx, m)))
        };
        let bounds = self.bounds_up(h.ty);
        let Some(b) = bounds.into_iter().find(|&b| fits(self, b)) else {
            return Err(h);
        };
        if !self.exact_bound(b) {
            return Err(h);
        }
        let boxed = self.generic_as_any(h)?;
        let bound = self.cast_dynamic(boxed, b);
        match b == exp {
            true => Ok(bound),
            false => self.try_coerce(bound, exp),
        }
    }

    /// The bounds of type parameter `t`, its own first, then that one's while it is a parameter
    /// itself. Up to one with an interface bound (or a circle), and none for any other type.
    fn bounds_up(&mut self, t: TyId) -> Vec<TyId> {
        let (mut out, mut at) = (vec![], t);
        while let TyKind::Param(p) = *self.cx.ty.kind(at) {
            if self.bounds.get(p as usize).is_some_and(|b| !b.is_empty()) {
                break;
            }
            match self.cx.constraint_of(p) {
                Some(b) if b != t && !out.contains(&b) => out.push(b),
                _ => break,
            }
            at = out[out.len() - 1];
        }
        out
    }

    /// Does converting an `any` to `b` take every value of a type `b` bounds, at each
    /// instantiation: an `exact_test`, the keys of an object type, or a type parameter bounded
    /// by one of these?
    fn exact_bound(&mut self, b: TyId) -> bool {
        let last = self.bounds_up(b).last().copied().unwrap_or(b);
        !matches!(self.cx.ty.kind(last), TyKind::Param(_))
            && (self.exact_test(last, 0) || self.cx.is_keyof_form(last))
    }

    /// Is every value of `t` exactly tested (`exact_test`) or a read-only array a narrower array
    /// may be seen as (`number[]` for `readonly unknown[]`), a view nothing writes through
    /// (#3061)? A read-only array's elements must be safe the same way: in `readonly (number |
    /// string)[][]` an inner `number[]` would be written to. A union may mix the two (`string |
    /// readonly string[]`), each member safe on its own, and may be recursive (sigx's `KeyJson =
    /// string | readonly KeyJson[]`, #4815): a type met again inside itself is safe where the
    /// rest of it is (`seen`). A record with `string` keys and safe values (sigx's `{ readonly
    /// [key: string]: KeyJson }`) is one too: an `any` converted to it is a view of the one object
    /// (velt_vir lower/any_to_record.rs, #4809), so a narrower record (`Record<string, string>`,
    /// an object literal's type) keeps its entries, and a write it can't hold stops with a
    /// `TypeError`, as through any other such view.
    fn view_safe(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        if seen.contains(&t) {
            return true;
        }
        if seen.len() > 16 {
            return false;
        }
        if self.exact_test(t, 0) {
            return true;
        }
        let parts = match self.cx.ty.array_elem(t) {
            Some(e) if self.cx.ty.is_readonly_array(t) => vec![e],
            Some(_) => return false,
            None if self.cx.record_view(t).is_none() && self.record_args(t).is_some() => {
                match self.record_args(t) {
                    Some((k, v)) if k == self.cx.ty.str_ => vec![v],
                    _ => return false,
                }
            }
            None => {
                let flat = self.flat_union(t);
                match self.cx.union_members(flat) {
                    Some(members) => members,
                    None => return false,
                }
            }
        };
        seen.push(t);
        let safe = parts.iter().all(|&p| self.view_safe(p, seen));
        seen.pop();
        safe
    }

    /// `t` without its `| null` (or `| undefined`).
    fn flat_union(&mut self, t: TyId) -> TyId {
        self.cx.ty.opt_payload(t).unwrap_or(t)
    }

    /// The members of union `t` (without its `| null`), or `t` itself.
    fn flat_members(&mut self, t: TyId) -> Vec<TyId> {
        let t = self.flat_union(t);
        self.cx.union_members(t).unwrap_or_else(|| vec![t])
    }

    /// Does converting an `any` to `t` test for exactly `t` (a primitive, a literal, a class with
    /// no type arguments, a union of such, or one of those or nothing), so that a value of a type
    /// `t` may be instantiated with passes, and is used as a `t`? Not an array: an instantiation
    /// may be an array of a narrower element type (`number[]` for `(number | string)[]`, `"a"[]`
    /// for `string[]`, whose literal elements are laid out differently), which a view of it as
    /// `t` would write wider elements into (`union_bound_value`). Not a generic class either,
    /// for the same reason one level over (`Box<number>` for `Box<number | string>`).
    fn exact_test(&mut self, t: TyId, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        if let Some(members) = self.cx.union_members(t) {
            return members.iter().all(|&m| self.exact_test(m, depth + 1));
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Literal(_) => {
                true
            }
            TyKind::Option(e, _) => self.exact_test(e, depth + 1),
            // A generic class's instantiation may be at narrower type arguments (`Box<number>`
            // for `Box<number | string>`), which the test rejects.
            TyKind::Adt(d, args) => {
                args.is_empty() && self.is_class_def(d) && self.cx.brand_base(t).is_none()
            }
            _ => false,
        }
    }

    /// Is `e` one primitive type, so an array of it can't be instantiated with a narrower element
    /// type of another member (`number[]` for `(number | string)[]`)? An array of its literal
    /// types still can (`"a"[]` for `string[]`, #3062).
    fn one_layout(&self, e: TyId) -> bool {
        matches!(
            self.cx.ty.kind(e),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
        )
    }
}

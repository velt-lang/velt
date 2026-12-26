//! A function with properties as one whose call can't be made (sigx's `useData`, #4885): a
//! callable object type (`crate::callables`) converts to the same shape whose call signature
//! takes only `never` (`Ref<A, R>` as `Ref<never, unknown>`, which tsc accepts and which is sound,
//! as no call can be made through the target). The value is the same object, seen as the other
//! type (an `Upcast`): `===` holds and writes of its properties are shared, as in Node, and
//! lowering reads it as the object it is (the two types have one layout: the call field and the
//! same properties).
//!
//! The target's call field can't be used statically, but a dynamic value would call it through
//! the glue of the type it was boxed as. So a view converted to a dynamic type right where it is
//! made is boxed as its source, whose glue calls the real function; a value of such a type that
//! isn't one (read from a variable, a field, an array) can't be boxed, and that conversion is an
//! error naming the fix (owner decision on #4885).

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, TyId, TyKind, TyOp};
use velt_common::Span;

impl Ctx<'_> {
    /// Is `t` a callable object type whose call signature takes only `never` (a call through it
    /// can't be made)?
    pub(crate) fn never_call(&mut self, t: TyId) -> bool {
        let Some(f) = self.call_type(t) else {
            return false;
        };
        let never = self.ty.never;
        matches!(self.ty.kind(f), TyKind::FnPtr { params, .. }
            if !params.is_empty() && params.iter().all(|&p| p == never))
    }

    /// Can a value of callable object type `from` be seen as `to`, a callable object type whose
    /// call can't be made (`never_call`): the same properties (names, optionality and types, in
    /// order) and a result `to`'s call takes `from`'s for (the same type, or one holding a dynamic
    /// type: `unknown | Promise<unknown>`)?
    pub(crate) fn never_call_view(&mut self, from: TyId, to: TyId) -> bool {
        if from == to || !self.is_callable_object(from) || !self.never_call(to) {
            return false;
        }
        let (Some(fc), Some(tc)) = (self.call_type(from), self.call_type(to)) else {
            return false;
        };
        let (TyKind::FnPtr { ret: fr, .. }, TyKind::FnPtr { ret: tr, .. }) =
            (self.ty.kind(fc).clone(), self.ty.kind(tc).clone())
        else {
            return false;
        };
        let open = |cx: &mut Ctx, t: TyId| {
            let members = cx.union_members(t).unwrap_or_else(|| vec![t]);
            members.iter().any(|&m| cx.dynamic(m).is_some())
        };
        if self.canon(fr) != self.canon(tr) && !open(self, tr) {
            return false;
        }
        let props = |cx: &mut Ctx, t: TyId| {
            let mut fs = cx.public_fields(t);
            fs.retain(|f| f.name != crate::callables::CALL_FIELD);
            fs
        };
        let (a, b) = (props(self, from), props(self, to));
        a.len() == b.len()
            && a.iter().zip(&b).all(|(x, y)| {
                x.name == y.name
                    && x.optional == y.optional
                    && (self.canon(x.ty) == self.canon(y.ty) || self.same_ty(x.ty, y.ty))
            })
    }

    /// The requirement a generic body's conversion of a `from` to dynamic type `to` makes
    /// (`FnCx::never_call_requirement`), at one instantiation: `to`, or `Error` (reported at
    /// `span`) when `from` holds a type whose call can't be made.
    pub(crate) fn never_call_dynamic_instance(&mut self, from: TyId, to: TyId, span: Span) -> TyId {
        if !self.holds_never_call(from) {
            return to;
        }
        let shown = self.display(from);
        self.error(
            velt_common::Diagnostic::error(
                format!("this generic function converts a `{shown}` to a dynamic type at this instantiation, and it holds a function with properties whose call can't be made: not supported yet"),
                span,
            )
            .with_note("the function is seen through a type that can't call it, and a dynamic value would be called through that type: pass the original function, or convert it to `unknown` before the call (#4885)"),
        );
        self.ty.error
    }

    /// Does a value of `t` hold a value of a callable object type whose call can't be made: `t`
    /// itself, or one in its options, unions, tuples, arrays, maps and object fields? The walk is
    /// bounded (a type that grows as it recurses, `lang_expansive_types`, would never end).
    fn holds_never_call(&mut self, t: TyId) -> bool {
        if let Some(&h) = self.never_call_memo.get(&t) {
            return h;
        }
        let h = self.holds_never_call_in(t, 0, &mut rustc_hash::FxHashSet::default());
        self.never_call_memo.insert(t, h);
        h
    }

    fn holds_never_call_in(
        &mut self,
        t: TyId,
        depth: u32,
        seen: &mut rustc_hash::FxHashSet<TyId>,
    ) -> bool {
        if depth > 12 || !seen.insert(t) {
            return false;
        }
        if self.never_call(t) {
            return true;
        }
        let parts: Vec<TyId> = match self.ty.kind(t).clone() {
            TyKind::Option(x, _) | TyKind::Array(x) => vec![x],
            TyKind::Tuple(xs) => xs,
            TyKind::Map(k, v) => vec![k, v],
            TyKind::Adt(d, _) => match self.union_members(t) {
                Some(ms) => ms,
                // A struct, class or object type's fields (an enum's payloads aren't looked at:
                // an enum holds no such value but through a union, above).
                None if self.adt(d).is_some() => {
                    self.public_fields(t).into_iter().map(|f| f.ty).collect()
                }
                None => vec![],
            },
            _ => vec![],
        };
        parts
            .into_iter()
            .any(|p| self.holds_never_call_in(p, depth + 1, seen))
    }
}

impl FnCx<'_, '_> {
    /// `h` (a callable object) as `exp`, a callable object type whose call can't be made: the
    /// same object (module docs). `Err(h)` for another conversion.
    pub(super) fn never_call_upcast(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.never_call_view(h.ty, exp) {
            return Err(h);
        }
        let span = h.span;
        Ok(self.mk(H::Upcast(Box::new(h)), exp, span))
    }

    /// `h` about to be boxed as dynamic type `exp`: a view made right here is boxed as its source,
    /// another value holding a never-call type is refused (`false`), and a program's generic
    /// value records the requirement checked at each instantiation. Not in std's generic
    /// bodies: std never turns a dynamic value back into a program's function type of other
    /// parameters, the only way a view's box could be called.
    pub(super) fn never_call_boxing(&mut self, h: &mut hir::Expr, exp: TyId) -> bool {
        if self.never_call_to_dynamic(h) == Some(false) {
            return false;
        }
        if !self.cx.scopes[self.module].is_std && self.cx.has_type_params(h.ty) {
            self.never_call_requirement(h.ty, exp, h.span);
        }
        true
    }

    /// A value of type `from`, which mentions the body's type parameters, converted to dynamic
    /// type `to` at `span`: the requirement `TyOp::Convert` over `[from, to]`, which
    /// `type_level::instances` reduces at every instantiation (`Ctx::reduce_convert`), so a
    /// view whose call can't be made reaching it is refused there.
    fn never_call_requirement(&mut self, from: TyId, to: TyId, span: Span) {
        self.requirement(vec![from, to], (from, to, span));
    }

    /// Records the requirement `TyOp::Convert` over `args` of the expression that `key` names
    /// (`inst_sites::convert_site`), reported at its span.
    pub(super) fn requirement(&mut self, args: Vec<TyId>, key: (TyId, TyId, Span)) {
        let span = key.2;
        let site = self.cx.type_level.converts.len() as u32;
        let op = self.cx.ty.intern(TyKind::Op(TyOp::Convert(site), args));
        self.cx.type_level.op_sites.entry(op).or_insert(span);
        self.cx
            .type_level
            .op_modules
            .entry(op)
            .or_insert(self.module);
        self.cx.type_level.converts.insert(key, op);
    }

    /// `h` converted to a dynamic type when its type holds a callable object type whose call
    /// can't be made: a view made right here is boxed as its source; anything else is an error
    /// (module docs). `None` when `h`'s type holds none.
    fn never_call_to_dynamic(&mut self, h: &mut hir::Expr) -> Option<bool> {
        if !self.cx.holds_never_call(h.ty) {
            return None;
        }
        if let H::Upcast(inner) = &h.kind {
            if self.cx.never_call(h.ty) && self.cx.is_callable_object(inner.ty) {
                let H::Upcast(inner) = std::mem::replace(&mut h.kind, H::Lit(hir::Lit::Null))
                else {
                    unreachable!("ICE: matched an Upcast");
                };
                *h = *inner;
                return Some(true);
            }
        }
        let shown = self.cx.display(h.ty);
        self.cx.error(
            velt_common::Diagnostic::error(
                format!("a value of type `{shown}`, whose call can't be made, converted to a dynamic type here is not supported yet"),
                h.span,
            )
            .with_note("the function it holds is seen through a type that can't call it, and a dynamic value would be called through that type: convert the original function to `unknown` where it is still its own type (#4885)"),
        );
        Some(false)
    }
}

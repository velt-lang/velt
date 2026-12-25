//! `String(x)` and template literal parts of a value whose type `console.log` cannot print, but
//! JavaScript writes: an object type with a function, interface or `any` field, alone or in a
//! union (`raw: string | number | VNode | undefined`, issue #930). JavaScript's `String(x)`
//! of such an object is its `toString()` (`[object Object]` for a plain object); none of its
//! fields matter. The value is written as `String(x)` of an `any` writes it (`any_text.rs`),
//! which finds the member the union holds at run time. A function value (whose text is its
//! source in Node) and a value holding a lock (which an `any` cannot hold) stay errors.
//!
//! A value of an interface type (`Shape`, lib.dom's `Node`), alone, nullable or in a union, is
//! written and printed the same way: `console.log` of it shows the object it holds, as Node
//! shows that object (`Sq { kind: 'sq' }`, `{ kind: 'lit', area: [Function: area] }`).

use super::any_text::Hint;
use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::iteration_wrappers::ITERATION_WRAPPERS;
use crate::units::asked::Question;

impl FnCx<'_, '_> {
    /// The text of `h`, which [`Self::printable`] refused (`what` names the site in errors):
    /// through `any` when every member of its type is an object type or printable (module
    /// docs), else the "cannot format" error.
    pub(crate) fn unprintable_text(&mut self, h: hir::Expr, what: &str) -> hir::Expr {
        let (ty, span) = (h.ty, h.span);
        let any = self.any_ty().filter(|_| self.writes_dynamic_text());
        if let Some(any) = any.filter(|_| self.written_through_any(ty)) {
            let h = self.share_if_place(h);
            if let Ok(a) = self.try_coerce(h, any) {
                return self.dynamic_text(a, span);
            }
        }
        let tn = self.cx.display(ty);
        self.cx.err(
            format!("cannot format a value of type `{tn}` in {what}"),
            span,
        );
        self.error_expr(span)
    }

    /// `h` of `console.log(h)`, whose type [`Self::printable`] refused, as an `any` when the
    /// parts of its type that aren't printable are interfaces (module docs); else `h` as it is.
    pub(crate) fn printed_iface_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        if self.printable(h.ty) || self.iface_parts(h.ty, 0) != Some(true) {
            return h;
        }
        let Some(any) = self.any_ty() else {
            return h;
        };
        let h = self.share_if_place(h);
        self.try_coerce(h, any).unwrap_or_else(|h| h)
    }

    /// The text of `h` with `hint` through `any` where it is an instance of a class declaring
    /// its own `[Symbol.toStringTag]` (or one or nothing), which only that way writes the tag
    /// (`[object Tag]`, #4795), as in Node. Else `Err(h)`. A view of an object of another type is
    /// written by lowering, after a test of a bit (velt_vir `push_view_text`): any other object
    /// of its type keeps its own text.
    pub(crate) fn view_text(&mut self, h: hir::Expr, hint: Hint) -> Result<hir::Expr, hir::Expr> {
        let core = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        let tagged = match self.cx.ty.kind(core) {
            TyKind::Adt(d, _) => self.own_string_tag(*d),
            _ => false,
        };
        if !tagged || !self.writes_dynamic_text() {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let span = h.span;
        let h = self.share_if_place(h);
        let a = self.try_coerce(h, any)?;
        Ok(self.dynamic_text_as(a, span, hint))
    }

    /// The text of `h` as an operand of a string `+`, where it is an interface value (or one or
    /// nothing, or a union with one): through `any`, whose hint `"default"` asks its class's
    /// `[Symbol.toPrimitive]` or `valueOf()` first. Else `Err(h)`.
    pub(crate) fn iface_concat(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let core = self.without_nothing(h.ty);
        let iface = |s: &Self, t: TyId| {
            matches!(s.cx.ty.kind(t), TyKind::Dyn(..)) && s.cx.dynamic(t).is_none()
        };
        let member = iface(self, core)
            || (self.cx.union_members(core).unwrap_or_default().into_iter())
                .any(|m| iface(self, m));
        if !member || !self.writes_dynamic_text() || !self.iface_text(h.ty) {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let h = self.share_if_place(h);
        let a = self.try_coerce(h, any)?;
        Ok(self.implicit_any_text(a, "a string concatenation", Hint::Default))
    }

    /// `h` of `+` as `String(h)` writes it, a `ConcatToString` where it may be a view of an
    /// object of another type (`crate::object_view_demand`): velt_vir writes the object it views
    /// with the hint `"default"` (`valueOf()` first, #4795), any other object as `ToString` does.
    pub(super) fn concat_object_text(&mut self, h: hir::Expr) -> hir::Expr {
        let core = self.cx.ty.opt_payload(h.ty).unwrap_or(h.ty);
        let view = self.cx.view_object(core)
            && crate::view_refusal::early::expected(self.cx, "mark: views asked: text");
        // A union's instance with a `[Symbol.toPrimitive]` takes the hint `"default"` too.
        let hint = view || self.note_primitive_elements(h.ty);
        let mut text = self.js_text(h, "a string concatenation");
        if let H::Call {
            callee: callee @ Callee::Intrinsic(Intrinsic::ToString),
            args,
        } = &mut text.kind
        {
            if hint && args.len() == 1 {
                *callee = Callee::Intrinsic(Intrinsic::ConcatToString);
            }
        }
        text
    }

    /// Is a value of type `t` one that isn't printable because it holds interface values, which
    /// is written through `any` ([`Self::unprintable_text`])?
    pub(crate) fn iface_text(&mut self, t: TyId) -> bool {
        !self.printable(t) && self.iface_parts(t, 0) == Some(true) && self.written_through_any(t)
    }

    /// Is every member of `t` (through nullables and unions) an object type, a printable value
    /// or one holding interfaces, and `t` holds no lock?
    fn written_through_any(&mut self, t: TyId) -> bool {
        if self.may_hold_lock(t, &mut vec![]) {
            return false;
        }
        let mut inner = t;
        while let Some(p) = self.cx.ty.opt_payload(inner) {
            inner = p;
        }
        let members = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        members.into_iter().all(|m| {
            let object = matches!(self.cx.ty.kind(m), TyKind::Adt(..))
                && self.cx.union_def(m).is_none()
                && self.record_args(m).is_none();
            object || self.iface_parts(m, 0).is_some()
        })
    }

    /// Whether `t` is printable but for interface values in it: `None` when some other part
    /// isn't (a function, a lock), else whether it holds an interface (`Shape`, `Shape[]`,
    /// `{ s: Shape } | null`). `any` and `unknown` print as they are.
    fn iface_parts(&mut self, t: TyId, depth: u32) -> Option<bool> {
        if self.printable(t) {
            return Some(false);
        }
        if let TyKind::Dyn(..) = *self.cx.ty.kind(t) {
            if self.cx.dynamic(t).is_some() {
                return Some(false);
            }
            return (!self.may_hold_lock(t, &mut vec![])).then_some(true);
        }
        if depth > 8 || self.cx.holds_lock(t) {
            return None;
        }
        let parts: Vec<TyId> = if let Some(p) = self.cx.ty.opt_payload(t) {
            vec![p]
        } else if let Some(members) = self.cx.union_members(t) {
            members
        } else {
            match self.cx.ty.kind(t).clone() {
                // A record prints its entries.
                TyKind::Adt(d, args) if Some(d) == self.cx.prelude_adt("Record") => args,
                TyKind::Adt(d, args) => {
                    let fields: Vec<TyId> = self.cx.adt(d)?.fields.iter().map(|f| f.ty).collect();
                    fields
                        .into_iter()
                        .map(|f| self.cx.subst(f, &args))
                        .collect()
                }
                TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Dyn(..)
                | TyKind::Unit
                | TyKind::Simd(_)
                | TyKind::Shared(_) => return None,
                k => crate::types::contents(&k),
            }
        };
        let mut found = false;
        for p in parts {
            found |= self.iface_parts(p, depth + 1)?;
        }
        Some(found)
    }

    /// Does a value of `t` reach a `Mutex` or `RwLock`, also through an interface value, by
    /// what the program's implementations of the interface hold? An `any` can't hold one.
    pub(super) fn may_hold_lock(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        if seen.contains(&t) || seen.len() > 64 || self.cx.dynamic(t).is_some() {
            return false;
        }
        seen.push(t);
        if self.cx.holds_lock(t) {
            return true;
        }
        let parts: Vec<TyId> = match self.cx.ty.kind(t).clone() {
            // Not by a class of std's that the program doesn't load: by units they are all there.
            TyKind::Dyn(d, _) => (self.cx.impls_asked(Question::Implementers(d)).iter())
                .filter(|i| i.iface == d || self.cx.iface_extends_def(i.iface, d, 0))
                .filter(|i| match self.cx.ty.kind(i.ty) {
                    TyKind::Adt(c, _) => self.cx.loads_def(*c),
                    _ => true,
                })
                .map(|i| i.ty)
                .filter(|&t| !self.wraps_iteration(t))
                .collect(),
            TyKind::Adt(d, args) => match self.cx.adt(d) {
                Some(a) => a.fields.iter().map(|f| f.ty).collect::<Vec<_>>(),
                None => vec![],
            }
            .into_iter()
            .map(|f| self.cx.subst(f, &args))
            .collect(),
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => vec![],
            k => crate::types::contents(&k),
        };
        parts.into_iter().any(|p| self.may_hold_lock(p, seen))
    }

    /// Is `t` one of the prelude's wrappers of iterables and iterators? One holds a value of the
    /// interface it was made from and nothing else, whose own classes tell of a lock. Followed, it
    /// leads from `AsyncIterable` to every `AsyncIterator`, those that read a `Response`'s body
    /// among them, which no value of the first is.
    fn wraps_iteration(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return false;
        };
        (self.cx.adt(*d)).is_some_and(|a| ITERATION_WRAPPERS.contains(&a.qual_name.as_str()))
    }
}

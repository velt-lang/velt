//! Widening a fresh container (#268): `C[]` → `Named[]`, `(i64)[]` → `(i64 | null)[]`,
//! `Box<C>` → `Box<Named>` when the value is a call result, a `new` expression or a literal.
//! TypeScript converts any such value (arrays are covariant there), which is unsound for writes:
//! a `Named` pushed through the `Named[]` would land in the `C[]`. Velt converts only values
//! nothing else holds yet, and builds the wider value instead of reinterpreting it (an interface
//! value or a union is laid out differently from a `C`):
//! - an array is consumed into a new array, each element converted;
//! - a tuple becomes a new tuple of shares of its elements, each converted as a single value is
//!   (an element stays the same value: a class instance, an `object` viewed as a record), or a
//!   new array of them where an array is expected (`tuple_to_array.rs`);
//! - an object type or a generic class without base class, subclasses or drop hook becomes a new
//!   object whose fields are shares of the old one's, each converted;
//! - elements of an object type convert to an object type with some of their fields, or the
//!   same ones in another order, by copying (`object_copy`).
//!
//! Anything else (a variable, a field) stays an error with a fix: copy it (`[...xs]`, `map`).
//! An existing array where an `any[]` or `unknown[]` is expected is the exception: it is a
//! view of that array, as `xs as any[]` makes (`array_view_cast.rs`).
//! The conversion costs one pass over the value, paid only where a program writes it.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind};
use crate::fresh_returns::{fresh_callees, FreshCheck};
use crate::hir::{
    self, AdtKind, ExprKind as H, Intrinsic, Pat, PatKind, StmtKind as S, TyId, TyKind, UseMode,
};

/// Is `h` a value nothing else references yet (a call result, `new`, a literal)? A call's
/// callee is checked once every body is (`crate::fresh_returns`).
pub(crate) fn is_fresh(h: &hir::Expr) -> bool {
    fresh_callees(h).is_some()
}

impl FnCx<'_, '_> {
    /// Does a single value of type `from` convert to `to` (as `try_coerce` converts it: to a
    /// nullable, a union, a base class, an interface it implements, a literal's base)?
    pub(crate) fn converts_to(&mut self, from: TyId, to: TyId) -> bool {
        if from == to || self.cx.ty.is_bottom(from) || self.cx.widens_unique(from, to) {
            return true;
        }
        if let Some(p) = self.cx.ty.opt_payload(to) {
            let from = self.cx.ty.core(from).unwrap_or(from);
            return self.converts_to(from, p);
        }
        if let Some(fs) = self.cx.union_members(from) {
            return fs.iter().all(|f| self.converts_to(*f, to));
        }
        if let Some(ms) = self.cx.union_members(to) {
            return ms.iter().any(|m| self.converts_to(from, *m));
        }
        if self.cx.lit_value(from).is_some() {
            // A number literal is a `number` too, an integer one included (`literal_as_number`).
            if to == self.cx.ty.f64 && self.number_literal_type(from) {
                return true;
            }
            let base = self.cx.widened(from);
            return base != from && self.converts_to(base, to);
        }
        if to == self.cx.ty.str_ && self.is_string_enum(from) {
            return true;
        }
        // An `object` where a `Record<string, any>` is expected (`coerce_dynamic`, #3055).
        if self.cx.dynamic(from) == Some(crate::any::Dynamic::Object) && self.string_any_record(to)
        {
            return true;
        }
        if let TyKind::Dyn(iface, args) = self.cx.ty.kind(to).clone() {
            return self
                .cx
                .find_impl(from, iface)
                .is_some_and(|(_, iargs, _)| iargs == args);
        }
        self.extends(from, to)
    }

    /// Is class type `from` a (transitive) subclass of `to`?
    fn extends(&mut self, from: TyId, to: TyId) -> bool {
        let mut cur = from;
        for _ in 0..64 {
            match self.cx.base_of(cur) {
                Some(b) if b == to => return true,
                Some(b) => cur = b,
                None => return false,
            }
        }
        false
    }

    /// Does a fresh value of type `from` widen to `to` (module docs)?
    pub(crate) fn widens(&mut self, from: TyId, to: TyId) -> bool {
        if from == to {
            return false;
        }
        let both = (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone());
        match both {
            (TyKind::Array(a), TyKind::Array(b)) => {
                // Promises convert one by one (`[[Promise.reject(e)], [p]]`, `promise_array`).
                self.converts_to(a, b)
                    || self.widens(a, b)
                    || self.copies_to(a, b)
                    || self.widens_promise(a, b)
                    // Functions convert through a wrapper, which allows what they throw (#4907).
                    || self.cx.fn_throws_differ(a, b) == Some(true)
            }
            (TyKind::Adt(..), TyKind::Adt(..)) => self.widened_fields(from, to).is_some(),
            // A tuple is an array in JavaScript: a fresh one is rebuilt from shares of its
            // elements, each converted as a single value is (`[object, string]` →
            // `[Record<string, any>, string]`, #3055), so an element is still the same value.
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) if xs.len() == ys.len() => {
                (xs.into_iter().zip(ys)).all(|(a, b)| self.converts_to(a, b))
            }
            _ => false,
        }
    }

    /// `(field type in from, field type in to)` of two instances of one widenable object type.
    fn widened_fields(&mut self, from: TyId, to: TyId) -> Option<Vec<(TyId, TyId)>> {
        let (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return None;
        };
        if d != e || xs == ys || self.cx.union_def(from).is_some() {
            return None;
        }
        let a = self.cx.adt(d)?;
        let class = a.kind == AdtKind::Class;
        if a.base.is_some() || a.has_dispose {
            return None;
        }
        let tys: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
        if class && self.class_subclasses(from).is_some() {
            return None;
        }
        let mut out = vec![];
        for t in tys {
            let (f, g) = (self.cx.subst(t, &xs), self.cx.subst(t, &ys));
            // A promise field takes the errors of the others (`[new Box(p), new Box(q)]`,
            // `promise_array`).
            if !(self.converts_to(f, g) || self.widens_promise(f, g)) {
                return None;
            }
            out.push((f, g));
        }
        Some(out)
    }

    /// The fresh value `h` widened to `exp` (`Err` gives it back).
    pub(super) fn widen_fresh(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        if !is_fresh(&h) {
            let h = match self.widen_record_copy(h, exp) {
                Ok(c) => return Ok(c),
                Err(h) => h,
            };
            let h = match self.dynamic_array_view(h, exp) {
                Ok(v) => return Ok(v),
                Err(h) => h,
            };
            return self.dynamic_tuple_view(h, exp);
        }
        let h = match self.widen_fresh_record(h, exp) {
            Ok(w) => return Ok(w),
            Err(h) => h,
        };
        let h = match self.generic_result_view(h, exp) {
            Ok(v) => return Ok(v),
            Err(h) => h,
        };
        if !self.widens(h.ty, exp) && !self.tuple_fits_array(h.ty, exp) {
            return Err(h);
        }
        if self.detached {
            return Ok(self.detached_widening_error(&h, exp));
        }
        self.check_fresh(&h, exp);
        Ok(self.widen_owned(h, exp))
    }

    /// Has the functions checked that give `h`, which becomes a new value of type `to`: nothing
    /// else may hold what they return (`crate::fresh_returns`).
    fn check_fresh(&mut self, h: &hir::Expr, to: TyId) {
        let callees = fresh_callees(h).unwrap_or_default();
        if !callees.is_empty() {
            let (span, from) = (h.span, h.ty);
            self.cx.fresh_checks.push(FreshCheck {
                callees,
                span,
                from,
                to,
            });
        }
    }

    /// The fresh record `h` where a record of another value type (or one or `null` /
    /// `undefined`) is expected, its values converting (`Record<string, string>` returned as a
    /// `Record<string, any> | null`, sigx's `toStyleObject`): `{ ...h }` of the expected record
    /// type, a new record nothing else could tell from `h`. `Err(h)` for other values.
    fn widen_fresh_record(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let mut target = exp;
        while let Some(p) = self.cx.ty.opt_payload(target) {
            target = p;
        }
        let (Some((k1, v1)), Some((k2, v2))) = (self.record_args(h.ty), self.record_args(target))
        else {
            return Err(h);
        };
        let span = h.span;
        let mut probe = self.error_expr(span);
        probe.ty = v1;
        if self.detached || k1 != k2 || v1 == v2 || self.try_coerce(probe, v2).is_err() {
            return Err(h);
        }
        self.check_fresh(&h, target);
        let copy = self.with_temp("<record>", h, span, span, |s, r| {
            let spread = vec![ast::ObjectProp::Spread(r.clone())];
            let lit = super::setters::synth(ast::ExprKind::Object(spread), span);
            let v = s.expr(&lit, Some(target), crate::body::Want::Move);
            s.coerce(v, target)
        });
        match target == exp {
            true => Ok(copy),
            false => self.try_coerce(copy, exp),
        }
    }

    /// A value for a place that only reads it, converted to `exp`: a parameter or variable
    /// declared with a read-only array type (`xs: readonly string[]`), an `Iterable<T>`
    /// parameter, or the array `new Set(...)` / `new Map(...)` copy from. An array of a literal
    /// type, or of a union of `Copy` members, that converts to `exp`'s element (an `as const`
    /// array of strings for a `readonly string[]`) may be passed as a converted copy: the
    /// reader cannot write through it, so it cannot tell the copy from the original.
    pub(crate) fn readonly_array_arg(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let Some(to) = self.readonly_copy_elem(&h, exp) else {
            return self.coerce(h, exp);
        };
        // A variable keeps its array (read by `Borrow`, so it is still dropped at the end of its
        // scope, #5046); a value that is no place is the copy's to consume.
        let shared = self.share_if_place(h);
        let arr = self.cx.ty.array(to);
        let copy = self.widen_array(shared, arr, to);
        self.coerce(copy, exp)
    }

    /// The element type of the copy `readonly_array_arg` passes for `h` (`None`: `h` converts
    /// as it is).
    pub(crate) fn readonly_copy_elem(&mut self, h: &hir::Expr, exp: TyId) -> Option<TyId> {
        let to = self.cx.ty.array_elem(exp);
        let to = to.or_else(|| self.cx.iterable_elem(exp))?;
        let from = self.cx.ty.array_elem(h.ty)?;
        let copies = from != to
            && !is_fresh(h)
            && (self.cx.union_members(from).is_some() || self.cx.lit_value(from).is_some())
            && self.cx.is_copy(from)
            && self.converts_to(from, to);
        copies.then_some(to)
    }

    /// A fresh value widened where no body holds the conversion's temporaries (a field
    /// initializer or a default value): reported with the conversion to write instead.
    fn detached_widening_error(&mut self, h: &hir::Expr, exp: TyId) -> hir::Expr {
        let (e, f) = (self.cx.display(exp), self.cx.display(h.ty));
        let d = Diagnostic::error(
            format!("a `{f}` cannot be converted to `{e}` in a field initializer or a default value"),
            h.span,
        )
        .with_note("TypeScript allows this; Velt converts such a value by building a new one, which it does only inside a function body for now");
        let fix = match self.cx.ty.array_elem(exp) {
            Some(el) => format!(
                "convert the elements instead: `(…).map((x): {} => x)`",
                self.cx.display(el)
            ),
            None => "create the value in the constructor or the function body instead".into(),
        };
        let d = d.with_note(fix);
        self.cx.error(d);
        self.error_expr(h.span)
    }

    /// The owned value `h` (fresh, or an element moved out of one) converted to `exp`.
    fn convert_owned(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        if self.widens(h.ty, exp) {
            return self.widen_owned(h, exp);
        }
        self.coerce(h, exp)
    }

    fn widen_owned(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        match self.cx.ty.kind(exp).clone() {
            TyKind::Array(_) if matches!(self.cx.ty.kind(h.ty), TyKind::Tuple(_)) => {
                self.tuple_rebuilt(h, exp)
            }
            TyKind::Array(b) => self.widen_array(h, exp, b),
            TyKind::Tuple(ys) => self.widen_tuple(h, exp, ys),
            _ => self.widen_object(h, exp),
        }
    }

    /// `{ let src = h; [<src[0]>, <src[1]>, …] }`: each element shared out of the fresh tuple
    /// and converted.
    fn widen_tuple(&mut self, h: hir::Expr, exp: TyId, to: Vec<TyId>) -> hir::Expr {
        let span = h.span;
        let mut lets = vec![];
        let values = self.converted_elements(h, to, &mut lets);
        let tuple = self.mk(H::Tuple(values), exp, span);
        self.with_lets(lets, tuple)
    }

    /// The elements of the fresh tuple `h`, held in a temporary of `lets`: each shared out of
    /// it and converted to its type in `to`.
    pub(super) fn converted_elements(
        &mut self,
        h: hir::Expr,
        to: Vec<TyId>,
        lets: &mut Vec<hir::Stmt>,
    ) -> Vec<hir::Expr> {
        let span = h.span;
        let TyKind::Tuple(from) = self.cx.ty.kind(h.ty).clone() else {
            panic!("ICE: converted_elements of a non-tuple");
        };
        let src = self.let_temp("<widen>", h, false, lets);
        let src_ty = self.local_ty(src);
        let mut values = vec![];
        for (i, (f, t)) in from.into_iter().zip(to).enumerate() {
            let base = self.mk(H::Local(src, UseMode::Borrow), src_ty, span);
            let copy = self.cx.is_copy(f);
            let mode = if copy { UseMode::Copy } else { UseMode::Borrow };
            let kind = H::Field {
                base: Box::new(base),
                index: i as u32,
                mode,
            };
            let mut v = self.mk(kind, f, span);
            if !copy {
                v = self.intrinsic(Intrinsic::Share, vec![v], f, span);
            }
            values.push(self.coerce(v, t));
        }
        values
    }

    fn widen_array(&mut self, h: hir::Expr, exp: TyId, to_elem: TyId) -> hir::Expr {
        self.converted_array(h, exp, None, &mut |cx, e| cx.convert_owned(e, to_elem))
    }

    /// `{ let src = h; let out = with_capacity(src.length); for (e of src) out.push(<e>); out }`
    /// (a consuming loop unless the elements are Copy; no loop for a `never[]`), each element
    /// made one of the array type `exp`'s by `convert`. With `lead`, an array of type `exp`, the
    /// elements go after its own.
    pub(super) fn converted_array(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        lead: Option<hir::Expr>,
        convert: &mut dyn FnMut(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let span = h.span;
        let from_elem = self
            .cx
            .ty
            .array_elem(h.ty)
            .expect("ICE: widen_array of a non-array");
        let mut lets = vec![];
        // Evaluated first, as it is written first.
        let lead = lead.map(|l| self.let_temp("<widened>", l, true, &mut lets));
        let src = self.let_temp("<widen>", h, true, &mut lets);
        let out = lead.unwrap_or_else(|| {
            let usize_ = self.cx.ty.usize;
            let src_read = self.mk(H::Local(src, UseMode::Borrow), self.local_ty(src), span);
            let len = self.intrinsic(Intrinsic::ArrayLen, vec![src_read], usize_, span);
            let init = self.intrinsic(Intrinsic::ArrayWithCapacity, vec![len], exp, span);
            self.let_temp("<widened>", init, true, &mut lets)
        });
        if self.cx.ty.is_bottom(from_elem) {
            // A `never[]` (`[]` where nothing gave it a type, `xs ?? []`) has no elements: the
            // new array stays empty, without a loop converting a `never` (which lowering would
            // store as `()` into a view's elements).
            let result = self.mk(H::Local(out, UseMode::Move), exp, span);
            return self.with_lets(lets, result);
        }
        let copy = self.cx.is_copy(from_elem);
        let mode = if copy { UseMode::Copy } else { UseMode::Move };
        let e = self.new_local("<elem>", from_elem, false, span, LocalKind::Bind);
        let read = self.mk(H::Local(e, mode), from_elem, span);
        let value = convert(self, read);
        let target = self.mk(H::Local(out, UseMode::BorrowMut), exp, span);
        let unit = self.cx.ty.unit;
        let push = self.intrinsic(Intrinsic::ArrayPush, vec![target, value], unit, span);
        let src_mode = if copy { UseMode::Borrow } else { UseMode::Move };
        let iter = self.mk(H::Local(src, src_mode), self.local_ty(src), span);
        let body = hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Expr(push),
                span,
            }],
            value: None,
            span,
        };
        let binding = Pat {
            kind: PatKind::Binding(e, mode),
            ty: from_elem,
            span,
        };
        let kind = S::ForOf {
            label: None,
            binding,
            iter,
            body,
            consume: !copy,
            share_elems: false,
            elems_stay: false,
        };
        lets.push(hir::Stmt { kind, span });
        let result = self.mk(H::Local(out, UseMode::Move), exp, span);
        self.with_lets(lets, result)
    }

    /// `{ let src = h; T { f: <share of src.f>, ... } }` for an object type or a generic class.
    fn widen_object(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let span = h.span;
        let fields = self.widened_fields(h.ty, exp).expect("ICE: widen_object");
        let TyKind::Adt(def, type_args) = self.cx.ty.kind(exp).clone() else {
            panic!("ICE: widen_object of a non-object type");
        };
        let mut lets = vec![];
        let src = self.let_temp("<widen>", h, false, &mut lets);
        let src_ty = self.local_ty(src);
        let mut values = vec![];
        for (i, (from, to)) in fields.into_iter().enumerate() {
            let base = self.mk(H::Local(src, UseMode::Borrow), src_ty, span);
            let copy = self.cx.is_copy(from);
            let mode = if copy { UseMode::Copy } else { UseMode::Borrow };
            let kind = H::Field {
                base: Box::new(base),
                index: i as u32,
                mode,
            };
            let mut v = self.mk(kind, from, span);
            if !copy {
                v = self.intrinsic(Intrinsic::Share, vec![v], from, span);
            }
            values.push(self.coerce(v, to));
        }
        let source = self.mk(H::Local(src, UseMode::Borrow), src_ty, span);
        let lit = H::AdtLit {
            def,
            type_args,
            fields: values,
            converted: hir::Conversion::No,
            spread: self.copied_order(&source, exp),
        };
        let lit = self.mk(lit, exp, span);
        self.with_lets(lets, lit)
    }

    /// `let <name> = init;` appended to `lets`.
    pub(super) fn let_temp(
        &mut self,
        name: &str,
        init: hir::Expr,
        mutable: bool,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::LocalId {
        let (ty, span) = (init.ty, init.span);
        let l = self.new_local(name, ty, mutable, span, LocalKind::Temp);
        lets.push(hir::Stmt {
            kind: S::Let {
                local: l,
                init: Some(init),
            },
            span,
        });
        l
    }

    /// "mismatched types" for a value that would widen if it were fresh (module docs).
    pub(super) fn shared_widening_error(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        if is_fresh(found) || !self.widens(found.ty, expected) {
            return false;
        }
        if let Some(d) =
            crate::collect::c_sig::ptr_conversion(self.cx, found.ty, expected, found.span)
        {
            self.cx.error(d);
            return true;
        }
        let (e, f) = (self.cx.display(expected), self.cx.display(found.ty));
        let what = self.value_name(found);
        let array = self.cx.ty.array_elem(expected).is_some();
        let wider = match self.widened_part(found.ty, expected) {
            Some((n, w)) => format!(
                "a `{}` that is not a `{}`",
                self.cx.display(w),
                self.cx.display(n)
            ),
            None => "another value".into(),
        };
        let d = Diagnostic::error(format!("cannot use {what} (`{f}`) as `{e}`"), found.span)
            .with_note(format!(
                "TypeScript allows this, but other code still sees {what} as `{f}`: storing {wider} into it through the `{e}` would break that"
            ))
            .with_note(self.widening_fix(found, expected, array));
        self.cx.error(d);
        true
    }

    /// The narrow and the wider type of a widening: `(C, Named)` for `C[]` → `Named[]`.
    fn widened_part(&mut self, from: TyId, to: TyId) -> Option<(TyId, TyId)> {
        match (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone()) {
            (TyKind::Array(a), TyKind::Array(b)) => self.widened_part(a, b).or(Some((a, b))),
            (TyKind::Adt(_, xs), TyKind::Adt(_, ys)) if self.cx.union_def(to).is_none() => {
                let (x, y) = xs.into_iter().zip(ys).find(|(x, y)| x != y)?;
                self.widened_part(x, y).or(Some((x, y)))
            }
            _ => None,
        }
    }

    /// "`xs`" / "`h.items`" for a place, "this value" otherwise.
    pub(super) fn value_name(&self, h: &hir::Expr) -> String {
        match self.place_text(h) {
            Some(t) => format!("`{t}`"),
            None => "this value".into(),
        }
    }

    /// The source text of a local or a field path (`h.items`).
    pub(super) fn place_text(&self, h: &hir::Expr) -> Option<String> {
        match &h.kind {
            H::Local(l, _) => Some(self.f.locals[l.0 as usize].name.clone()),
            // A nullable or union local narrowed to one of its types (`let t: [A, B] | null`
            // after `if (t)`) reads as itself.
            H::UnwrapSome(inner, _) | H::UnwrapVariant { expr: inner, .. } => {
                self.place_text(inner)
            }
            H::Field { base, index, .. } => {
                let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
                    return None;
                };
                let field = self.cx.adt(*d)?.fields.get(*index as usize)?;
                Some(format!("{}.{}", self.place_text(base)?, field.name))
            }
            _ => None,
        }
    }

    /// A tuple or array literal (`[a, b]`, also nested: `[[a, b], c]`, `[[a, b], [c, d]]`)
    /// where another tuple or array type is expected: it is fresh, so each element converts on
    /// its own, as the literal checked against that type would. `[Promise.resolve(1), p]` is a
    /// `[Promise<number, Error>, Promise<T, Error>]` whose error types the parameter's other
    /// callers gave it. The places match as [`Self::join_promises`] joins them. A conditional
    /// whose branches are such literals (`c ? [p] : [Promise.reject(e)]`) converts branch by
    /// branch.
    pub(super) fn literal_to(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        if h.ty == exp || !self.shaped_literal(&h, exp) || !self.literal_converts(&h, exp, 0) {
            return Err(h);
        }
        Ok(self.literal_converted(h, exp))
    }

    /// Is `h` a literal of `exp`'s shape (a tuple literal for a tuple type, an array literal for
    /// an array type), or a conditional of such literals? Only those convert by their parts:
    /// anything else is coerced as a whole, which would come back here (`[a, d]` where a union
    /// is expected).
    fn shaped_literal(&self, h: &hir::Expr, exp: TyId) -> bool {
        match (&h.kind, self.cx.ty.kind(exp)) {
            (H::Tuple(_), TyKind::Tuple(_)) | (H::ArrayLit(_), TyKind::Array(_)) => true,
            (H::If { then, els, .. }, _) => {
                self.shaped_literal(then, exp) && self.shaped_literal(els, exp)
            }
            _ => false,
        }
    }

    /// Does literal `h` convert to `exp` element by element ([`Self::literal_to`])?
    fn literal_converts(&mut self, h: &hir::Expr, exp: TyId, depth: u32) -> bool {
        let f = h.ty;
        if f == exp || self.converts_to(f, exp) || self.widens_promise(f, exp) {
            return true;
        }
        // A function that throws or rejects with less than the type allows converts through a
        // wrapper; one that throws more into a type written without `throws` adds its errors to
        // that type's sites, and the next check converts it (#4941).
        if self.cx.fn_throws_differ(f, exp).is_some() {
            return true;
        }
        if depth > 8 {
            return false;
        }
        match (&h.kind, self.cx.ty.kind(exp).clone()) {
            (H::Tuple(es), TyKind::Tuple(ts)) if es.len() == ts.len() => {
                (es.iter().zip(ts)).all(|(e, t)| self.literal_converts(e, t, depth + 1))
            }
            (H::ArrayLit(es), TyKind::Array(t)) => {
                es.iter().all(|e| self.literal_converts(e, t, depth + 1))
            }
            (H::If { then, els, .. }, _) => {
                self.literal_converts(then, exp, depth + 1)
                    && self.literal_converts(els, exp, depth + 1)
            }
            _ => false,
        }
    }

    /// `h` converted to `exp`, which [`Self::literal_converts`] said it does: a literal is
    /// rebuilt from its elements, each converted; anything else is coerced.
    fn literal_converted(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let span = h.span;
        match (h.kind, self.cx.ty.kind(exp).clone()) {
            (H::Tuple(es), TyKind::Tuple(ts)) if h.ty != exp => {
                let hs = (es.into_iter().zip(ts))
                    .map(|(e, t)| self.literal_converted(e, t))
                    .collect();
                self.mk(H::Tuple(hs), exp, span)
            }
            (H::ArrayLit(es), TyKind::Array(t)) if h.ty != exp => {
                let hs = es
                    .into_iter()
                    .map(|e| self.literal_converted(e, t))
                    .collect();
                self.mk(H::ArrayLit(hs), exp, span)
            }
            (H::If { cond, then, els }, _) if h.ty != exp => {
                let then = Box::new(self.literal_converted(*then, exp));
                let els = Box::new(self.literal_converted(*els, exp));
                self.mk(H::If { cond, then, els }, exp, span)
            }
            (kind, _) => {
                let h = hir::Expr { kind, ..h };
                self.coerce(h, exp)
            }
        }
    }

    fn widening_fix(&mut self, found: &hir::Expr, expected: TyId, array: bool) -> String {
        let e = self.cx.display(expected);
        let name = self.place_text(found);
        if let TyKind::Tuple(ts) = self.cx.ty.kind(expected).clone() {
            return match name {
                Some(name) => {
                    let elems: Vec<String> =
                        (0..ts.len()).map(|i| format!("{name}[{i}]")).collect();
                    format!(
                        "convert a copy instead: `[{}]` (a new `{e}`)",
                        elems.join(", ")
                    )
                }
                None => format!("create a new `{e}` from its elements instead"),
            };
        }
        match (self.cx.ty.array_elem(expected).filter(|_| array), name) {
            (Some(el), Some(name)) => {
                let el = self.cx.display(el);
                format!(
                    "convert a copy instead: `[...{name}]` or `{name}.map((x): {el} => x)` (a new `{e}`)"
                )
            }
            (Some(el), None) => {
                let el = self.cx.display(el);
                format!("convert a copy instead: `(…).map((x): {el} => x)` (a new `{e}`)")
            }
            (None, _) => format!("create a new `{e}` from its fields instead"),
        }
    }
}

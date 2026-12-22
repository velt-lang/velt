//! Values of an overloaded function's type (`typeof f`, `crate::typeof_generic`): an object of
//! one field per signature, `#0`, `#1`, …, each holding that signature's function value, and
//! the function itself as an `any`, `#fn` (`typeof_generic::SET_FN`).
//!
//! - `f` where its set is expected is that object: `{ #0: f#0, #1: f#1, … }`, each field the
//!   value of signature `f#k` (`crate::overloads`) at its own (generic) function type.
//! - A call through a value of the set tries the fields in order and calls the first that
//!   accepts the arguments, as a call of `f` itself does (`overload_call`); when none does it is
//!   TS2769. The call reads that one field, so it costs what a call through a field of that
//!   signature's function type costs.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};
use crate::overloads::sig_name;
use crate::typeof_generic::{set_field, SET_FN};

use super::overload_set_casts::{ident, set_prop};

impl FnCx<'_, '_> {
    /// Overloaded function `id` where its overload set type is expected: the object of its
    /// signatures' values (`None`: no set type is expected, or `id` has no signatures here).
    pub(crate) fn overload_set_value(
        &mut self,
        id: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
    ) -> Option<hir::Expr> {
        let want_ty = self.hint(exp)?;
        let parts = self.cx.overload_set_parts(want_ty)?;
        // Another set than `f`'s own takes its signatures where they fit (`overload_set_casts`).
        if let Some(own) = self.own_set_type(id) {
            if self.cx.canon(own) != self.cx.canon(want_ty) {
                let h = self.overload_set_value(id, Some(own), want)?;
                return Some(self.coerce(h, want_ty));
            }
        }
        let mut props = vec![];
        for k in 0..parts.len() {
            let name = sig_name(&id.name, k);
            self.cx.lookup_item_at(self.module, &name, id.span)?;
            props.push(set_prop(set_field(k), ident(&name, id.span), id.span));
        }
        let whole = self.set_fn_value(ident(&id.name, id.span));
        props.push(set_prop(SET_FN.into(), whole, id.span));
        let lit = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Object(props),
            span: id.span,
        };
        Some(self.expr(&lit, Some(want_ty), want))
    }

    /// The set type of overloaded function `id` (`typeof f`), `None` when it has none.
    fn own_set_type(&mut self, id: &ast::Ident) -> Option<TyId> {
        let crate::ctx::Item::Def(d) = self.cx.lookup_item_at(self.module, &id.name, id.span)?
        else {
            return None;
        };
        self.cx.try_fn(d)?;
        let t = self.cx.generic_query_type(d, id.span)?;
        self.cx.is_overload_set(t).then_some(t)
    }

    /// One function value `h` where overload set type `exp` is expected (a written type of
    /// several call signatures, `crate::call_sigs`): the object of one field per signature, each
    /// an arrow of that signature calling the function with its parameters (`(p0, p1) => h(p0,
    /// p1)`), as an overloaded function's signature calls its implementation (`crate::
    /// overloads`): the arguments and the result convert as in any call, a narrower result with
    /// a check (`Err(h)`: `h` is no such function, or `exp` no set).
    pub(super) fn function_as_overload_set(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if h.ty == exp || self.cx.is_overload_set(h.ty) {
            return Err(h);
        }
        let is_fn = matches!(
            self.cx.ty.kind(h.ty),
            crate::hir::TyKind::FnPtr { .. } | crate::hir::TyKind::Closure(_)
        ) || self.cx.generic_sig(h.ty).is_some();
        if !is_fn {
            return Err(h);
        }
        let Some(shapes) = self.set_shapes(exp) else {
            return Err(h);
        };
        if self.frameless() {
            return self.in_frame(h, exp, false);
        }
        let span = h.span;
        // A trial, as a call of an overloaded function tries its signatures (`overload_call`):
        // a signature the function doesn't fit gives the value back, for one "mismatched
        // types" where it is used (TS2322).
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
        let given = h.clone();
        let name = format!("#overloaded{}", span.lo);
        let obj = self.calling_set(&name, h, exp, shapes);
        if self.cx.diags[diags..].iter().any(|d| d.is_error()) {
            mark.rollback(self.cx);
            self.cx.diags.truncate(diags);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            return Err(given);
        }
        Ok(obj)
    }

    /// The parameter count and rest of each signature of set type `t` ([`Self::sig_shape`]).
    pub(super) fn set_shapes(&mut self, t: TyId) -> Option<Vec<(usize, bool)>> {
        let parts = self.cx.overload_set_parts(t)?;
        parts.into_iter().map(|p| self.sig_shape(p)).collect()
    }

    /// The set of type `exp` whose signatures (of `shapes`) call the function `h`, held in a
    /// local `name`.
    pub(super) fn calling_set(
        &mut self,
        name: &str,
        h: hir::Expr,
        exp: TyId,
        shapes: Vec<(usize, bool)>,
    ) -> hir::Expr {
        let span = h.span;
        let takes = match self.cx.ty.kind(h.ty) {
            TyKind::Closure(d) => {
                let d = *d;
                (self.cx.try_fn(d)).map(|f| (f.params.len(), f.rest))
            }
            _ => self.sig_shape(h.ty),
        };
        let mut stmts = vec![];
        let fn_ty = h.ty;
        let l = self.bind_temp(name, h, &mut stmts);
        let parts = self.cx.overload_set_parts(exp).unwrap_or_default();
        let mut props = vec![];
        for (k, ((n, rest), part)) in shapes.into_iter().zip(parts).enumerate() {
            let (mut callee, mut args) = (name.to_string(), n);
            if let Some((m, false)) = takes.filter(|t| t.0 < n) {
                // A function of fewer parameters may be one of more behind its type: called
                // through the type with the signature's others, as a conversion to it is
                // (`crate::fn_hiding`), or through `any` for a generic signature, whose
                // parameters have no type here.
                let more = self.taking_more((l, fn_ty), part, span);
                match more.or_else(|| self.fn_as_any((l, fn_ty), span)) {
                    Some(w) => {
                        callee = format!("{name}+{k}");
                        self.bind_temp(&callee, w, &mut stmts);
                    }
                    None => args = m,
                }
            }
            let arrow = calling_arrow(&callee, (n, args), rest, span);
            props.push(set_prop(set_field(k), arrow, span));
        }
        let whole = self.set_fn_value(ident(name, span));
        props.push(set_prop(SET_FN.into(), whole, span));
        let lit = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Object(props),
            span,
        };
        let obj = self.expr(&lit, Some(exp), Want::Move);
        self.with_temps_value(stmts, obj)
    }

    /// The function in local `l`, of type `from`, as an `any`; `None` when it has none.
    fn fn_as_any(&mut self, (l, from): (hir::LocalId, TyId), span: Span) -> Option<hir::Expr> {
        let any = self.any_ty()?;
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let held = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), from, span);
        let held = self.share_if_place(held);
        match self.try_coerce(held, any) {
            Ok(w) if !mark.own_failed(self.cx) => Some(w),
            _ => {
                mark.rollback(self.cx);
                self.restore_trial_frames(frames);
                None
            }
        }
    }

    /// The function in local `l`, of type `from`, as one that also takes the parameters signature
    /// `part` has more, the result as it is. `None`: one of them is no plain function type, or
    /// it doesn't convert.
    fn taking_more(
        &mut self,
        (l, from): (hir::LocalId, TyId),
        part: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let TyKind::FnPtr {
            mut params,
            ret,
            throws,
            rest: false,
        } = self.cx.ty.kind(from).clone()
        else {
            return None;
        };
        let TyKind::FnPtr {
            params: want, rest, ..
        } = self.cx.ty.kind(part).clone()
        else {
            return None;
        };
        params.extend(want.into_iter().skip(params.len()));
        let to = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let held = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), from, span);
        let held = self.share_if_place(held);
        match self.try_coerce(held, to) {
            Ok(w) if !mark.own_failed(self.cx) => Some(w),
            _ => {
                mark.rollback(self.cx);
                self.restore_trial_frames(frames);
                None
            }
        }
    }

    /// The number of parameters of signature type `t` (a function type, or a generic one's
    /// `#call`), and whether its last is a rest parameter.
    pub(super) fn sig_shape(&mut self, t: TyId) -> Option<(usize, bool)> {
        if let crate::hir::TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) {
            return Some((params.len(), *rest));
        }
        let g = self.cx.generic_sig(t)?;
        Some((g.method.params.len(), g.rest))
    }

    /// `f(args)` (or `f<A>(args)`, `name` naming `f` in errors, empty when it has none) where `f` holds a value of an overload set type: the call of
    /// the first signature's field that accepts it; `Err(f)` when `f` is not of such a type.
    pub(crate) fn overload_set_call(
        &mut self,
        name: &str,
        f: hir::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.overload_sets {
            return Err(f);
        }
        let Some(parts) = self.cx.overload_set_parts(f.ty) else {
            return Err(f);
        };
        let n = parts.len();
        let call = |s: &mut Self, k: usize| {
            let key = ast::Ident {
                name: set_field(k),
                span,
            };
            match s.field_access(f.clone(), &key, Want::Borrow, span) {
                Some(field) => s.call_value_with(field, type_args, args, exp, span),
                None => s.error_expr(span),
            }
        };
        let picked = self.pick_signature(name, n, &call);
        Ok(match picked {
            Ok(k) => call(self, k),
            Err(misfits) => self.no_overload(name, misfits, args, span),
        })
    }

    /// `recv.name(args)` where field `name` of the receiver holds an overloaded function's value,
    /// or a generic function value called with type arguments (`recv.name<A>(args)`): the call
    /// through it (`Err(recv)`: no such field).
    pub(crate) fn overload_set_field_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // Only a program that wrote an overload set's type has its values; a written type argument may be for
        // a generic function value.
        if !self.cx.overload_sets && type_args.is_empty() {
            return Err(recv);
        }
        let fty = match self.field_of(recv.ty, &prop.name) {
            Some((_, t)) => Some(t),
            None => self.iface_field_of(recv.ty, &prop.name).map(|f| f.ty),
        };
        // The field call in `method_call::no_method` passes no type arguments: a generic
        // function value called with some is called here.
        let taken = |s: &mut Self, t: TyId| {
            s.cx.overload_set_parts(t).is_some()
                || (!type_args.is_empty() && s.cx.generic_sig(t).is_some())
        };
        if !fty.is_some_and(|t| taken(self, t)) {
            return Err(recv);
        }
        Ok(match self.field_access(recv, prop, Want::Borrow, span) {
            Some(f) => match self.overload_set_call(&prop.name, f, type_args, args, exp, span) {
                Ok(h) => h,
                Err(f) => self.call_value_with(f, type_args, args, exp, span),
            },
            None => self.error_expr(span),
        })
    }

    /// `a === b` (`!==`, `==`, `!=`, `Object.is`) with an operand holding an overload set
    /// value: refused (`true`), as a set is an object of its own, made at each conversion,
    /// where JavaScript compares the function itself.
    /// An object holding a set is itself, so only the operand's own type counts: a set, or a
    /// union (`T | null` included) with a set member.
    pub(crate) fn reject_set_identity(&mut self, l: &hir::Expr, r: &hir::Expr) -> bool {
        let Some(h) = [l, r].into_iter().find(|h| self.holds_set(h.ty)) else {
            return false;
        };
        let shown = self.cx.display(h.ty);
        self.set_identity_error(format!("cannot compare a `{shown}` by identity"), h.span);
        true
    }

    /// Is `t` an overload set's type, or a union (`T | null` included) with one as a member?
    fn holds_set(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        let members = match self.cx.ty.opt_payload(t) {
            Some(p) => vec![p],
            None => self.cx.union_members(t).unwrap_or_default(),
        };
        self.cx.is_overload_set(t) || members.into_iter().any(|m| self.cx.is_overload_set(m))
    }

    fn set_identity_error(&mut self, message: String, span: Span) {
        let d = velt_common::Diagnostic::error(message, span).with_note(SET_NOTE);
        self.cx.error(d);
    }

    /// `xs.includes(v)`, `indexOf`, `lastIndexOf` on an array whose elements hold an overload
    /// set: they compare the elements by identity, as `===` does (`reject_set_identity`), so
    /// they are refused (`true`).
    pub(super) fn reject_set_search(&mut self, recv: TyId, method: &str, span: Span) -> bool {
        if !matches!(method, "includes" | "indexOf" | "lastIndexOf") {
            return false;
        }
        let Some(elem) = self.cx.ty.array_elem(recv) else {
            return false;
        };
        if !self.holds_set(elem) {
            return false;
        }
        let shown = self.cx.display(elem);
        let message =
            format!("cannot search for a `{shown}` with `{method}`: it compares by identity");
        self.set_identity_error(message, span);
        true
    }

    /// `new Set<T>()`, `new Map<K, V>()` (and their weak forms) whose keys hold an overload set:
    /// keys are compared by identity, as `===` does (`reject_set_identity`), so they are refused
    /// (`true`).
    pub(super) fn reject_set_keys(&mut self, made: TyId, span: Span) -> bool {
        let TyKind::Adt(d, args) = self.cx.ty.kind(made).clone() else {
            return false;
        };
        let keyed = ["Set", "Map", "WeakSet", "WeakMap"]
            .into_iter()
            .find(|n| self.cx.prelude_adt(n) == Some(d));
        let (Some(name), Some(&key)) = (keyed, args.first()) else {
            return false;
        };
        if !self.holds_set(key) {
            return false;
        }
        let shown = self.cx.display(key);
        let message = format!("cannot use a `{shown}` as a `{name}` key: keys compare by identity");
        self.set_identity_error(message, span);
        true
    }
}

const SET_NOTE: &str = "a value of a type of several call signatures is an object Velt makes from the function, not the function itself, so comparing it would differ from JavaScript: compare the function before it becomes one";

/// `(#p0, #p1, ...#p2) => f(#p0, #p1, ...#p2)` for a signature of `n` parameters (the last a rest
/// one when `rest`), calling the function in local `f` with the first `taken` of them; its parameter and result types come
/// from the signature it is checked against.
fn calling_arrow(f: &str, (n, taken): (usize, usize), rest: bool, span: Span) -> ast::Expr {
    let ident = |name: String| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(ast::Ident { name, span }),
        span,
    };
    let names: Vec<String> = (0..n).map(|i| format!("#p{i}")).collect();
    let params = (names.iter().enumerate())
        .map(|(i, name)| ast::ArrowParam {
            name: ast::Ident {
                name: name.clone(),
                span,
            },
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: rest && i + 1 == n,
        })
        .collect();
    let args = (names.iter().enumerate().take(taken))
        .map(|(i, name)| match rest && i + 1 == n {
            true => ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind: ast::ExprKind::Spread(Box::new(ident(name.clone()))),
                span,
            },
            false => ident(name.clone()),
        })
        .collect();
    let call = ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Call {
            callee: Box::new(ident(f.to_string())),
            type_args: vec![],
            args,
            optional: false,
        },
        span,
    };
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: vec![],
            params,
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(call)),
            is_async: false,
        },
        span,
    }
}

//! Values of overload set types (`crate::typeof_generic`) converted to other function types, as
//! TypeScript relates them: each signature of the target takes a signature of the source that
//! fits it, in any order, and the source may have more of them (#5461).
//!
//! - A set (or a function with properties whose function is one) as another set, as a function
//!   type or as a generic one: [`FnCx::set_as_fns`]. A signature written the same is taken
//!   first, then one of the same number of parameters and bounds, then any that converts. The
//!   function itself (`typeof_generic::SET_FN`) goes along.
//! - An `any` as a set: [`FnCx::dynamic_as_set`]. Each signature calls the value through `any`,
//!   as a conversion to one function type does (`dynamic_as_fn`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};
use crate::typeof_generic::{set_field, SET_FN};

/// The distance of a signature that takes fewer parameters ([`FnCx::signature_distance`]).
const FEWER: u32 = 4;

/// The local that holds an `any` converted to a set: a call's `TypeError` names it.
const HELD_ANY: &str = "the value converted to a function type";

impl FnCx<'_, '_> {
    /// Set value `h` as `exp`, another set or a function type (module docs); `cast`: written with
    /// `as`, so a signature may also be asserted. `Err(h)`: `h` is no set, `exp` no such type, or
    /// a signature of `exp` fits none of `h`'s.
    pub(super) fn set_as_fns(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        cast: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.overload_sets || h.ty == exp {
            return Err(h);
        }
        let to_set = self.cx.overload_set_parts(exp);
        let to_fn =
            matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) || self.cx.is_generic_fn(exp);
        if to_set.is_none() && !to_fn {
            return Err(h);
        }
        // The function of a function with properties.
        let call = self.cx.call_type(h.ty);
        let Some(from) = self.cx.overload_set_parts(call.unwrap_or(h.ty)) else {
            return Err(h);
        };
        if self.frameless() {
            return self.in_frame(h, exp, cast);
        }
        let cast = cast || self.framed_cast;
        let span = h.span;
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
        let given = h.clone();
        let h = match call {
            Some(_) => self.callable_as_plain_fn(h),
            None => h,
        };
        let name = format!("#set{}", span.lo);
        let mut stmts = vec![];
        let l = self.bind_temp(&name, h, &mut stmts);
        let made = match &to_set {
            None => self.set_part_as((l, call.unwrap_or(given.ty)), &from, exp, cast, span),
            Some(parts) => self.set_from_parts(&name, l, &from, (parts, exp), cast, span),
        };
        match made {
            Some(v) => Ok(self.with_temps_value(stmts, v)),
            None => {
                mark.rollback(self.cx);
                self.cx.diags.truncate(diags);
                self.call_temps.truncate(temps);
                self.restore_trial_frames(frames);
                Err(given)
            }
        }
    }

    /// `h` converted to `exp`, one of them a set, where no frame holds the temporaries this takes
    /// (`frameless`: a field initializer, a module constant): in a closure called in place,
    /// `(f => f)(h)`, whose result converts. `Err(h)`: it doesn't convert.
    pub(super) fn in_frame(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        cast: bool,
    ) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
        let name = "#framed";
        let param = ast::ArrowParam {
            name: ast::Ident {
                name: name.into(),
                span,
            },
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![param].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(ident(name, span))),
            is_async: false,
        };
        let throws = self.cx.ty.never;
        let fn_ty = self.cx.ty.intern(TyKind::FnPtr {
            params: vec![h.ty],
            ret: exp,
            throws,
            rest: false,
        });
        let outer = std::mem::replace(&mut self.framed_cast, cast);
        let f = self.closure(&synth(arrow, span), Some(fn_ty), true);
        self.framed_cast = outer;
        if mark.own_failed(self.cx) {
            mark.rollback(self.cx);
            self.cx.diags.truncate(diags);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            return Err(h);
        }
        let mut h = h;
        crate::body::places::set_place_mode(&mut h, hir::UseMode::Move);
        let call = hir::ExprKind::Call {
            callee: hir::Callee::Indirect(Box::new(f)),
            args: vec![h],
        };
        Ok(self.mk(call, exp, span))
    }

    /// The set of type `exp` (of signatures `parts`) of the set in local `l` (`name`), whose
    /// signatures are `from`: each signature's value held in a local, then the object of them.
    fn set_from_parts(
        &mut self,
        name: &str,
        l: hir::LocalId,
        from: &[TyId],
        (parts, exp): (&[TyId], TyId),
        cast: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let set = self.f.locals[l.0 as usize].ty;
        let mut stmts = vec![];
        let mut props = vec![];
        for (k, &part) in parts.iter().enumerate() {
            let v = self.set_part_as((l, set), from, part, cast, span)?;
            let held = format!("{name}.{k}");
            self.bind_temp(&held, v, &mut stmts);
            props.push(set_prop(set_field(k), ident(&held, span), span));
        }
        let whole = ast::ExprKind::Member {
            object: Box::new(ident(name, span)),
            prop: ast::Ident {
                name: SET_FN.into(),
                span,
            },
            optional: false,
        };
        props.push(set_prop(SET_FN.into(), synth(whole, span), span));
        let lit = synth(ast::ExprKind::Object(props), span);
        let errors = crate::body::recheck::Mark::here(self.cx);
        let v = self.expr(&lit, Some(exp), Want::Move);
        (!errors.own_failed(self.cx)).then(|| self.with_temps_value(stmts, v))
    }

    /// The signature of the set in local `l` (of type `set`, signatures `from`) that fits
    /// function type `part`, as a `part` (module docs).
    fn set_part_as(
        &mut self,
        (l, set): (hir::LocalId, TyId),
        from: &[TyId],
        part: TyId,
        cast: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let mut order: Vec<(u32, usize)> = (from.iter().enumerate())
            .map(|(k, &f)| (self.signature_distance(f, part), k))
            .collect();
        order.sort_unstable();
        for asserted in [false, true] {
            if asserted && !cast {
                return None;
            }
            for &(far, k) in &order {
                let mark = crate::body::recheck::Mark::here(self.cx);
                let frames = self.trial_frames();
                let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
                let held = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), set, span);
                let key = ast::Ident {
                    name: set_field(k),
                    span: Span::new(span.file, span.lo, span.lo),
                };
                let field = self.field_access(held, &key, Want::Borrow, span)?;
                let field = self.share_if_place(field);
                let v = match asserted {
                    false => self.try_coerce(field, part),
                    true => self.assert_value(field, part, span),
                };
                match v {
                    Ok(v) if !mark.own_failed(self.cx) => {
                        let whole = (far == FEWER).then(|| self.set_fn_as((l, set), part, span));
                        return Some(whole.flatten().unwrap_or(v));
                    }
                    _ => {
                        mark.rollback(self.cx);
                        self.cx.diags.truncate(diags);
                        self.call_temps.truncate(temps);
                        self.restore_trial_frames(frames);
                    }
                }
            }
        }
        None
    }

    /// The function of the set in local `l` (of type `set`) as a `part`, called through `any`:
    /// where the signature that fits takes fewer parameters, whose calls would leave out
    /// arguments the function may read. `None`: it has no conversion through `any`.
    fn set_fn_as(
        &mut self,
        (l, set): (hir::LocalId, TyId),
        part: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let (n, _) = self.sig_shape(part)?;
        let held = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), set, span);
        let key = ast::Ident {
            name: SET_FN.into(),
            span: Span::new(span.file, span.lo, span.lo),
        };
        let whole = self.field_access(held, &key, Want::Borrow, span)?;
        let whole = self.share_if_place(whole);
        match self.cx.is_generic_fn(part) {
            true => self.dynamic_as_generic(whole, part),
            false => self.dynamic_as_fn(whole, part, n).ok(),
        }
    }

    /// How far signature type `from` is from `to` as written: 0 the same type, 1 the same
    /// parameter count, rest and bounds, 2 the same count and rest, 3 one taking more
    /// parameters, [`FEWER`] one taking fewer.
    fn signature_distance(&mut self, from: TyId, to: TyId) -> u32 {
        if self.cx.canon(from) == self.cx.canon(to) {
            return 0;
        }
        let (Some(a), Some(b)) = (self.sig_shape(from), self.sig_shape(to)) else {
            return FEWER;
        };
        if a != b {
            return if a.1 || a.0 > b.0 { 3 } else { FEWER };
        }
        let bounds = |s: &mut Self, t: TyId| {
            (s.cx.generic_sig(t)).map(|g| (g.args, g.method.generics.constraints.clone()))
        };
        match bounds(self, from) == bounds(self, to) {
            true => 1,
            false => 2,
        }
    }

    /// The `any` value `h` as overload set type `exp` (module docs); `None` when a signature has
    /// no conversion through `any` (a promise's result).
    pub(super) fn dynamic_as_set(&mut self, h: hir::Expr, exp: TyId) -> Option<hir::Expr> {
        let shapes = self.set_shapes(exp)?;
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let (diags, temps) = (self.cx.diags.len(), self.call_temps.len());
        let outer = std::mem::replace(&mut self.dyn_fn.forwarding, true);
        let v = self.calling_set(HELD_ANY, h, exp, shapes);
        self.dyn_fn.forwarding = outer;
        if !mark.own_failed(self.cx) {
            return Some(v);
        }
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        None
    }

    /// `f`, the function a set is made from, as the value of its [`SET_FN`] field: `f` where it
    /// converts to `any`, else `undefined` (a generic function value, which no `any` holds yet).
    pub(super) fn set_fn_value(&mut self, f: ast::Expr) -> ast::Expr {
        let Some(any) = self.any_ty() else {
            return f;
        };
        let fits = self.trial_with(|s| {
            let h = s.expr(&f, Some(any), Want::Move);
            s.coerce(h, any).ty
        });
        match fits {
            Some(_) => f,
            None => {
                let span = f.span;
                ident("undefined", span)
            }
        }
    }
}

/// `name: value`, a field the compiler writes (an empty key span) in a set's object.
pub(super) fn set_prop(name: String, value: ast::Expr, span: Span) -> ast::ObjectProp {
    let key = ast::Ident {
        name,
        span: Span::new(span.file, span.lo, span.lo),
    };
    ast::ObjectProp::KeyValue(key, value)
}

pub(super) fn ident(name: &str, span: Span) -> ast::Expr {
    let id = ast::Ident {
        name: name.to_string(),
        span,
    };
    synth(ast::ExprKind::Ident(id), span)
}

fn synth(kind: ast::ExprKind, span: Span) -> ast::Expr {
    super::callback::synth(kind, span)
}

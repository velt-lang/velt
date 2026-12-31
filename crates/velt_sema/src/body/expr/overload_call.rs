//! Calls of TypeScript-form overloads (`crate::overloads`): `f(args)`, `o.m(args)` and
//! `C.m(args)` try the signatures `f#0`, `f#1`, ... in order and call the first that accepts
//! the arguments, as `tsc` does; when none does the error is TS2769, with why each one failed.
//! In a signature's own body the name is the implementation. Each try is checked and rolled
//! back (`recheck::Mark`), so only a call of an overloaded name pays for it.
//!
//! A signature's body returns the implementation's result as its own type. When that is
//! narrower (a member of the implementation's union result), the conversion tests the member
//! and panics on another one: `checked_narrow`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::overload_any::Set;
use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::hir::{self, ExprKind as H, PatKind as P, TyId, TyKind, UseMode};
use crate::overloads::{sig_name, sig_of};

/// Why each signature rejected a call (its first error, and where), in order.
pub(super) type Misfits = Vec<(String, Span)>;

impl FnCx<'_, '_> {
    /// Is the body being checked signature `name#k` of an overload set, whose calls of `name`
    /// are its implementation?
    pub(crate) fn in_signature_of(&self, name: &str) -> bool {
        self.signature_body()
            .is_some_and(|own| sig_of(&own) == Some(name))
    }

    /// The name of the signature whose body is being checked.
    pub(crate) fn signature_body(&self) -> Option<String> {
        if !self.cx.has_overloads || !self.outer.is_empty() {
            return None;
        }
        let d = self.body_def?;
        let src = self.cx.fn_info(d).source.get()?;
        let name = &crate::body::defaults::fn_sig_ast(src).name.name;
        sig_of(name).is_some().then(|| name.clone())
    }

    /// `name(args)` where `name` is an overloaded function: the call of the first signature
    /// that accepts it (`None`: `name` has no signatures here).
    pub(crate) fn overloaded_call(
        &mut self,
        id: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.in_signature_of(&id.name) {
            return None;
        }
        let mut sigs = vec![];
        loop {
            let name = sig_name(&id.name, sigs.len());
            match self.cx.lookup_item_at(self.module, &name, id.span) {
                Some(Item::Def(_)) => sigs.push(ast::Ident {
                    name,
                    span: id.span,
                }),
                _ => break,
            }
        }
        if sigs.is_empty() {
            return None;
        }
        // A defaulted arrow parameter takes `undefined` (`crate::overload_adapter`).
        let owned = crate::overload_adapter::optional_defaults(args);
        let args = owned.as_deref().unwrap_or(args);
        let set = Set {
            name: &id.name,
            sigs: sigs.len(),
            args,
            typed: !type_args.is_empty(),
            recv: None,
            exp,
        };
        let h = self.set_call(set, span, |s, k| match k {
            Some(k) => s.named_call(&sigs[k], type_args, args, exp, span),
            None => s.named_call(id, type_args, args, None, span),
        });
        self.async_through_cast(&h);
        Some(h)
    }

    /// Is `t` a promise, or can it hold one (`number | Promise<number>`, `Promise<T> | undefined`)?
    fn may_hold_promise(&mut self, t: TyId) -> bool {
        let inner = self.cx.ty.opt_payload(t).unwrap_or(t);
        let members = self.cx.union_members(inner).unwrap_or_default();
        [t, inner]
            .iter()
            .chain(members.iter())
            .any(|&m| self.cx.ty.promise_payload(m).is_some())
    }

    /// A call of signature `h` passing an async callback (one that returns a promise) where the
    /// signature takes a callback whose rest is typed by a type parameter: the signature passes
    /// it to the implementation as a function of `unknown` values (`rest_param_cast`), and a
    /// promise can't be returned through one yet (#924). Refused here, not a `TypeError` when
    /// the implementation calls it.
    fn async_through_cast(&mut self, h: &hir::Expr) {
        let H::Call {
            callee: hir::Callee::Def(d, _),
            args,
        } = &h.kind
        else {
            return;
        };
        let Some(params) = self.cx.try_fn(*d).map(|f| f.params.clone()) else {
            return;
        };
        for (p, a) in params.iter().zip(args) {
            let rest_param = matches!(self.cx.ty.kind(p.ty), TyKind::FnPtr { params: ps, rest: true, .. }
                if ps.last().is_some_and(|&l| matches!(self.cx.ty.kind(l), TyKind::Param(_))));
            let promised = match self.cx.ty.kind(a.ty) {
                TyKind::FnPtr { ret, .. } => {
                    let ret = *ret;
                    self.may_hold_promise(ret)
                }
                _ => false,
            };
            if rest_param && promised {
                self.cx.error(
                    Diagnostic::error(
                        "an async callback can't be passed here yet: the overload's implementation calls it as a function of `unknown` values, which can't return a promise yet (#924)",
                        a.span,
                    )
                    .with_note("make the callback return its value, not a promise"),
                );
            }
        }
    }

    /// Overloaded function `name` used as a value where a function type is expected: the
    /// first signature `name#k` that converts to that type, as `tsc` picks it (`None`: `name`
    /// has no signatures, no function type is expected, or none fits; the implementation is
    /// the value then).
    pub(crate) fn overloaded_fn_value(
        &mut self,
        id: &ast::Ident,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let want = self.hint(exp)?;
        if !matches!(self.cx.ty.kind(want), hir::TyKind::FnPtr { .. })
            || self.in_signature_of(&id.name)
        {
            return None;
        }
        let mut sigs = vec![];
        loop {
            let name = sig_name(&id.name, sigs.len());
            match self.cx.lookup_item_at(self.module, &name, id.span) {
                Some(Item::Def(d)) => sigs.push((
                    d,
                    ast::Ident {
                        name,
                        span: id.span,
                    },
                )),
                _ => break,
            }
        }
        let value = |s: &mut Self, k: usize| {
            let (d, ident) = &sigs[k];
            let h = s.fn_ref(*d, ident, Some(want));
            s.try_coerce(h, want).ok()
        };
        let picked = (0..sigs.len()).find(|&k| {
            let mark = crate::body::recheck::Mark::here(self.cx);
            let frames = self.trial_frames();
            let diags = self.cx.diags.len();
            let fits = value(self, k).is_some() && !mark.own_errors(self.cx);
            mark.rollback(self.cx);
            self.cx.diags.truncate(diags);
            self.restore_trial_frames(frames);
            fits
        })?;
        value(self, picked)
    }

    /// `recv.name(args)` where the receiver's type has signatures `name#k`: `Ok` with the call
    /// of the first that accepts it, `Err` with the receiver when there are none.
    pub(crate) fn overloaded_method_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.overloaded_methods.contains(&prop.name) || self.calls_whole(&prop.name) {
            return Err(recv);
        }
        let mut sigs = vec![];
        loop {
            let name = sig_name(&prop.name, sigs.len());
            if !self.method_exists(recv.ty, &name) {
                break;
            }
            sigs.push(ast::Ident {
                name,
                span: prop.span,
            });
        }
        if sigs.is_empty() {
            return Err(recv);
        }
        // A defaulted arrow parameter takes `undefined` (`crate::overload_adapter`).
        let owned = crate::overload_adapter::optional_defaults(args);
        let args = owned.as_deref().unwrap_or(args);
        let set = Set {
            name: &prop.name,
            sigs: sigs.len(),
            args,
            typed: !type_args.is_empty(),
            recv: Some(recv.ty),
            exp,
        };
        Ok(self.set_call(set, span, |s, k| {
            let (name, exp) = k.map_or((prop, None), |k| (&sigs[k], exp));
            s.method_call_at(recv.clone(), name, type_args, args, exp, span, false)
        }))
    }

    /// `C.name(args)` of an overloaded static method of class `d` (`None`: not overloaded).
    #[allow(clippy::too_many_arguments)] // `static_call_as` plus the class
    pub(crate) fn overloaded_static_call(
        &mut self,
        d: hir::DefId,
        this_class: hir::DefId,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if !self.cx.overloaded_methods.contains(&prop.name) || self.calls_whole(&prop.name) {
            return None;
        }
        let mut sigs = vec![];
        loop {
            let name = sig_name(&prop.name, sigs.len());
            if self.find_static(d, &name).is_err() {
                break;
            }
            sigs.push(ast::Ident {
                name,
                span: prop.span,
            });
        }
        if sigs.is_empty() {
            return None;
        }
        // A defaulted arrow parameter takes `undefined` (`crate::overload_adapter`).
        let owned = crate::overload_adapter::optional_defaults(args);
        let args = owned.as_deref().unwrap_or(args);
        let set = Set {
            name: &prop.name,
            sigs: sigs.len(),
            args,
            typed: !type_args.is_empty(),
            recv: None,
            exp,
        };
        Some(self.set_call(set, span, |s, k| {
            let (name, exp) = k.map_or((prop, None), |k| (&sigs[k], exp));
            s.static_call_as(d, this_class, name, type_args, args, exp, span)
        }))
    }

    /// The first of `n` signatures whose call (`call(k)`, checked as a try and rolled back)
    /// reports no error, or each one's first error. One that takes a call's result as an array,
    /// a tuple that has to be a new one (`tuple_to_array.rs`), is known to fit only once every
    /// body is checked: a later signature that reports no error goes before it.
    pub(super) fn pick_signature(
        &mut self,
        name: &str,
        n: usize,
        mut call: impl FnMut(&mut Self, usize) -> hir::Expr,
    ) -> Result<usize, Misfits> {
        let mut misfits = vec![];
        let mut unsure = None;
        for k in 0..n {
            let mark = crate::body::recheck::Mark::here(self.cx);
            let frames = self.trial_frames();
            let diags = self.cx.diags.len();
            let temps = self.call_temps.len();
            let fresh = self.cx.fresh_checks.len();
            call(self, k);
            // Not an error of a body the try checked on demand: that one is the other function's.
            let first = mark.own_diags(self.cx).find(|d| d.is_error()).map(|d| {
                let why = match d.notes.first() {
                    Some(note) => format!("{} ({note})", d.message),
                    None => d.message.clone(),
                };
                let at = d.labels.first().map_or(Span::DUMMY, |l| l.span);
                (why.replace(&sig_name(name, k), name), at)
            });
            let rebuilds = self.cx.rebuilds_tuple(fresh);
            mark.rollback(self.cx);
            self.cx.diags.truncate(diags);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            match first {
                None if rebuilds => unsure = unsure.or(Some(k)),
                None => return Ok(k),
                Some(m) => misfits.push(m),
            }
        }
        unsure.ok_or(misfits)
    }

    /// TS2769: no signature of `name` accepts the call; reported at the argument the first
    /// signature rejected, as `tsc` does (at the call when it rejected another part of it).
    pub(super) fn no_overload(
        &mut self,
        name: &str,
        misfits: Misfits,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let n = misfits.len();
        let at = misfits
            .first()
            .and_then(|(_, at)| {
                args.iter()
                    .find(|a| a.span.file == at.file && a.span.lo <= at.lo && at.hi <= a.span.hi)
            })
            .map_or(span, |a| a.span);
        let msg = match name {
            "" => "no overload matches this call".to_string(),
            _ => format!("no overload of `{name}` matches this call"),
        };
        let mut d = Diagnostic::error(msg, at);
        for (k, (why, _)) in misfits.into_iter().enumerate() {
            d = d.with_note(format!("overload {} of {n}: {why}", k + 1));
        }
        self.cx.error(d);
        self.check_args_loose(args);
        self.error_expr(span)
    }

    /// `return e;` in a signature's body: the implementation's result as the signature's
    /// result type `ret`, tested when it is a wider union (`checked_narrow`), or converted as
    /// `as` converts when the implementation returns `unknown` or `any` (checked at run time;
    /// TypeScript relates the two either way, TS2394, and Node never tests the value). It is
    /// stored into the site of the signature's written result, as any `return` is
    /// (`returned`): a `Promise<R>` there rejects with what the implementation's promise rejects
    /// with, as TypeScript writes no error type (`throws::promise_sites`).
    pub(crate) fn signature_result(&mut self, e: &ast::Expr, ret: TyId) -> hir::Expr {
        let site = self.return_site(ret);
        let outer = self.set_target(site);
        let h = self.signature_value(e, ret, site);
        self.set_target(outer);
        h
    }

    fn signature_value(&mut self, e: &ast::Expr, ret: TyId, site: Option<Span>) -> hir::Expr {
        // The implementation's call takes it before its arguments are checked, so no call
        // among them sees it (`signature_slots`).
        // `return await f(a)` matches the implementation's promise of the result.
        let hint = match e.kind {
            ast::ExprKind::Await(_) => self.cx.ty.promise(ret),
            _ => ret,
        };
        self.signature_result_hint = Some(hint);
        self.signature_unfixed.clear();
        self.in_signature_call = true;
        let h = self.expr(e, None, Want::Move);
        self.in_signature_call = false;
        self.signature_result_hint = None;
        let unfixed = std::mem::take(&mut self.signature_unfixed);
        if self.cx.ty.has_error(h.ty) {
            return h;
        }
        let before = self.cx.diags.len();
        let h = self.signature_conversion(h, ret, site);
        self.signature_misfit(before, &unfixed);
        h
    }

    /// The implementation's result `h` converted to the signature's `ret`.
    pub(super) fn signature_conversion(
        &mut self,
        h: hir::Expr,
        ret: TyId,
        site: Option<Span>,
    ) -> hir::Expr {
        // Before the conversion, which needs the error types to match (`stored_into`).
        self.flow_into(&h, site);
        if self.cx.dynamic(h.ty).is_some() && self.cx.dynamic(ret).is_none() {
            return self.cast_dynamic(h, ret);
        }
        // A promise of an `any` as one of a type: the same promise, whose value is checked when it
        // comes. Awaiting it would settle the call later than Node does.
        let promised = |s: &Self, t| {
            s.cx.ty
                .promise_payload(t)
                .map(|v| s.cx.dynamic(v).is_some())
        };
        if promised(self, h.ty) == Some(true) && promised(self, ret) == Some(false) {
            if let Some(any) = self.any_ty() {
                let h = self.coerce(h, any);
                return self.cast_dynamic(h, ret);
            }
        }
        match self.try_coerce_clean(h, ret) {
            Ok(h) => h,
            Err(h) if self.checked_narrows(h.ty) => self.checked_narrow(h, ret),
            Err(h) => match self.checked_result(h, ret) {
                Ok(h) => h,
                Err(h) => self.checked_narrow(h, ret),
            },
        }
    }

    /// `try_coerce` of a result that is converted another way when it fails: the locals a
    /// failed attempt declared (an option's `<some>`) are dropped again, so the conversion
    /// tried next numbers its own the same however far this one got (it gets further with
    /// error-set variables than without, and the VIR of the two must not differ).
    fn try_coerce_clean(&mut self, h: hir::Expr, to: TyId) -> Result<hir::Expr, hir::Expr> {
        let n = self.f.locals.len();
        let r = self.try_coerce(h, to);
        if r.is_err() {
            self.drop_locals_from(n);
        }
        r
    }

    /// Drops the locals declared since there were `n`, which nothing that is kept names.
    fn drop_locals_from(&mut self, n: usize) {
        self.f.locals.truncate(n);
        self.f.kinds.truncate(n);
        for s in &mut self.f.scopes {
            s.members.retain(|(l, _)| (l.0 as usize) < n);
        }
    }

    /// Would `h` convert to `to`? Nothing of the try stays in the function. The answer may be one the program asks
    /// once (what a JSX runtime takes): the body checked first would have the try's locals else, and not have them
    /// when it is checked again after an edit (`velt dev`).
    pub(crate) fn would_convert(&mut self, h: hir::Expr, to: TyId) -> bool {
        let n = self.f.locals.len();
        let converts = self.try_coerce(h, to).is_ok();
        self.drop_locals_from(n);
        converts
    }

    /// Does [`Self::checked_narrow`] apply to a result of type `t` (a union, or nullable)?
    fn checked_narrows(&self, t: TyId) -> bool {
        let inner = self.cx.ty.opt_payload(t).unwrap_or(t);
        self.cx.ty.opt_payload(t).is_some() || self.cx.union_def(inner).is_some()
    }

    /// The implementation's result `h` as the signature's `ret` where it converts only with a
    /// check: a function, or an object with one, whose result is an `unknown` (or a promise of
    /// one) where the signature promises a type (sigx's `serverFn`, #379): converted as an
    /// interface adapter converts (`adapting`), through a wrapper whose results are checked
    /// when they come (a TypeError naming the value, a documented difference from Node, where
    /// TypeScript trusts the implementation). Only reached when the types don't match.
    /// Is `t` a function or callable object, or does it hold one (an option of one, a member of
    /// a union)? Where a function result may convert with a check (`checked_result`).
    fn callable_target(&mut self, t: TyId) -> bool {
        let inner = self.cx.ty.opt_payload(t).unwrap_or(t);
        let members = self.cx.union_members(inner).unwrap_or_default();
        let one = |s: &Self, t: TyId| {
            matches!(s.cx.ty.kind(t), TyKind::FnPtr { .. }) || s.cx.is_callable_object(t)
        };
        one(self, t) || one(self, inner) || members.iter().any(|&m| one(self, m))
    }

    fn checked_result(&mut self, h: hir::Expr, ret: TyId) -> Result<hir::Expr, hir::Expr> {
        // Only a function or a callable object: an array, object or interface value converted
        // by an adapter would be a copy, where TypeScript returns the implementation's own.
        let callable = self.callable_target(ret);
        if !callable {
            return Err(h);
        }
        let was = std::mem::replace(&mut self.adapting, true);
        let r = self.try_coerce(h, ret);
        self.adapting = was;
        r
    }

    /// `h` (a union, or nullable) as `target`: a `match` on its member, converting each member
    /// that is a `target` and panicking on the others. An error when no member is one.
    fn checked_narrow(&mut self, h: hir::Expr, target: TyId) -> hir::Expr {
        let span = h.span;
        let sty = h.ty;
        let (inner, nullable) = match self.cx.ty.opt_payload(sty) {
            Some(p) => (p, true),
            None => (sty, false),
        };
        let union = self.cx.union_def(inner).map(|(def, _)| def);
        let members = match union {
            Some(_) => self.cx.union_members(inner).unwrap_or_default(),
            None => vec![inner],
        };
        let name = self
            .signature_body()
            .and_then(|s| sig_of(&s).map(str::to_string))
            .unwrap_or_default();
        let target_name = self.cx.display(target);
        let mut arms = vec![];
        let mut fits = false;
        let panic_arm = |s: &mut Self, member: String| {
            let msg = format!(
                "overload `{name}` returned a `{member}` where its signature promises a `{target_name}`"
            );
            let msg = s.str_lit(&msg, span);
            s.intrinsic(hir::Intrinsic::Panic, vec![msg], s.cx.ty.never, span)
        };
        if nullable {
            let null = self.mk(H::Lit(hir::Lit::Null), sty, span);
            // The result's `null` or `undefined` where the signature's type holds it (`Def |
            // undefined` out of `App | Def | undefined`) is that type's.
            let nothings = (self.cx.ty.nothing_of(sty), self.cx.ty.nothing_of(target));
            let kept = matches!(nothings, (Some(from), Some(to)) if from.within(to))
                && self.cx.ty.opt_payload(target).is_some();
            let body = match kept {
                true => {
                    fits = true;
                    self.mk(H::Lit(hir::Lit::Null), target, span)
                }
                false => match self.try_coerce(null, target) {
                    Ok(b) => {
                        fits = true;
                        b
                    }
                    Err(_) => {
                        let word = nothings.0.map_or("null", |n| n.word());
                        panic_arm(self, word.to_string())
                    }
                },
            };
            arms.push(hir::Arm {
                pat: self.pat(P::None, sty, span),
                guard: None,
                body,
            });
        }
        for (v, m) in members.iter().enumerate() {
            let mode = match self.cx.is_copy(*m) {
                true => UseMode::Copy,
                false => UseMode::Move,
            };
            let b = self.new_local("<result>", *m, false, span, LocalKind::Bind);
            let bind = self.pat(P::Binding(b, mode), *m, span);
            let mut pat = match union {
                Some(def) => self.pat(
                    P::Variant {
                        def,
                        variant: v as u32,
                        args: vec![bind],
                    },
                    inner,
                    span,
                ),
                None => bind,
            };
            if nullable {
                pat = self.pat(P::Some(Box::new(pat)), sty, span);
            }
            let read = self.mk(H::Local(b, mode), *m, span);
            // A function member into a function target (`(() => R) | undefined`): converted
            // with a check, as a plain result is (`checked_result`).
            let converted = self
                .try_coerce_clean(read, target)
                .or_else(|read| self.checked_result(read, target));
            let body = match converted {
                Ok(b) => {
                    fits = true;
                    b
                }
                Err(_) => {
                    let member = self.cx.display(*m);
                    match self.tested_conversion(b, *m, target, span) {
                        Some(mut tested) => {
                            fits = true;
                            tested.push(hir::Arm {
                                pat: self.pat(P::Wildcard, *m, span),
                                guard: None,
                                body: panic_arm(self, member),
                            });
                            let scrutinee = self.mk(H::Local(b, UseMode::Borrow), *m, span);
                            let kind = H::Match {
                                scrutinee: Box::new(scrutinee),
                                arms: tested,
                            };
                            self.mk(kind, target, span)
                        }
                        None => panic_arm(self, member),
                    }
                }
            };
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        if !fits {
            let found = self.cx.display(sty);
            self.cx.error(
                Diagnostic::error("mismatched types", span)
                    .with_note(format!("expected {target_name}, found {found}")),
            );
            return self.error_expr(span);
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        self.mk(kind, target, span)
    }

    /// The arms that convert local `b` of type `m` to `target` after a test, when one can tell:
    /// `"a"` out of a `string` by comparing (each literal of `target` whose base is `m`), a
    /// class out of a base class or an interface by `instanceof`. `None` when neither applies.
    fn tested_conversion(
        &mut self,
        b: hir::LocalId,
        m: TyId,
        target: TyId,
        span: Span,
    ) -> Option<Vec<hir::Arm>> {
        let mut arms = vec![];
        let lits = match self.cx.lit_value(target) {
            Some(_) => vec![target],
            None => self.cx.union_members(target).unwrap_or_default(),
        };
        for t in lits {
            let Some(v) = self.cx.lit_value(t) else {
                continue;
            };
            if self.cx.lit_base(&v) != m {
                continue;
            }
            let lit = match v {
                hir::LitValue::Str(s) => hir::Lit::Str(s),
                hir::LitValue::Bool(x) => hir::Lit::Bool(x),
                hir::LitValue::Int(_, n) if n >= 0 => {
                    hir::Lit::Int(velt_common::U128::new(n as u128))
                }
                _ => continue,
            };
            let value = self.lit_const(t, span);
            let Ok(body) = self.try_coerce(value, target) else {
                continue;
            };
            arms.push(hir::Arm {
                pat: self.pat(P::Lit(lit), m, span),
                guard: None,
                body,
            });
        }
        if let Some((class, _)) = self.cx.class_of(target) {
            if let Ok(crate::body::expr::downcast::Instance::Maybe(sub)) =
                self.instance_kind(m, class)
            {
                let read = self.mk(H::Local(b, UseMode::Move), m, span);
                let down = self.mk(H::Downcast(Box::new(read)), sub, span);
                if let Ok(body) = self.try_coerce(down, target) {
                    arms.push(hir::Arm {
                        pat: self.pat(P::InstanceOf(class), m, span),
                        guard: None,
                        body,
                    });
                }
            }
        }
        (!arms.is_empty()).then_some(arms)
    }
}

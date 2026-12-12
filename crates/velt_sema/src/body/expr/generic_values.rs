//! Generic closures (#943): an arrow with type parameters (`<U>(y: U): U => y`), or any arrow
//! where a generic function type is expected (`(x) => x` as a `<T>(x: T) => T`, whose
//! parameters then have the type's type parameters, as TypeScript's contextual typing gives
//! them). The closure's own type parameters follow the enclosing function's (closures share
//! their numbering), so its def is generic over both, and its value is an interface value of
//! the generic function type (`crate::generic_fns`): a `ToDyn` through an implementation for
//! the closure's own type `Closure(def)` whose one method is the closure. Lowering instantiates
//! the closure's code for each entry of the interface's table (hir_encodings.md "Generic
//! function values").

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::defs::Bound;
use crate::defs::{BodyState, DefInfo, GlobalInfo, GlobalSrc};
use crate::generic_fns::FnParts;

use crate::hir::{self, DefId, ExprKind as H, ImplDef, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is arrow `e` a generic closure where `exp` is expected (module docs)?
    pub(super) fn is_generic_closure(&self, e: &ast::Expr, exp: Option<TyId>) -> bool {
        let ast::ExprKind::Arrow { type_params, .. } = &e.kind else {
            return false;
        };
        // Also as an optional value (`f?: Id`, `Id | undefined`).
        !type_params.is_empty()
            || self
                .hint(exp)
                .is_some_and(|t| self.cx.generic_sig(t).is_some())
    }

    /// Generic closure `e` (an arrow) as a value of generic function type `exp`, or of the
    /// generic function type of its own signature (its type parameters and typed parameters,
    /// its result inferred unless written) where none is expected.
    pub(super) fn generic_closure(&mut self, e: &ast::Expr, exp: Option<TyId>) -> hir::Expr {
        let ast::ExprKind::Arrow {
            type_params,
            params,
            ret,
            throws,
            body,
            is_async,
        } = &e.kind
        else {
            unreachable!("ICE: generic closure of a non-arrow expression")
        };
        let exp = self.hint(exp);
        let g = exp.and_then(|t| self.cx.generic_sig(t));
        if let Some(arrow) = g.as_ref().and_then(|g| self.rest_items_arrow(e, g)) {
            return self.generic_closure(&arrow, exp);
        }
        if g.is_none() && (type_params.is_empty() || params.iter().any(|p| p.ty.is_none())) {
            return self.generic_arrow_without_type(e.span);
        }
        let own = g
            .as_ref()
            .map_or(type_params.len(), |g| g.method.generics.len());
        if !type_params.is_empty() && type_params.len() != own {
            let shown = self.cx.display(exp.unwrap_or(self.cx.ty.error));
            self.cx.err(
                format!(
                    "this arrow function has {} type parameter(s), but `{shown}` has {own}",
                    type_params.len()
                ),
                e.span,
            );
            return self.error_expr(e.span);
        }
        let m = self.env.params.len();
        let names: Vec<String> = match (&g, type_params.is_empty()) {
            (Some(g), true) => g.method.generics.names.clone(),
            _ => type_params.iter().map(|p| p.name.name.clone()).collect(),
        };
        // The type's signature in the closure's numbering: its arguments as they are here, its
        // own type parameters after the enclosing function's.
        let mut map = g.as_ref().map_or(vec![], |g| g.args.clone());
        map.push(self.cx.ty.error);
        for k in 0..own {
            map.push(self.cx.ty.param((m + k) as u32));
        }
        let saved = (
            self.env.params.clone(),
            self.bounds.clone(),
            self.constraints.clone(),
        );
        self.env.params.extend(names.iter().cloned());
        self.bounds.resize(m, vec![]);
        if !self.constraints.is_empty() {
            self.constraints.resize(m, None);
        }
        let (bounds, constraints) = match (&g, type_params.is_empty()) {
            (Some(g), true) => {
                let bounds: Vec<Vec<Bound>> = (g.method.generics.bounds.iter())
                    .map(|bs| {
                        bs.iter()
                            .map(|b| Bound {
                                iface: b.iface,
                                args: b.args.iter().map(|a| self.cx.subst(*a, &map)).collect(),
                            })
                            .collect()
                    })
                    .collect();
                let constraints: Vec<Option<TyId>> = (g.method.generics.constraints.iter())
                    .map(|c| c.map(|t| self.cx.subst(t, &map)))
                    .collect();
                (bounds, constraints)
            }
            _ => {
                let b = crate::collect::shapes::resolve_bounds(self.cx, type_params, &self.env);
                (b.bounds, b.constraints)
            }
        };
        self.bounds.extend(bounds);
        self.bounds.resize(m + own, vec![]);
        if !constraints.is_empty() || !self.constraints.is_empty() {
            self.constraints.resize(m, None);
            self.constraints.extend(constraints);
            self.constraints.resize(m + own, None);
        }
        let rest = (params.last()).is_some_and(|p| p.rest);
        // An error type stands for "nothing expected" (`expected_fn`): the closure's own
        // result and error type are inferred.
        let unknown = self.cx.ty.error;
        let mut slot_promise: Option<(TyId, TyId)> = None;
        let want = match &g {
            Some(g) => {
                let pts: Vec<TyId> = (g.method.params.iter())
                    .map(|p| self.cx.subst(p.ty, &map))
                    .collect();
                let r = self.cx.subst(g.method.ret, &map);
                // A `Promise<T>` result rejects with the type's error set, which what is stored
                // into the type fills (`Ctx::generic_fn_type`): an async closure's errors, or
                // the rejections of a promise a closure returns (`(a) => fetchPath(a)`).
                // Found by a trial with that error type inferred (below).
                if let TyKind::Promise(v, e) = *self.cx.ty.kind(r) {
                    slot_promise = Some((v, e));
                }
                // Checked against the type's once the closure's own errors are known (below).
                let err = unknown;
                self.cx.ty.intern(TyKind::FnPtr {
                    params: pts,
                    ret: r,
                    throws: err,
                    rest,
                })
            }
            None => {
                let pts: Vec<TyId> = (params.iter())
                    .map(|p| match &p.ty {
                        Some(t) => self.resolve(t),
                        None => unknown,
                    })
                    .collect();
                self.cx.ty.intern(TyKind::FnPtr {
                    params: pts,
                    ret: unknown,
                    throws: unknown,
                    rest,
                })
            }
        };
        // Checked as a closure of that function type; it is stored in the interface value, so
        // it escapes.
        let plain = ast::Expr {
            id: e.id,
            kind: ast::ExprKind::Arrow {
                type_params: vec![],
                params: params.clone(),
                ret: ret.clone(),
                throws: throws.clone(),
                body: body.clone(),
                is_async: *is_async,
            },
            span: e.span,
        };
        let outer = self
            .cx
            .closure_constraints
            .replace(self.constraints.clone());
        // Messages show its own type parameters by their names.
        let shown = std::mem::replace(&mut self.cx.display_params, self.env.params.clone());
        let want = match (&g, slot_promise) {
            (Some(g), Some((v, e))) => self.slot_promise_want(g, want, (v, e), (&plain, *is_async)),
            _ => want,
        };
        let h = self.closure(&plain, Some(want), true);
        self.cx.display_params = shown;
        self.cx.closure_constraints = outer;
        let own_bounds = self.bounds[m..].to_vec();
        let own_constraints = self.constraints.get(m..).unwrap_or_default().to_vec();
        (self.env.params, self.bounds, self.constraints) = saved;
        let H::Closure(def) = h.kind else {
            return h;
        };
        let (iface, args) = match g {
            Some(g) => {
                self.closure_errors_into(&g, h.ty, e.span);
                (g.iface, g.args)
            }
            None => {
                let parts = self.closure_parts(h.ty, m, own, own_bounds, own_constraints, e.span);
                let t = match parts {
                    Some(p) => self.cx.generic_fn_type(p, m, names, self.module, e.span),
                    None => self.cx.ty.error,
                };
                match self.cx.ty.kind(t).clone() {
                    TyKind::Dyn(i, a) => (i, a),
                    _ => return self.error_expr(e.span),
                }
            }
        };
        self.cx.fn_info_mut(def).escaping = true;
        let closure_ty = self.cx.ty.intern(TyKind::Closure(def));
        self.cx.impls.push(ImplDef {
            ty: closure_ty,
            generics: 0,
            iface,
            iface_args: args.clone(),
            methods: vec![def],
        });
        let impl_index = (self.cx.impls.len() - 1) as u32;
        // The closure joins the slot's dispatch group (its error type is the ABI).
        self.cx.groups = None;
        let span = h.span;
        let value = self.mk(H::Closure(def), closure_ty, span);
        let to = self.cx.ty.intern(TyKind::Dyn(iface, args));
        self.mk(
            H::ToDyn {
                expr: Box::new(value),
                impl_index,
            },
            to,
            span,
        )
    }

    /// The function type closure `plain` is checked as, stored into generic function type `g`
    /// whose result is a promise of `v` rejecting with the type's error set `e` (`want` with that
    /// result). Every function stored into the type returns that one promise type, which its
    /// callers read: a trial of the closure with the rejections inferred finds what it rejects
    /// with, which is stored into the type's set (`add_generic_errors`, which checks the program
    /// again when the set grows), and the closure is checked as rejecting with the set and those.
    /// In the last check the set holds them all, so every closure is checked against it alone.
    fn slot_promise_want(
        &mut self,
        g: &crate::generic_fns::GenericSig,
        want: TyId,
        (v, e): (TyId, TyId),
        (plain, is_async): (&ast::Expr, bool),
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(want).clone()
        else {
            return want;
        };
        let unknown = self.cx.ty.error;
        let probe_ret = self.cx.ty.promise_rejecting(v, unknown);
        let probe = self.cx.ty.intern(TyKind::FnPtr {
            params: params.clone(),
            ret: probe_ret,
            throws,
            rest,
        });
        let found = self.trial_with(|s| s.closure(plain, Some(probe), true).ty);
        let Some(TyKind::FnPtr { ret, .. }) = found.map(|t| self.cx.ty.kind(t).clone()) else {
            return want;
        };
        let TyKind::Promise(_, mine) = *self.cx.ty.kind(ret) else {
            return want;
        };
        let args = g.args.clone();
        self.cx.add_generic_errors(g.iface, mine, &args, plain.span);
        let never = self.cx.ty.never;
        // The set itself when it holds the closure's rejections (the last check): one promise
        // type for every function stored into the type.
        let have = self.cx.error_members(e);
        let within = (self.cx.error_members(mine).iter()).all(|m| *m == never || have.contains(m));
        let set = match (within, e == never) {
            (true, _) => e,
            (false, true) => mine,
            (false, false) => self.cx.error_union(&[e, mine]).unwrap_or(e),
        };
        // A function that isn't async returns the promise it was given, which rejects with its
        // own errors: one rejecting with fewer than the type's set would reach callers that read
        // the set, and no conversion widens a promise's errors alone. (An async function makes
        // its promise of the set; a promise that rejects with nothing is never read so.)
        if within && !is_async && mine != never && mine != e {
            let (m, t) = (self.cx.display(mine), self.cx.display(e));
            self.cx.error(
                velt_common::Diagnostic::error(
                    format!("this function returns a promise rejecting with `{m}`, but the functions stored into this type reject with `{t}`: a promise rejecting with fewer errors is not converted yet (#4782)"),
                    plain.span,
                )
                .with_note("make it async, which makes its promise reject with the type's errors (`async (x) => await f(x)`)"),
            );
        }
        let ret = self.cx.ty.promise_rejecting(v, set);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// A generic closure of function type `fty` stored into generic function type `g`: what
    /// it throws is stored into the type (`Ctx::add_generic_errors`).
    fn closure_errors_into(&mut self, g: &crate::generic_fns::GenericSig, fty: TyId, span: Span) {
        let TyKind::FnPtr { throws, ret, .. } = self.cx.ty.kind(fty).clone() else {
            return;
        };
        let args = g.args.clone();
        self.cx.add_generic_errors(g.iface, throws, &args, span);
        let _ = ret;
    }

    /// The parts of the generic function type of a closure of function type `fty` (its own
    /// `own` type parameters numbered after the `m` in scope), renumbered as
    /// `Ctx::generic_fn_type` takes them (the implementor before the own ones).
    fn closure_parts(
        &mut self,
        fty: TyId,
        m: usize,
        own: usize,
        bounds: Vec<Vec<Bound>>,
        constraints: Vec<Option<TyId>>,
        span: Span,
    ) -> Option<FnParts> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(fty).clone()
        else {
            return None;
        };
        let shift: Vec<TyId> = (0..m)
            .chain(m + 1..m + 1 + own)
            .map(|p| self.cx.ty.param(p as u32))
            .collect();
        let sub = |cx: &mut crate::ctx::Ctx, t: TyId| cx.subst(t, &shift);
        let throws = (throws != self.cx.ty.never).then(|| sub(self.cx, throws));
        let user = self.cx.scopes.get(self.module).is_some_and(|s| !s.is_std);
        Some(FnParts {
            site: user.then_some(span),
            params: params.iter().map(|t| sub(self.cx, *t)).collect(),
            ret: sub(self.cx, ret),
            throws,
            rest,
            rest_form: None,
            bounds: bounds
                .into_iter()
                .map(|bs| {
                    bs.into_iter()
                        .map(|b| Bound {
                            iface: b.iface,
                            args: b.args.iter().map(|a| sub(self.cx, *a)).collect(),
                        })
                        .collect()
                })
                .collect(),
            constraints: constraints
                .into_iter()
                .map(|c| c.map(|t| sub(self.cx, t)))
                .collect(),
        })
    }

    /// Named generic function `id` where generic function type `exp` is expected: the generic
    /// closure `(a0, …) => id(a0, …)`, each call of which instantiates `id`.
    ///
    /// A module-level (or nested) function has one value per type, as JavaScript has one
    /// function object: a constant of the module state, made when the function is first used as a value of that
    /// type (as a class's value is, `ctor_values`), so `===`, `Map` and `Set` keys see one
    /// value.
    pub(super) fn generic_fn_value(&mut self, d: DefId, id: &ast::Ident, exp: TyId) -> hir::Expr {
        if let Some(e) = self.needs_more_params(d, id, exp) {
            return e;
        }
        if let Some(g) = self.generic_fn_global(d, exp) {
            let read = self.global_read(g, Want::Move, id.span);
            return self.coerce(read, exp);
        }
        // At a type over the caller's type parameters: a new function at each evaluation.
        let arrow = self.generic_fn_arrow(d, id, exp);
        let unbounded = self.lifted_at_one_value(d, exp);
        self.forward_unbounded.set(unbounded);
        let mut value = self.generic_closure(&arrow, Some(exp));
        self.forward_unbounded.set(false);
        self.mark_fresh(&mut value, exp);
        value
    }

    /// Is `d` a constant lifted to a function (`generic_arrows`), with string bounds, seen as a
    /// value of a type whose instances are one value? It is the value of one of them, as it is
    /// where a local holds it, so its bounds don't decide the conversion. A declared function's
    /// do.
    fn lifted_at_one_value(&mut self, d: DefId, exp: TyId) -> bool {
        let f = self.cx.fn_info(d);
        let (name, bounds) = (f.name_span, f.generics.constraints.clone());
        self.cx.generic_arrow_all.contains(&name)
            && bounds.iter().flatten().all(|b| self.cx.string_bound(*b))
            && self.instances_one_value(exp)
    }

    /// Function `d` needs more arguments than a call of generic function type `exp` passes (as
    /// TypeScript, an error): reported, as the error expression.
    fn needs_more_params(&mut self, d: DefId, id: &ast::Ident, exp: TyId) -> Option<hir::Expr> {
        let g = self.cx.generic_sig(exp)?;
        if g.rest || crate::body::defaults::has_rest(self.cx, d) {
            return None;
        }
        let f = self.cx.fn_info(d);
        let needs = f.params.iter().filter(|p| p.default.is_none()).count();
        let gives = g.method.params.len();
        if needs <= gives {
            return None;
        }
        let shown = self.cx.display(exp);
        self.cx.error(
            Diagnostic::error(
                format!("function `{}` needs {needs} arguments, but a `{shown}` is called with {gives}", id.name),
                id.span,
            )
            .with_note("a function used as a value of a function type may take fewer parameters than the type gives, not more"),
        );
        Some(self.error_expr(id.span))
    }

    /// Module constant `g` holding a named generic function (`const gg: G = id`, also through
    /// a chain of constants), where a function type of fixed types `exp` is expected: that
    /// function instantiated at `exp`, as TypeScript keeps the one function (`P === Q` for
    /// `const P: N = gg`, `const Q: N = gg`), rather than a wrapper of the constant's value.
    pub(super) fn named_generic_instance(
        &mut self,
        g: DefId,
        id: &ast::Ident,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let exp = self.hint(exp)?;
        if !matches!(self.cx.ty.kind(exp), TyKind::FnPtr { .. }) {
            return None;
        }
        let d = self.named_fn_def(g).filter(|d| *d != g)?;
        Some(self.named_fn_at(d, id.span, exp))
    }

    /// The module constant holding function `d` as a value of generic function type `exp`
    /// (made once; `None` for a type over type parameters).
    fn generic_fn_global(&mut self, d: DefId, exp: TyId) -> Option<DefId> {
        if self.cx.has_type_params(exp) || self.cx.ty.has_error(exp) {
            return None;
        }
        let f = self.cx.fn_info(d);
        let (module, qual, span) = (f.module, f.name.clone(), f.name_span);
        let name = qual.rsplit([':', '.']).next().unwrap_or(&qual).to_string();
        // A function nested in another one captures nothing, so it has one value too; the
        // closure calls it by name, found at its own declaration.
        if !matches!(self.cx.lookup_item_at(module, &name, span), Some(Item::Def(x)) if x == d) {
            return None;
        }
        let key = (d, exp);
        let values = &self.cx.objects.class_values;
        if let Some((_, g)) = values.iter().find(|(k, _)| *k == key) {
            return Some(*g);
        }
        let info = GlobalInfo {
            weak: false,
            name: format!("{name}#value"),
            qual_name: format!("{qual}#value"),
            module,
            span: Span::DUMMY,
            ty: exp,
            init: None,
            state: BodyState::InProgress,
            src: GlobalSrc {
                ann: None,
                init: None,
                span,
                owner: None,
                is_private: false,
                c_const: false,
                c_global: None,
            },
            mutable: false,
            stored: true,
            c_const: None,
            c_global: None,
        };
        let g = self
            .cx
            .alloc_def(Span::DUMMY, DefInfo::Global(Box::new(info)));
        self.cx.objects.class_values.push((key, g));
        let id = ast::Ident { name, span };
        let init = {
            let mut fcx = crate::body::driver::detached(self.cx, module, &[]);
            fcx.fn_name = format!("{qual}#value");
            let arrow = fcx.generic_fn_arrow(d, &id, exp);
            let unbounded = fcx.lifted_at_one_value(d, exp);
            fcx.forward_unbounded.set(unbounded);
            fcx.generic_closure(&arrow, Some(exp))
        };
        if let DefInfo::Global(info) = &mut self.cx.info[g.0 as usize] {
            info.init = Some(init);
            info.state = BodyState::Done;
        }
        Some(g)
    }

    /// The generic function type of generic function `d`'s own signature, for a use as a value
    /// where `exp` gives no function type to instantiate it at; `None` where it does, or for a
    /// function whose type parameters include an enclosing function's.
    pub(super) fn own_generic_type(
        &mut self,
        d: DefId,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<TyId> {
        if let Some(t) = self.hint(exp) {
            let fns = match self.cx.union_members(t) {
                Some(ms) => ms,
                None => vec![t],
            };
            if fns
                .iter()
                .any(|m| matches!(self.cx.ty.kind(*m), TyKind::FnPtr { .. }))
            {
                return None;
            }
        }
        let f = self.cx.fn_info(d);
        if f.owner.is_some() || f.is_generator || f.is_async {
            return None;
        }
        let (module, qual) = (f.module, f.name.clone());
        let name = qual.rsplit([':', '.']).next().unwrap_or(&qual).to_string();
        let top = matches!(self.cx.lookup_item(module, &name), Some(Item::Def(x)) if x == d);
        if !top && !self.env.params.is_empty() {
            return None;
        }
        let f = self.cx.fn_info(d);
        let n = f.generics.len();
        let (params, throws) = (f.params.clone(), f.declared_throws.and_then(|t| t.ty));
        let generics = f.generics.clone();
        let ret = crate::body::returns::ret_of(self.cx, d, span);
        // Its type parameters after the implementor (`Ctx::generic_fn_type`'s numbering).
        let shift: Vec<TyId> = (1..=n).map(|k| self.cx.ty.param(k as u32)).collect();
        let sub = |cx: &mut crate::ctx::Ctx, t: TyId| cx.subst(t, &shift);
        let parts = FnParts {
            params: params.iter().map(|p| sub(self.cx, p.ty)).collect(),
            ret: sub(self.cx, ret),
            throws: throws.map(|t| sub(self.cx, t)),
            rest: false,
            rest_form: None,
            bounds: (generics.bounds.iter())
                .map(|bs| {
                    bs.iter()
                        .map(|b| Bound {
                            iface: b.iface,
                            args: b.args.iter().map(|a| sub(self.cx, *a)).collect(),
                        })
                        .collect()
                })
                .collect(),
            constraints: (generics.constraints.iter())
                .map(|c| c.map(|t| sub(self.cx, t)))
                .collect(),
            site: None,
        };
        let t = self
            .cx
            .generic_fn_type(parts, 0, generics.names, module, span);
        (t != self.cx.ty.error).then_some(t)
    }

    /// Does function `d` have overload signatures (`crate::overloads`)? Its value is the
    /// implementation, which a generic function value calling it by name would not reach
    /// (the call goes through the signatures).
    pub(super) fn overloaded(&self, d: DefId) -> bool {
        let f = self.cx.fn_info(d);
        let name = f.name.rsplit([':', '.']).next().unwrap_or(&f.name);
        let sig = crate::overloads::sig_name(name, 0);
        self.cx.lookup_item(f.module, &sig).is_some()
    }

    /// `(a0, …) => id(a0, …)` for generic function type `exp`.
    fn generic_fn_arrow(&mut self, d: DefId, id: &ast::Ident, exp: TyId) -> ast::Expr {
        let Some(g) = self.cx.generic_sig(exp) else {
            return ast::Expr {
                id: ast::NodeId(u32::MAX),
                kind: ast::ExprKind::Ident(id.clone()),
                span: id.span,
            };
        };
        // A function may take fewer parameters than the type gives (`y?: number`): those are
        // not passed on.
        let takes = match crate::body::defaults::has_rest(self.cx, d) {
            true => usize::MAX,
            false => self.cx.fn_info(d).params.len(),
        };
        let n = g.method.params.len();
        let passed = n.min(takes);
        // Parameters past the type's are never passed (`crate::fn_hiding`).
        if takes > n && !g.rest {
            self.cx.note_hide(exp, id.span, takes == usize::MAX);
        }
        let at = id.span;
        let mk = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: at,
        };
        let name = |k: usize| ast::Ident {
            name: format!("#a{k}"),
            span: at,
        };
        let params = (0..n)
            .map(|k| ast::ArrowParam {
                name: name(k),
                pattern: None,
                ty: None,
                default: None,
                optional: false,
                rest: g.rest && k + 1 == n,
            })
            .collect();
        let args = (0..passed)
            .map(|k| match g.rest && k + 1 == n {
                true => mk(ast::ExprKind::Spread(Box::new(mk(ast::ExprKind::Ident(
                    name(k),
                ))))),
                false => mk(ast::ExprKind::Ident(name(k))),
            })
            .collect();
        let call = mk(ast::ExprKind::Call {
            callee: Box::new(mk(ast::ExprKind::Ident(id.clone()))),
            type_args: vec![],
            args,
            optional: false,
        });
        mk(ast::ExprKind::Arrow {
            type_params: vec![],
            params,
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(call)),
            is_async: false,
        })
    }

    /// Generic arrow `e` where function type `exp` (not generic) is expected, as TypeScript
    /// instantiates it: its type parameters take the types its written parameter types match
    /// in `exp`'s, and it is checked as a closure with those. `None` when `e` is no such arrow
    /// or they can't all be found.
    pub(super) fn instantiated_arrow(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        escaping: bool,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Arrow {
            type_params,
            params,
            ret,
            throws,
            body,
            is_async,
        } = &e.kind
        else {
            return None;
        };
        let want = self.hint(exp)?;
        let TyKind::FnPtr { params: wanted, .. } = self.cx.ty.kind(want).clone() else {
            return None;
        };
        if type_params.is_empty() || params.iter().any(|p| p.ty.is_none()) {
            return None;
        }
        let m = self.env.params.len();
        let names: Vec<String> = type_params.iter().map(|p| p.name.name.clone()).collect();
        let saved = self.env.params.len();
        self.env.params.extend(names.iter().cloned());
        let written: Vec<TyId> = (params.iter())
            .filter_map(|p| p.ty.as_ref())
            .map(|t| self.resolve(t))
            .collect();
        self.env.params.truncate(saved);
        let mut slots = vec![None; m + names.len()];
        for (p, w) in written.iter().zip(&wanted) {
            self.cx.match_ty(*p, *w, &mut slots);
        }
        let binds: Vec<TyId> = slots[m..].iter().copied().collect::<Option<_>>()?;
        let plain = ast::Expr {
            id: e.id,
            kind: ast::ExprKind::Arrow {
                type_params: vec![],
                params: params.clone(),
                ret: ret.clone(),
                throws: throws.clone(),
                body: body.clone(),
                is_async: *is_async,
            },
            span: e.span,
        };
        let n = self.env.locals.len();
        self.env.locals.extend(names.into_iter().zip(binds));
        let h = self.closure(&plain, exp, escaping);
        self.env.locals.truncate(n);
        Some(h)
    }

    /// Generic interface method `m` (as the interface declares it, `n_iface` type
    /// parameters) of an interface with arguments `iargs`, as the generic function type of a
    /// value implementing it (an object literal's member written at `span`).
    pub(super) fn method_generic_type(
        &mut self,
        m: &crate::defs::IfaceMethod,
        n_iface: usize,
        iargs: &[TyId],
        span: Span,
    ) -> TyId {
        let mm = self.env.params.len();
        let own = m.generics.len();
        let mut map = iargs.to_vec();
        map.resize(n_iface, self.cx.ty.error);
        map.push(self.cx.ty.param(mm as u32));
        for k in 0..own {
            map.push(self.cx.ty.param((mm + 1 + k) as u32));
        }
        let user = self.cx.scopes.get(self.module).is_some_and(|s| !s.is_std);
        let parts = FnParts {
            params: m.params.iter().map(|p| self.cx.subst(p.ty, &map)).collect(),
            ret: self.cx.subst(m.ret, &map),
            throws: (m.throws.and_then(|t| t.ty)).map(|t| self.cx.subst(t, &map)),
            rest: false,
            rest_form: None,
            bounds: (m.generics.bounds.iter())
                .map(|bs| {
                    bs.iter()
                        .map(|b| Bound {
                            iface: b.iface,
                            args: b.args.iter().map(|a| self.cx.subst(*a, &map)).collect(),
                        })
                        .collect()
                })
                .collect(),
            constraints: (m.generics.constraints.iter())
                .map(|c| c.map(|t| self.cx.subst(t, &map)))
                .collect(),
            site: user.then_some(span),
        };
        let names = m.generics.names.clone();
        self.cx.generic_fn_type(parts, mm, names, self.module, span)
    }

    /// Reports a generic arrow where no generic function type is expected (`span`).
    fn generic_arrow_without_type(&mut self, span: Span) -> hir::Expr {
        self.cx.error(
            Diagnostic::error(
                "a generic arrow function needs typed parameters, or a generic function type where it is used",
                span,
            )
            .with_note("type its parameters (`<T>(x: T) => …`), or use it where a value of a type like `<T>(x: T) => T` is expected"),
        );
        self.error_expr(span)
    }
}

//! Calls of a type parameter bounded by a function: `T extends (...args: any[]) => any`, or an
//! object type with a call signature and members (`T extends { (...args: any[]): any; name2:
//! string }`, #5843).

use velt_common::Span;
use velt_syntax::ast::{self, TypeExprKind as K};

use super::args::Callable;
use crate::body::FnCx;
use crate::callables::CALL_FIELD;
use crate::ctx::Item;
use crate::defs::FnSource;
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

/// Aliases followed to the function type a bound is written as.
const MAX_ALIASES: u32 = 16;

/// How a fixed void bound is being used.
pub(super) enum CallbackResult {
    /// An arrow supplies its own result.
    Infer,
    /// The call is read as an `any`, or the bound is being tested.
    Any,
    /// The value must survive but the caller has no concrete type for it.
    Unknown,
}

impl FnCx<'_, '_> {
    /// A fixed function bound whose result may be ignored gives the parameters
    /// of an arrow but must not force it to discard a value. Its calls use the
    /// same adapters as a function bound written with an `any` result.
    pub(super) fn void_bound_result(&mut self, b: TyId, result: CallbackResult) -> Option<TyId> {
        let TyKind::FnPtr {
            ret, rest: false, ..
        } = self.cx.ty.kind(b)
        else {
            return None;
        };
        if *ret != self.cx.ty.unit || self.cx.has_type_params(b) {
            return None;
        }
        let mut ty = self.cx.ty.kind(b).clone();
        if let TyKind::FnPtr { ret, .. } = &mut ty {
            // Like an open result in error_slots, let the body infer it.
            // Using any here too would make keep(() => 1) return () => any.
            *ret = match result {
                CallbackResult::Infer => self.cx.ty.error,
                CallbackResult::Any => self.any_ty()?,
                CallbackResult::Unknown => {
                    self.cx.ty.intern(TyKind::Dyn(self.cx.any?.unknown, vec![]))
                }
            };
        }
        Some(self.cx.ty.intern(ty))
    }

    /// A callback and the elements of a plain array can each supply a
    /// result. A stored field, tuple or packed rest argument needs the
    /// same signature at every use of the parameter, even a direct one.
    pub(super) fn infer_callback_result(&self, c: &Callable, k: usize) -> bool {
        let ty = &self.cx.ty;
        let is_slot = |t: &TyKind| matches!(t, TyKind::Param(n) if *n as usize == k);
        let mut found = false;
        for (i, p) in c.params.iter().enumerate() {
            let t = ty.opt_payload(p.ty).unwrap_or(p.ty);
            if !(c.rest && i + 1 == c.params.len())
                && is_slot(ty.kind(ty.array_elem(t).unwrap_or(t)))
            {
                found = true;
            } else if ty.any_in(t, &mut |_, kind| is_slot(kind)) {
                return false;
            }
        }
        found
    }

    /// For an inferred `F extends (...) => void` use the same parameter
    /// hint for each callback, even after the first has supplied a result.
    pub(super) fn callback_bound(
        &mut self,
        c: &Callable,
        p: TyId,
        given: &[bool],
    ) -> Option<(usize, TyId, TyId)> {
        let TyKind::Param(n) = *self.cx.ty.kind(p) else {
            return None;
        };
        let k = n as usize;
        if *given.get(k)? {
            return None;
        }
        let bound = (*c.constraints.get(k)?)?;
        Some((
            k,
            bound,
            self.void_bound_result(bound, CallbackResult::Infer)?,
        ))
    }

    /// Keep the concrete result and throws when every occurrence of T
    /// is a field with the same known callback type. Otherwise the fields
    /// may need a common signature to carry different results.
    pub(super) fn stored_callback(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        k: usize,
        bound: TyId,
    ) -> Option<TyId> {
        let mentions = |t: &TyKind| matches!(t, TyKind::Param(n) if *n as usize == k);
        let mut known = None;
        for (i, p) in c.params.iter().enumerate() {
            if !self.cx.ty.any_in(p.ty, &mut |_, t| mentions(t)) {
                continue;
            }
            let ty = self.cx.ty.opt_payload(p.ty).unwrap_or(p.ty);
            if !self.cx.is_object_type(ty) {
                return None;
            }
            for (name, t, _) in self.cx.view_fields(ty)? {
                if !self.cx.ty.any_in(t, &mut |_, t| mentions(t)) {
                    continue;
                }
                let core = self.cx.ty.opt_payload(t).unwrap_or(t);
                if !mentions(self.cx.ty.kind(core)) {
                    return None;
                }
                let candidate = self.callback_field(args.get(i)?, &name)?;
                let candidate = self.cx.ty.opt_payload(candidate).unwrap_or(candidate);
                if known.is_some_and(|t| t != candidate) {
                    return None;
                }
                known = Some(candidate);
            }
        }
        let known = known?;
        let TyKind::FnPtr {
            params,
            rest: false,
            ..
        } = self.cx.ty.kind(known)
        else {
            return None;
        };
        if self.cx.has_type_params(known)
            || self.cx.ty.has_error(known)
            || !matches!(self.cx.ty.kind(bound), TyKind::FnPtr { params: want, .. } if want == params)
        {
            return None;
        }
        Some(known)
    }

    fn callback_field(&mut self, arg: &ast::Expr, name: &str) -> Option<TyId> {
        Some(match &super::method_value::strip_parens(arg).kind {
            ast::ExprKind::Object(props) => {
                let mut candidate = None;
                for prop in props {
                    let (key, value) = match prop {
                        ast::ObjectProp::KeyValue(key, value) => (key, Some(value)),
                        ast::ObjectProp::Shorthand(key) => (key, None),
                        _ => return None,
                    };
                    if key.name == name {
                        if candidate.is_some() {
                            return None;
                        }
                        candidate = Some(match value {
                            Some(v) => self.remembered_type(v)?,
                            None => self.peek_local_ty(&key.name)?,
                        });
                    }
                }
                candidate?
            }
            ast::ExprKind::Ident(id) => {
                let obj = self.peek_local_ty(&id.name)?;
                self.cx.member_field_ty(obj, name)?
            }
            _ => return None,
        })
    }

    /// One signature for a stored callback or callbacks with unlike
    /// results. Keep their parameter types, and carry the result opaquely.
    /// No concrete result may be assumed when the bound says `void`.
    pub(super) fn common_callback(&mut self, bound: TyId) -> TyId {
        self.void_bound_result(bound, CallbackResult::Unknown)
            .unwrap_or(bound)
    }

    /// An arrow returning a call can forward its value even when it is
    /// first stored in a local. Only the returned call supplies the value.
    pub(crate) fn forwarded_result(&mut self, e: &ast::Expr) {
        if self.outer.is_empty()
            || (self.constraints.is_empty() && self.cx.closure_constraints.is_none())
        {
            return;
        }
        let mut value = super::method_value::strip_parens(e);
        if let ast::ExprKind::Await(inner) = &value.kind {
            value = super::method_value::strip_parens(inner);
        }
        if matches!(value.kind, ast::ExprKind::Call { .. }) {
            self.f.result_spans.push(value.span);
        }
    }

    /// What a call of `f` calls: for a type parameter's value what its bound says it is, `f`
    /// itself otherwise. The function `f` is where every call site makes the parameter the bound
    /// (`fn_bound_value`), the one in an object type's call signature, and the value as an `any`
    /// where the bound takes any arguments: the call then converts them to the types the function
    /// has.
    pub(super) fn bound_callee(
        &mut self,
        f: hir::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let f = match self.fn_bound_value(f) {
            Ok(h) => return h,
            Err(f) => f,
        };
        let TyKind::Param(p) = *self.cx.ty.kind(f.ty) else {
            return f;
        };
        if self.has_bound_call(p) {
            let span = f.span;
            return match self.call_of_callable(f, span) {
                Some(h) => h,
                None => self.error_expr(span),
            };
        }
        let Some(b) = self.cx.constraint_of(p).filter(|&b| self.is_open_fn(b)) else {
            return f;
        };
        let boxed = match self.generic_as_any(f) {
            Ok(h) => h,
            Err(f) => return f,
        };
        // The static result is still void in a typed context. Where the
        // caller keeps it as an any or unknown, ask for the actual result.
        // An await gives its operand a promise hint even if it gives
        // a plain value. Look through that hint only at the awaited call.
        let result = exp.map(|t| {
            if self.awaited_call == Some(span) {
                self.cx.ty.promise_payload(t).unwrap_or(t)
            } else {
                t
            }
        });
        let b = if matches!(
            result.and_then(|t| self.cx.dynamic(t)),
            Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
        ) {
            self.void_bound_result(b, CallbackResult::Any).unwrap_or(b)
        } else if self.f.result_spans.contains(&span) || result.is_none() {
            // Keep an inferred local or member opaque. Use the same
            // adapter for a discarded call: making a throwing adapter
            // returning void would force every ordinary void callback
            // of that type to return an error slot too (can_throw).
            self.common_callback(b)
        } else {
            b
        };
        match self.takes_and_gives_any(b) {
            true => boxed,
            false => self.coerce(boxed, b),
        }
    }

    /// Reports a call at `span` with the arguments `args` of a type parameter's value (of type `t`)
    /// that leaves out one its bound's function lists without a `?`. The types tell for all but
    /// an `any` or `unknown`: `(n?: any) => R` and `(n: any) => R` are one type here, so the bound is
    /// read as it is written.
    pub(super) fn too_few_for_bound(&mut self, t: TyId, args: &[ast::Expr], span: Span) -> bool {
        let TyKind::Param(p) = *self.cx.ty.kind(t) else {
            return false;
        };
        if args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            return false;
        }
        let Some((min, max)) = self.bound_arity(p).filter(|&(min, _)| args.len() < min) else {
            return false;
        };
        self.arg_count_error("this function", min, max, args.len(), span);
        true
    }

    /// How many arguments the function that bounds type parameter `p` takes, at least and at most,
    /// where the bound is written as one function type or an alias of one.
    fn bound_arity(&self, p: u32) -> Option<(usize, usize)> {
        let f = self.cx.try_fn(*self.cx.checking.last()?)?;
        let name = f.generics.names.get(p as usize)?;
        let written = |g: &[ast::GenericParam]| {
            let g = g.iter().find(|g| g.name.name == *name)?;
            match &g.bounds[..] {
                [b] => self.written_arity(f.module, b, 0),
                _ => None,
            }
        };
        let own = match f.source.get() {
            Some(FnSource::Decl(d)) => &d.sig.generics[..],
            _ => &[],
        };
        if own.iter().any(|g| g.name.name == *name) {
            return written(own);
        }
        written(&self.cx.adt(f.owner?)?.decl.get()?.generics)
    }

    fn written_arity(
        &self,
        module: usize,
        t: &ast::TypeExpr,
        depth: u32,
    ) -> Option<(usize, usize)> {
        match &t.kind {
            K::Function { params, rest, .. } => {
                let max = match rest {
                    true => usize::MAX,
                    false => params.len(),
                };
                let fixed = &params[..params.len() - usize::from(*rest)];
                let given = |t: &ast::TypeExpr| !self.may_be_left_out(module, t, depth);
                Some((fixed.iter().rposition(given).map_or(0, |i| i + 1), max))
            }
            K::Callable { sigs, .. } => match &sigs[..] {
                [s] if !s.construct => {
                    let f = crate::call_sigs::fn_type(&s.sig, s.span);
                    self.written_arity(module, &f, depth)
                }
                _ => None,
            },
            K::Named { .. } if depth < MAX_ALIASES => {
                let (module, t) = self.written_alias(module, t)?;
                self.written_arity(module, t, depth + 1)
            }
            _ => None,
        }
    }

    /// May a call leave out a parameter of the written type `t`: one with a `?`, or of type `void`, as
    /// in TypeScript?
    fn may_be_left_out(&self, module: usize, t: &ast::TypeExpr, depth: u32) -> bool {
        match &t.kind {
            K::Void => true,
            K::Union(ms) => ms
                .iter()
                .any(|m| matches!(m.kind, K::Undefined) || self.may_be_left_out(module, m, depth)),
            K::Named { .. } if depth < MAX_ALIASES => (self.written_alias(module, t))
                .is_some_and(|(module, t)| self.may_be_left_out(module, t, depth + 1)),
            _ => false,
        }
    }

    /// What the alias `t` names is written as, and its module.
    fn written_alias(
        &self,
        module: usize,
        t: &ast::TypeExpr,
    ) -> Option<(usize, &'_ ast::TypeExpr)> {
        let K::Named { path, args } = &t.kind else {
            return None;
        };
        let [name] = &path[..] else {
            return None;
        };
        match self.cx.lookup_item_at(module, &name.name, name.span)? {
            Item::Alias(a) if args.is_empty() => {
                let a = &self.cx.aliases[a as usize];
                Some((a.module, &a.decl.ty))
            }
            _ => None,
        }
    }

    /// Notes those of `args`, the checked arguments of a call of `c`, that are functions with
    /// defaults, for the check of its type bounds, which comes next (`FnCx::open_fns`).
    pub(super) fn note_open_fns(&mut self, c: &Callable, args: &[hir::Expr]) {
        self.open_fns.clear();
        if c.constraints.iter().any(Option::is_some) {
            for h in args {
                let open = self.with_defaults_open(h).map(|t| (h.span, t));
                self.open_fns.extend(open);
            }
        }
    }

    /// The type TypeScript gives the function value `h`, `(x: number, by?: number) => number` for
    /// `(x: number, by = 10) => …`: a call through a bound that lists fewer parameters leaves those
    /// with a default out, and the function gets the default (`any_defaults::arrows`). `None` for
    /// one that isn't known here, or has none.
    pub(super) fn with_defaults_open(&mut self, h: &hir::Expr) -> Option<TyId> {
        let d = match &h.kind {
            H::Closure(d) => *d,
            H::Local(l, _) => *self.f.closure_consts.get(l)?,
            H::Global(g) => {
                let g = self.cx.global(*g).filter(|g| !g.mutable)?;
                match g.init.as_ref()?.kind {
                    H::Closure(d) => d,
                    _ => return None,
                }
            }
            H::Cast(x) => return self.with_defaults_open(x),
            _ => return None,
        };
        let f = self.cx.fn_info(d);
        let fixed = f.params.len() - usize::from(f.rest);
        let open: Vec<bool> = (f.params[..fixed].iter())
            .map(|p| p.default.is_some())
            .collect();
        if !open.contains(&true) {
            return None;
        }
        let TyKind::FnPtr {
            mut params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(h.ty).clone()
        else {
            return None;
        };
        for (t, _) in params.iter_mut().zip(open).filter(|(_, o)| *o) {
            *t = self.cx.ty.option_of(*t, Nothing::Undefined);
        }
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        }))
    }

    /// [`fn_bound_value`](Self::fn_bound_value) where an `exp` is expected: also a value whose bound
    /// takes any arguments, as a function type `exp` that the bound's converts to.
    pub(super) fn fn_bound_as(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let h = match self.fn_bound_value(h) {
            Ok(f) => return Ok(f),
            Err(h) => h,
        };
        let TyKind::Param(p) = *self.cx.ty.kind(h.ty) else {
            return Err(h);
        };
        let Some(b) = self.cx.constraint_of(p) else {
            return Err(h);
        };
        if !self.is_open_fn(b) || !self.is_open_fn(exp) || !self.cx.satisfies_constraint(b, exp) {
            return Err(h);
        }
        let boxed = self.generic_as_any(h)?;
        self.try_coerce(boxed, exp)
    }

    /// Has type parameter `p` an object type bound with a call signature?
    fn has_bound_call(&self, p: u32) -> bool {
        (self.bounds.get(p as usize).into_iter().flatten()).any(|b| {
            (self.cx.iface(b.iface)).is_some_and(|i| i.fields.iter().any(|f| f.name == CALL_FIELD))
        })
    }

    /// Is `b` a function type, without type parameters?
    fn is_open_fn(&self, b: TyId) -> bool {
        matches!(self.cx.ty.kind(b), TyKind::FnPtr { .. }) && !self.cx.has_type_params(b)
    }

    /// Is `b` `(...args: any[]) => any`?
    fn takes_and_gives_any(&self, b: TyId) -> bool {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(b)
        else {
            return false;
        };
        let any = |t: TyId| self.cx.dynamic(t) == Some(crate::any::Dynamic::Any);
        *rest && any(*ret) && params.len() == 1 && self.cx.ty.array_elem(params[0]).is_some_and(any)
    }
}

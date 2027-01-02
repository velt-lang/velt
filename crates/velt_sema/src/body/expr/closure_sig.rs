//! The function type of an arrow: parameter and result types from annotations or the expected
//! function type, and its error type (written, expected, or what its body throws).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::arrow_defaults::context_sensitive;
use crate::body::{FnCx, Frame};
use crate::hir::{self, DefId, TyId, TyKind};
use crate::throws::common::{asks_open, common};

/// The function type an arrow is checked against (each part `None` when unknown).
pub(super) struct Expected {
    pub params: Option<Vec<TyId>>,
    pub ret: Option<TyId>,
    /// What the arrow may throw (for an async arrow: the promise's rejection type).
    pub throws: Option<TyId>,
    /// The function type ends in a rest parameter (`(e: string, ...args: any[]) => void`).
    pub rest: bool,
}

impl FnCx<'_, '_> {
    /// Is `t` a tuple (or does it hold one: `[T, U] | null`, `[T, U][]`, `{ pair: [T, U] }`) with
    /// elements a call is still inferring? What an arrow returns there is typed as that tuple,
    /// which gives the elements (`pair(() => [1, "a"])` for `pair<T>(f: () => [T, string])`).
    pub(super) fn open_tuple_in(&mut self, t: TyId, depth: u32) -> bool {
        if depth > 3 || !self.cx.ty.has_error(t) {
            return false;
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        let parts: Vec<TyId> = match self.cx.ty.kind(t).clone() {
            TyKind::Tuple(_) => return true,
            TyKind::Array(e) => vec![e],
            TyKind::Adt(d, args) if self.cx.union_def(t).is_none() => {
                let anon = (self.cx.adt(d)).filter(|a| a.kind == crate::hir::AdtKind::Anon);
                let fields: Vec<TyId> =
                    anon.map_or(vec![], |a| a.fields.iter().map(|f| f.ty).collect());
                (fields.into_iter())
                    .map(|f| self.cx.subst(f, &args))
                    .collect()
            }
            _ => self.cx.union_members(t).unwrap_or_default(),
        };
        parts.into_iter().any(|p| self.open_tuple_in(p, depth + 1))
    }

    /// The type a returned `e` is checked against while the result type is inferred
    /// (`Frame::ret_shape`): a tuple still being inferred only for a literal, which takes its
    /// shape from it. One of which only what functions throw is open (`run(() => [(x) => x + 1])`, where
    /// an array of functions is expected) is for a value with an arrow that takes its parameters from it.
    pub(crate) fn result_shape(&mut self, e: &ast::Expr) -> Option<TyId> {
        let Some(shape) = self.f.ret_shape else {
            return self.f.ret_of_arrows.filter(|_| gives_arrow(e));
        };
        (gives_literal(e) || !self.open_tuple_in(shape, 0)).then_some(shape)
    }

    /// What the context expects of an arrow (from a function-type hint).
    pub(super) fn expected_fn(&mut self, exp: Option<TyId>, is_async: bool) -> Expected {
        let known = |s: &Self, t: TyId| (!s.cx.ty.has_error(t)).then_some(t);
        // An arrow where a C function pointer is expected (`CFunction<F>`, or one that may be
        // `null`) is typed by `F`; what it throws is its own, which the C function's thunk
        // reports as uncaught (#2187 step 5).
        if let Some(f) = self.hint(exp).and_then(|t| self.cx.c_fn_pointee(t)) {
            if let TyKind::FnPtr {
                params, ret, rest, ..
            } = self.cx.ty.kind(f).clone()
            {
                let params = params.iter().map(|&t| self.cx.c_param_in_velt(t)).collect();
                return Expected {
                    params: Some(params),
                    ret: Some(ret),
                    throws: None,
                    rest,
                };
            }
        }
        match self.hint(exp).map(|t| self.cx.ty.kind(t).clone()) {
            Some(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            }) => {
                let throws = if is_async {
                    self.cx.ty.promise_error(ret).and_then(|e| known(self, e))
                } else {
                    known(self, throws)
                };
                Expected {
                    params: Some(params),
                    ret: Some(ret),
                    throws,
                    rest,
                }
            }
            _ => Expected {
                params: None,
                ret: None,
                throws: None,
                rest: false,
            },
        }
    }

    /// The members of a union of function types (`(() => void) | (() => Promise<void>)`) that
    /// an arrow with `n_params` parameters may be typed by, in order of preference, as TS's
    /// contextual typing picks one: for an async arrow the members returning a promise (or a
    /// union with one), then the `void` ones; for a sync arrow those returning a value, then the
    /// `void` ones, then those returning a promise.
    /// Empty when `exp` is not such a union.
    pub(super) fn arrow_members(
        &mut self,
        exp: Option<TyId>,
        is_async: bool,
        n_params: usize,
    ) -> Vec<TyId> {
        let Some(u) = self.hint(exp) else {
            return vec![];
        };
        let Some(members) = self.cx.union_members(u) else {
            return vec![];
        };
        let fns: Vec<(TyId, TyId)> = members
            .iter()
            .filter_map(|m| match self.cx.ty.kind(*m) {
                TyKind::FnPtr { params, ret, .. } if params.len() >= n_params => Some((*m, *ret)),
                _ => None,
            })
            .collect();
        let promise = |s: &mut Self, ret: TyId| {
            s.holds_promise(ret)
                || s.cx
                    .union_members(ret)
                    .is_some_and(|ms| ms.iter().any(|m| s.cx.ty.promise_payload(*m).is_some()))
        };
        let unit = self.cx.ty.unit;
        let mut out = vec![];
        if is_async {
            for &(m, ret) in &fns {
                if promise(self, ret) {
                    out.push(m);
                }
            }
            out.extend(fns.iter().filter(|(_, r)| *r == unit).map(|(m, _)| *m));
        } else {
            // A value-returning arrow fits a `void` member too, which would drop its result:
            // members returning a value come first, then `void` ones, then those returning a
            // promise (`() => save()`).
            let (mut voids, mut later) = (vec![], vec![]);
            for &(m, ret) in &fns {
                if promise(self, ret) {
                    later.push(m);
                } else if ret == unit {
                    voids.push(m);
                } else {
                    out.push(m);
                }
            }
            // Among those returning a value, one returning `any` or `unknown` first: it takes the
            // arrow's result as it is, where another might convert it (`(x) => any` before
            // `(x) => string`). The union's order is canonical (`Ctx::canon_key`), not as
            // written, so it can't decide this.
            out.sort_by_key(|m| match self.cx.ty.kind(*m) {
                TyKind::FnPtr { ret, .. } => self.cx.dynamic(*ret).is_none(),
                _ => true,
            });
            out.append(&mut voids);
            out.append(&mut later);
        }
        out
    }

    /// The arrow `e` called where it is written; one an adapter calls in place
    /// (`callback::immediate_wrapper`) is typed by it, and a parameter without a type or a
    /// default by the argument `args` passes for it, as TypeScript types it (#6287).
    pub(super) fn immediate_closure(&mut self, e: &ast::Expr, args: &[ast::Expr]) -> hir::Expr {
        let exp = match self.immediate_hint {
            Some((span, t)) if span == e.span => {
                self.immediate_hint = None;
                Some(t)
            }
            _ => self.called_with(e, args),
        };
        self.closure(e, exp, false)
    }

    /// The function type the arrow `e` has from the arguments `args` of its call: the types of
    /// those passed for parameters written without one, the rest left open. `None` when every
    /// parameter has a type or a default.
    fn called_with(&mut self, e: &ast::Expr, args: &[ast::Expr]) -> Option<TyId> {
        let ast::ExprKind::Arrow { params, .. } = &e.kind else {
            return None;
        };
        let open = |p: &ast::ArrowParam| p.ty.is_none() && p.default.is_none();
        if !params.iter().any(open) {
            return None;
        }
        let error = self.cx.ty.error;
        // What a spread passes is not told apart by parameter.
        let plain = (args.iter())
            .position(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
            .unwrap_or(args.len());
        let mut own = vec![];
        for (i, p) in params.iter().enumerate() {
            let passed = match p.rest {
                true => args.get(i..).filter(|_| plain == args.len()),
                false => args[..plain].get(i..i + 1),
            };
            let types: Option<Vec<TyId>> = passed.filter(|_| open(p)).and_then(|args| {
                (args.iter())
                    .map(|a| self.remembered_type(a).map(|t| self.cx.widened(t)))
                    .collect()
            });
            own.push(match types {
                Some(ts) if p.rest && !ts.is_empty() => {
                    let elem = self.cx.union_of(&ts, false, p.name.span);
                    self.cx.ty.intern(TyKind::Array(elem))
                }
                Some(ts) if !p.rest => ts[0],
                _ => error,
            });
        }
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params: own,
            ret: error,
            throws: error,
            rest: params.last().is_some_and(|p| p.rest),
        }))
    }

    /// The closure's error type: written or expected (`declared`), else what its body is known
    /// to throw now (re-checked once every error type is inferred, `crate::throws`).
    pub(super) fn closure_error(
        &mut self,
        def: DefId,
        declared: Option<TyId>,
        frame: &Frame,
        span: Span,
    ) -> Option<TyId> {
        let from_body = declared.is_none();
        let ty = match declared {
            Some(t) => {
                let t = self.cx.canon_error(Some(t));
                self.cx.open_clause(t)
            }
            None if common().types => self.cx.common_error(),
            None => self.body_error_now(frame),
        };
        self.cx.fn_info_mut(def).declared_throws = Some(crate::defs::DeclaredThrows {
            ty,
            span,
            from_body,
            written: None,
            by_c: false,
        });
        ty
    }

    /// What a closure's body (`frame`) is known to throw now. A call back into the function
    /// being checked (recursion, #1111) counts what that function's body throws before the
    /// closure (the final inference re-checks it): its error type is not known yet.
    pub(super) fn body_error_now(&mut self, frame: &Frame) -> Option<TyId> {
        let (t, open) = asks_open(|| self.body_error_known(frame));
        match open && common().sets {
            // Anything, by rule.
            true => {
                let any = self.cx.common_error();
                self.cx.join_errors(t, any)
            }
            false => t,
        }
    }

    fn body_error_known(&mut self, frame: &Frame) -> Option<TyId> {
        let me = self.body_def.filter(|d| self.cx.checking.contains(d));
        let Some(me) = me.filter(|d| self.cx.fn_info(*d).throw_srcs.is_empty()) else {
            return crate::body::returns::srcs_now(self.cx, &frame.uncaught);
        };
        let base = self.outer.first().unwrap_or(&self.f);
        let so_far = base.uncaught.clone();
        self.cx.fn_info_mut(me).throw_srcs = so_far;
        let t = crate::body::returns::srcs_now(self.cx, &frame.uncaught);
        self.cx.fn_info_mut(me).throw_srcs = vec![];
        // A program checked again for the error types of function types written without
        // `throws` (`throws::fn_types`): a call back counts what the function threw in the
        // previous check.
        let calls_back = (frame.uncaught.iter())
            .any(|s| matches!(s, crate::defs::ThrowSrc::Call(g, ..) if *g == me));
        let hint = calls_back.then(|| self.cx.recursion_hint(me)).flatten();
        self.cx.join_errors(t, hint)
    }

    /// Does an arrow's function type end in a rest parameter: its own (`(...args: any[]) => …`),
    /// or the expected type's when the arrow leaves that one out (`(event) => …` for
    /// `(event: string, ...args: any[]) => void`)? `None` after reporting a rest parameter that
    /// doesn't stand where the expected type has its own (both are an array of the remaining
    /// arguments), or named parameters for the arguments of the expected rest parameter.
    pub(super) fn closure_rest(
        &mut self,
        params: &[ast::ArrowParam],
        exp: Option<&[TyId]>,
        exp_rest: bool,
    ) -> Option<bool> {
        let own = params.last().filter(|p| p.rest);
        let Some(exp) = exp else {
            return Some(own.is_some());
        };
        match (own, exp_rest) {
            (None, false) => return Some(false),
            (Some(_), true) if params.len() == exp.len() => return Some(true),
            (None, true) if params.len() < exp.len() => return Some(true),
            _ => {}
        }
        let d = match own {
            Some(p) if !exp_rest => Diagnostic::error(
                format!(
                    "the rest parameter `...{}` takes parameters the function type it is used as lists one by one, which is not supported yet",
                    p.name.name
                ),
                p.name.span,
            )
            .with_note("the function type has fixed parameters and no rest parameter; take them one by one (`(a, b) => …`)"),
            Some(p) => Diagnostic::error(
                format!(
                    "the rest parameter `...{}` must stand where the function type it is used as has its rest parameter",
                    p.name.name
                ),
                p.name.span,
            )
            .with_note("Velt passes the rest arguments as one array; take the parameters the function type lists one by one"),
            None => {
                let p = &params[exp.len() - 1];
                Diagnostic::error(
                    format!(
                        "parameter `{}` takes an argument of the function type's rest parameter, which is not supported yet",
                        p.name.name
                    ),
                    p.name.span,
                )
                .with_note("take the rest arguments as a rest parameter (`(...args) => …`) and read them from the array")
            }
        };
        self.cx.error(d);
        None
    }

    /// `(params) => ret throws err`, or for an async arrow `(params) => Promise<ret, err>`;
    /// `rest`: the last parameter is a rest parameter.
    pub(super) fn closure_type(
        &mut self,
        params: Vec<TyId>,
        rest: bool,
        ret: TyId,
        err: Option<TyId>,
        is_async: bool,
    ) -> TyId {
        let never = self.cx.ty.never;
        let err = err.unwrap_or(never);
        let (ret, throws) = if is_async {
            (self.cx.ty.promise_rejecting(ret, err), never)
        } else {
            (ret, err)
        };
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// The declared return type of an arrow (`Promise<T>` → `T` for async arrows).
    pub(super) fn closure_ret_annotation(&mut self, t: &ast::TypeExpr, is_async: bool) -> TyId {
        // An async arrow's `Promise<T>` rejects with what it throws (`throws::promise_sites`).
        let outer = std::mem::replace(&mut self.cx.fn_sites.async_ret, is_async);
        let r = self.resolve(t);
        self.cx.fn_sites.async_ret = outer;
        if !is_async || self.cx.ty.is_bottom(r) {
            return r;
        }
        match self.cx.ty.promise_payload(r) {
            // `Promise<Promise<T>>` is `Promise<T>` (`collect::sigs`, #6288).
            Some(mut p) => {
                while let Some(inner) = self.cx.ty.promise_payload(p) {
                    p = inner;
                }
                p
            }
            None => {
                let found = self.cx.display(r);
                self.cx.error(
                    Diagnostic::error(
                        "the return type of an async function must be `Promise<T>`",
                        t.span,
                    )
                    .with_note(format!("write `Promise<{found}>`")),
                );
                r
            }
        }
    }

    /// Type `t` of the default of arrow parameter `p`; an error where `p` unpacks elements the
    /// empty array `t` says nothing about (`([a = 1, b = "s"] = []) => …`).
    fn unpacked_default(&mut self, p: &ast::ArrowParam, t: TyId) -> TyId {
        let binds = matches!(p.pattern.as_ref().map(|q| &q.kind),
            Some(ast::PatternKind::Array { elems, .. }) if !elems.is_empty());
        if !binds || self.cx.ty.array_elem(t) != Some(self.cx.ty.never) {
            return t;
        }
        self.cx.error(
            Diagnostic::error("type annotations needed for this parameter", p.name.span)
                .with_note("its default is an empty array: write the type of the elements (`([a = 1]: number[] = []) => ...`)"),
        );
        self.cx.ty.error
    }

    pub(super) fn closure_param_types(
        &mut self,
        params: &[ast::ArrowParam],
        exp: Option<&[TyId]>,
        untyped: Option<TyId>,
    ) -> Vec<TyId> {
        let mut out = vec![];
        for (i, p) in params.iter().enumerate() {
            let from_ctx = exp
                .and_then(|ps| ps.get(i).copied())
                .filter(|t| !self.cx.ty.has_error(*t));
            let ty = match (&p.ty, from_ctx) {
                (Some(t), _) => self.resolve(t),
                (None, Some(t)) => t,
                (None, None) if p.default.is_some() => {
                    let e = p.default.as_ref().expect("ICE: checked above");
                    // `({ a = 1 } = {})`: with the names the pattern has a default for.
                    let named = (p.pattern.as_ref())
                        .and_then(|q| velt_syntax::destructured_default_type(q, e));
                    match named {
                        Some(t) => self.resolve(&t),
                        None if self.uses_surroundings(e) => self.surrounded_default_type(e),
                        None => {
                            let t = crate::body::defaults::untyped_param(self.cx, self.module, e);
                            self.unpacked_default(p, t)
                        }
                    }
                }
                (None, None) if untyped.is_some() => {
                    if self.overload_any.callbacks {
                        self.overload_any.values.insert(p.name.span);
                    }
                    untyped.expect("ICE: checked above")
                }
                (None, None) => {
                    let what = match p.pattern {
                        Some(_) => "this parameter".to_string(),
                        // A wrapper's own parameter (`#args` of a callback adapter, #3296):
                        // the program never wrote it, so name the function passed.
                        None if p.name.name.starts_with('#') => {
                            "the arguments of the function passed here".to_string()
                        }
                        None => format!("parameter `{}`", p.name.name),
                    };
                    self.cx.error(
                        Diagnostic::error(format!("type annotations needed for {what}"), p.name.span)
                            .with_note("annotate it (`(x: i64) => ...`) or pass the function where a function type is expected"),
                    );
                    self.cx.ty.error
                }
            };
            out.push(ty);
        }
        out
    }
}

/// Is `e` an array or object literal, or does it choose between values of which one is?
fn gives_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Array(_) | ast::ExprKind::Object(_) => true,
        ast::ExprKind::Paren(x) => gives_literal(x),
        ast::ExprKind::Cond { then, els, .. } => gives_literal(then) || gives_literal(els),
        _ => false,
    }
}

/// Is `e` an arrow that takes its parameters from what is expected, or a literal with one, or does it
/// choose between values of which one is?
pub(super) fn gives_arrow(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => gives_arrow(x),
        ast::ExprKind::Cond { then, els, .. } => gives_arrow(then) || gives_arrow(els),
        _ => context_sensitive(e),
    }
}

//! What a callback adapter (`callback`) knows about the function it wraps: its parameters and
//! result (`named_fn_sig`, for a function passed by name: how many parameters it takes, how many
//! it needs, and what it returns), and the expected function type with the parameters still
//! being inferred filled in from them.

use velt_syntax::ast;

use velt_common::Diagnostic;

use super::callback_wrap::{plan, Plan, Shape};
use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// What a callback adapter needs to know about the function a name refers to.
pub(super) struct FnSig {
    /// Its parameter types, how many of them must be passed (the others are optional, have
    /// defaults or are the rest parameter), and whether the last is a rest parameter.
    pub params: Vec<TyId>,
    pub required: usize,
    pub rest: bool,
    /// Its result type (`None` when not asked for).
    pub ret: Option<TyId>,
    /// It has type parameters, inferred where it is used.
    pub generic: bool,
}

impl FnSig {
    /// Its parameters as a wrapper sees them.
    pub fn shape(&self) -> Shape {
        Shape::of(self.params.len(), self.rest)
    }
}

/// How many of `params` must be passed: those before the first with a default or the rest
/// parameter.
pub(super) fn required(params: &[crate::defs::ParamSig], rest: bool) -> usize {
    let fixed = params.len() - usize::from(rest && !params.is_empty());
    params[..fixed]
        .iter()
        .take_while(|p| p.default.is_none())
        .count()
}

impl FnCx<'_, '_> {
    /// `exp` with each parameter whose type is still being inferred (`A` of
    /// `reduce<A>(f: (acc: A, x: T, i: i64) => A, init: A)`) taken from the wrapped function's
    /// parameters `own`, so the wrapper's parameters have types.
    pub(super) fn fill_unknown_params(&mut self, exp: TyId, own: &[TyId]) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(exp).clone()
        else {
            return exp;
        };
        let mut filled = params.clone();
        for (p, o) in filled.iter_mut().zip(own) {
            if self.cx.ty.has_error(*p) && !self.cx.ty.has_error(*o) {
                *p = *o;
            }
        }
        if filled == params {
            return exp;
        }
        self.cx.ty.intern(TyKind::FnPtr {
            params: filled,
            ret,
            throws,
            rest,
        })
    }

    /// Does the function `sig` describes have a parameter with a default (or an optional one)
    /// whose type has no `undefined` where the expected type `want` passes one that may be
    /// `undefined` (`before: T | null = null` for `before?: T | null`)? Then it is wrapped even
    /// at the same shape: the wrapper's call applies the default where the argument is
    /// `undefined`, as JavaScript does (`default_args`).
    pub(super) fn defaults_take_undefined(&self, sig: &FnSig, want: &[TyId]) -> bool {
        let fixed = sig.params.len() - usize::from(sig.rest);
        let may_be_undefined =
            |t: TyId| (self.cx.ty.nothing_of(t)).is_some_and(|n| n.has_undefined());
        (sig.params[..fixed].iter().zip(want))
            .skip(sig.required)
            .any(|(&own, &w)| {
                may_be_undefined(w) && !may_be_undefined(own) && self.cx.dynamic(own).is_none()
            })
    }

    /// The arguments a wrapper of shape `want` (whose rest arguments are `elem`s) passes to the
    /// function `sig` describes (`callback_wrap::plan`). A parameter it fills from a rest
    /// argument that may not have been passed gets `undefined` then, as in JavaScript: its
    /// type or `elem` must admit `undefined` (or, for a function `arg` names, it gets its
    /// default); `None` after reporting one that doesn't.
    pub(super) fn adapter_args(
        &mut self,
        want: Shape,
        elem: Option<TyId>,
        sig: &FnSig,
        arg: &ast::Expr,
    ) -> Option<Plan> {
        let span = arg.span;
        let own = sig.shape();
        let passed = match want.rest {
            true => own.fixed,
            false => own.fixed.min(want.fixed),
        };
        // A call by name, or of a closure `const`, fills in defaults; another function value
        // is called with every parameter.
        let fills_defaults = match &arg.kind {
            ast::ExprKind::Ident(id) => {
                !self.is_local_name(&id.name) || self.local_closure_const(&id.name).is_some()
            }
            ast::ExprKind::Member { .. } => true,
            _ => false,
        };
        let required = if fills_defaults {
            sig.required
        } else {
            own.fixed
        };
        let args = plan(want, own, passed, required);
        let read = args.may_be_missing();
        let admits =
            |cx: &crate::ctx::Ctx, t: TyId| cx.dynamic(t).is_some() || cx.ty.core(t).is_some();
        let bad = (want.fixed..want.fixed + read)
            .filter_map(|i| sig.params.get(i))
            .find(|t| !elem.is_some_and(|e| admits(self.cx, e)) && !admits(self.cx, **t));
        if let Some(&t) = bad {
            let shown = self.cx.display(t);
            self.cx.error(
                Diagnostic::error(
                    format!("this function takes a `{shown}` where the function type passes its rest arguments, which may be fewer"),
                    span,
                )
                .with_note("a missing argument would be `undefined`: give the parameter a type that admits it (`x?: T`, `any`, `unknown`), or take the arguments as a rest parameter (`...xs: T[]`)"),
            );
            return None;
        }
        Some(args)
    }

    /// Can each of `params` take `undefined`: `void`, `any`, `unknown`, or a type with an
    /// `undefined` (`T | undefined`, an optional parameter's)?
    pub(super) fn admit_undefined(&self, params: &[TyId]) -> bool {
        params.iter().all(|&t| {
            t == self.cx.ty.unit
                || self.cx.dynamic(t).is_some()
                || (self.cx.ty.nothing_of(t)).is_some_and(|n| n.has_undefined())
        })
    }

    /// The parameter types of a function value of type `t`.
    pub(super) fn fn_params_of(&self, t: TyId) -> Vec<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, .. } => params.clone(),
            _ => vec![],
        }
    }

    /// The parameter types of the module-level function `callee` names (none when generic).
    pub(super) fn named_fn_params(&mut self, callee: &ast::Expr) -> Vec<TyId> {
        let ast::ExprKind::Ident(id) = &callee.kind else {
            return vec![];
        };
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(Item::Def(d)) if matches!(self.cx.info[d.0 as usize], DefInfo::Fn(_)) => {
                let f = self.cx.fn_info(d);
                match f.generics.len() {
                    0 => f.params.iter().map(|p| p.ty).collect(),
                    _ => vec![],
                }
            }
            _ => vec![],
        }
    }

    /// Whether a function returning `ret` fits where one returning `want` is expected only
    /// through its result: `want` is a union (or `T | null`) with `ret` as a member, or with a
    /// promise that also rejects with more than the promise `ret` does (the errors of other
    /// functions stored there: `throws::promise_sites`).
    pub(super) fn result_widens(&mut self, ret: TyId, want: TyId) -> bool {
        if ret == want {
            return false;
        }
        let inner = self.cx.ty.core(want).unwrap_or(want);
        let members = match self.cx.union_members(inner) {
            Some(ms) => ms,
            None => vec![inner],
        };
        members.contains(&ret)
            || inner != ret
                && members
                    .into_iter()
                    .any(|m| m != want && self.rejects_more(m, ret))
    }

    /// Is `m` a promise of what promise `p` settles with that may reject with all `p` does?
    fn rejects_more(&mut self, m: TyId, p: TyId) -> bool {
        let (&TyKind::Promise(a, e), &TyKind::Promise(b, f)) =
            (self.cx.ty.kind(m), self.cx.ty.kind(p))
        else {
            return false;
        };
        a == b && self.cx.error_outside(Some(e), Some(f)).is_none()
    }

    /// The parameters (and with `with_ret` the result type, inferring it from the body if
    /// needed) of the function `arg` names: a local of function type (a closure `const` knows
    /// which of its parameters have defaults), or a non-generic module-level function.
    pub(super) fn named_fn_sig(&mut self, arg: &ast::Expr, with_ret: bool) -> Option<FnSig> {
        if let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &arg.kind
        {
            return self.static_method_sig(object, prop, with_ret);
        }
        if let Some(made) = crate::own_names::made(arg) {
            return self.made_fn_sig(&made);
        }
        let ast::ExprKind::Ident(id) = &arg.kind else {
            return None;
        };
        if let Some(t) = self.peek_local_ty(&id.name) {
            let TyKind::FnPtr {
                params, ret, rest, ..
            } = self.cx.ty.kind(t).clone()
            else {
                return None;
            };
            let closure = self.local_closure_const(&id.name);
            let required = match closure {
                Some(c) => required(&self.cx.fn_info(c).params, rest),
                None => params.len() - usize::from(rest),
            };
            return Some(FnSig {
                params,
                required,
                rest,
                ret: Some(ret),
                generic: false,
            });
        }
        match self.cx.lookup_item_at(self.module, &id.name, id.span)? {
            Item::Def(d) if matches!(self.cx.info[d.0 as usize], DefInfo::Fn(_)) => {
                Some(self.def_sig(d, id.span, with_ret))
            }
            // A module variable holding a function.
            Item::Def(d) => {
                let TyKind::FnPtr {
                    params, ret, rest, ..
                } = self.cx.ty.kind(self.cx.global(d)?.ty).clone()
                else {
                    return None;
                };
                self.takes_index(&params).then(|| FnSig {
                    required: params.len() - usize::from(rest),
                    params,
                    rest,
                    ret: Some(ret),
                    generic: false,
                })
            }
            _ => None,
        }
    }

    /// The [`FnSig`] of a function expression that uses its own name.
    fn made_fn_sig(&mut self, made: &crate::own_names::Made) -> Option<FnSig> {
        let mut params = vec![];
        for (ty, optional) in &made.params {
            params.push(match optional {
                true => self.resolve_quiet(&crate::call_sigs::or_undefined((*ty).clone()))?,
                false => self.resolve_quiet(ty)?,
            });
        }
        let fixed = params.len() - usize::from(made.rest);
        let first_optional = made.params.iter().position(|(_, optional)| *optional);
        Some(FnSig {
            required: first_optional.map_or(fixed, |k| k.min(fixed)),
            params,
            rest: made.rest,
            ret: match made.ret {
                Some(t) => Some(self.resolve_quiet(t)?),
                None => None,
            },
            generic: false,
        })
    }

    /// The type arguments of function `d` (named `name`) used as a value, from what is known of
    /// them: one that is missing is an error, and so is one inferred here (not of `given`) that
    /// breaks its bound (`T extends { length: number }`), as in a call. What a class or a JSX
    /// element gives stands for a parameter nothing uses, and has no bound to meet.
    pub(super) fn fn_value_args(
        &mut self,
        d: DefId,
        name: &str,
        (slots, given): (&[Option<TyId>], &[bool]),
        span: velt_common::Span,
    ) -> Vec<TyId> {
        // One that only names what is thrown is an error where nothing says it (`error_arguments`).
        let defaults = self.cx.fn_info(d).generics.defaults.clone();
        let mut known = slots.to_vec();
        for (s, d) in known.iter_mut().zip(defaults).filter(|(s, _)| s.is_none()) {
            *s = d.filter(|t| self.cx.names_only_errors(*t));
        }
        let slots = &known[..];
        if slots.iter().any(Option::is_none) {
            self.cx.error(
                velt_common::Diagnostic::error(
                    format!("cannot infer the type arguments of generic function `{name}`"),
                    span,
                )
                .with_note("use it where a function type is expected, e.g. `const f: (x: i64) => i64 = ...`"),
            );
        }
        if given.iter().all(|g| *g) {
            return slots.iter().flatten().copied().collect();
        }
        let mut c = self.fn_callable(d, format!("function `{name}`"), span);
        for (k, _) in given.iter().enumerate().filter(|(_, g)| **g) {
            c.bounds.get_mut(k).into_iter().for_each(Vec::clear);
            c.constraints.get_mut(k).into_iter().for_each(|b| *b = None);
        }
        self.solve_slots(&c, slots, true, span, &[])
    }

    /// The [`FnSig`] of the function `d`.
    fn def_sig(&mut self, d: DefId, span: velt_common::Span, with_ret: bool) -> FnSig {
        let rest = crate::body::defaults::has_rest(self.cx, d);
        let f = self.cx.fn_info(d);
        let params = f.params.iter().map(|p| p.ty).collect();
        let generic = f.generics.len() > 0;
        let required = required(&f.params, rest);
        let ret = with_ret.then(|| self.callee_ret(d, span));
        FnSig {
            params,
            required,
            rest,
            ret,
            generic,
        }
    }

    /// `C.f` naming a static method without type parameters of its own that doesn't use `this`
    /// (which can't be a value): like a module-level function in `named_fn_sig`. Also `this.f`
    /// in a static method, as the declaring class sees `f` (the wrapper calls `this.f(…)`).
    fn static_method_sig(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        with_ret: bool,
    ) -> Option<FnSig> {
        let m = self.static_method_def(object, prop)?;
        Some(self.def_sig(m, prop.span, with_ret))
    }

    /// The static method `object.prop` names (`C.s`, `this.s` in a static method), when it is
    /// one taken as a value as it is (no type parameters of its own, no `this` read).
    pub(super) fn static_method_def(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
    ) -> Option<DefId> {
        let (d, via_this) = match (&object.kind, self.static_this) {
            (ast::ExprKind::This, Some((_, declaring))) => (declaring, true),
            (ast::ExprKind::Ident(id), _) => {
                if self.peek_local_ty(&id.name).is_some() {
                    return None;
                }
                let Item::Def(d) = self.cx.lookup_item_at(self.module, &id.name, id.span)? else {
                    return None;
                };
                (d, false)
            }
            _ => return None,
        };
        self.cx.adt(d)?;
        let (m, owner_generics, _) = self.find_static(d, &prop.name).ok()?;
        let f = self.cx.fn_info(m.def);
        let uses_this = !via_this && self.cx.static_this.contains_key(&m.def);
        if f.generics.len() != owner_generics || uses_this {
            return None;
        }
        Some(m.def)
    }

    /// What calling the named function `d` gives: its result type, a promise of it for an
    /// `async` function.
    pub(super) fn callee_ret(&mut self, d: DefId, span: velt_common::Span) -> TyId {
        let r = crate::body::returns::ret_of(self.cx, d, span);
        if self.is_async_fn(d) {
            self.async_call_ret(d, r)
        } else {
            r
        }
    }
}

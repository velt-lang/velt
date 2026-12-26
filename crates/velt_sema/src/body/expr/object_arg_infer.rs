//! Type arguments inferred from an object literal's function members, as TypeScript infers
//! them: `run({ handler: (rq: Ctx, n: number) => n * 2 })` for
//! `run<S, R>(o: Options<S, R>)` with `handler(rq: Ctx, input: S): R | Promise<R>` gives
//! `S = number` and `R = number`. A member arrow whose parameters are all written is checked on
//! its own (a trial, rolled back), and its type offers candidates as an arrow argument's does, and
//! so does the type of a function named there (`{ handler: load }`, `{ handler }`, `{ handler:
//! api.load }`); the literal is then checked against the interface at those arguments.
//!
//! An arrow with only some of its parameters' types written (`reduce: (s, a: number) => s + a`)
//! offers those.
//!
//! What those leave open and an arrow without written parameter types needs comes from the values of
//! the other fields (`{ input: BookSchema, handler: ({ input }) => … }`), and then the result of
//! that arrow is a candidate too. Any other open slot takes the value of a field once no other
//! argument can give it (`{ n: () => 1, one: 5 }` for a `one: T`, #7462): a field's value may be
//! narrower than what the slot has to be.
//!
//! An arrow may declare fewer parameters than the method (`handler: async (): Promise<T[]> =>
//! …`, sigx's `serverFn({ handler })`, #5216): its written parameters and result are candidates,
//! and a parameter of an interface type offers its fields (`({ input }: { input: number })` for
//! `HandlerArgs<S>` gives `S = number`). The slots only the left-out parameters name get their
//! defaults (`open_slots`). A generator function expression says as much as an arrow does.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

/// A method of the interface: its name, the types of its parameters, and its result.
type Method = (String, Vec<TyId>, TyId);

impl FnCx<'_, '_> {
    /// Candidates for `slots` from object literal `arg` where `pat` (an interface over the call's
    /// type parameters, or one or nothing) is expected. `context`: the slots the call's expected
    /// result gives. Returns the slots left open that a member's result has `never` for (`{ next:
    /// () => stop() }` for `next(): Promise<T>`): `never`, unless another argument gives them.
    /// `fields_give`: no argument after this one gives a slot, so its fields do; what the type
    /// parameters extend, of which one that extends keys keeps the literal (`K extends keyof T`).
    pub(super) fn infer_from_object_members(
        &mut self,
        arg: &ast::Expr,
        pat: TyId,
        (slots, context): (&mut [Option<TyId>], &[Option<TyId>]),
        fields_give: Option<&[Option<TyId>]>,
    ) -> Vec<usize> {
        let mut never = vec![];
        let ast::ExprKind::Object(props) = &arg.kind else {
            return never;
        };
        let core = self.cx.ty.opt_payload(pat).unwrap_or(pat);
        let TyKind::Dyn(d, args) = self.cx.ty.kind(core).clone() else {
            return never;
        };
        if self.cx.dynamic(core).is_some() || slots.iter().all(Option::is_some) {
            return never;
        }
        let Some(info) = self.cx.iface(d) else {
            return never;
        };
        let methods: Vec<Method> = (info.methods.iter())
            .filter(|m| m.generics.names.is_empty() && !m.is_getter)
            .map(|m| {
                (
                    m.name.clone(),
                    m.params.iter().map(|p| p.ty).collect(),
                    m.ret,
                )
            })
            .collect();
        let fields: Vec<(String, TyId)> = (info.fields.iter())
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let mut sargs = args.clone();
        sargs.push(self.cx.ty.error);
        for prop in props {
            let shorthand;
            let (key, value) = match prop {
                ast::ObjectProp::KeyValue(key, value) => (key, value),
                // `{ handler }`: the function of that name.
                ast::ObjectProp::Shorthand(name) => {
                    shorthand = named(name);
                    (name, &shorthand)
                }
                _ => continue,
            };
            // An arrow without parameters or a written result says nothing by what it takes, and
            // its result is better typed by the call's context where that gives the slot
            // (`const n: i32 = pick({ get: () => 1 })`).
            let (takes, bare) = match &value.kind {
                ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => {
                    let Some((taken, written_ret)) = written_parts(value) else {
                        // An arrow with only some of its parameters' types written, if any.
                        let method = methods.iter().find(|(n, ..)| *n == key.name);
                        if let (
                            ast::ExprKind::Arrow {
                                type_params,
                                params,
                                ..
                            },
                            Some((_, ps, _)),
                        ) = (&value.kind, method)
                        {
                            if type_params.is_empty() && !params.iter().any(|p| p.rest) {
                                self.match_written_params(params, ps, &sargs, slots);
                            }
                        }
                        continue;
                    };
                    (Some(taken), taken == 0 && !written_ret)
                }
                // The type of a function named there is its own.
                ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } => (None, false),
                _ => continue,
            };
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            let takes = match takes {
                Some(n) => n,
                None => match self.takes_of_named(value) {
                    Some(n) => n,
                    None => continue,
                },
            };
            if takes > ps.len() {
                continue;
            }
            let params: Vec<TyId> = (ps[..takes].iter())
                .map(|t| self.cx.subst(*t, &sargs))
                .collect();
            let ret = self.cx.subst(*ret, &sargs);
            let unknown = self.cx.ty.error;
            let want = self.cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws: unknown,
                rest: false,
            });
            // A method that names none of the call's type parameters has nothing to offer.
            if !super::iface_adapt::has_params(self.cx, want) {
                continue;
            }
            // Its own type, without what the call expects of it.
            let Some(have) = self.remembered_type(value) else {
                continue;
            };
            self.never_at(want, have, &mut never);
            if bare {
                let mut found = slots.to_vec();
                self.cx.match_ty(want, have, &mut found);
                for ((s, c), f) in slots.iter_mut().zip(context).zip(found) {
                    if c.is_none() {
                        *s = f;
                    }
                }
                continue;
            }
            self.cx.match_ty(want, have, slots);
            // A parameter of an interface or object type written as another object type: its
            // fields, by name.
            if let (TyKind::FnPtr { params: wps, .. }, TyKind::FnPtr { params: hps, .. }) =
                (self.cx.ty.kind(want).clone(), self.cx.ty.kind(have).clone())
            {
                for (w, h) in wps.into_iter().zip(hps) {
                    self.match_fields(w, h, slots);
                }
            }
        }
        self.infer_from_field_values(
            props,
            (&fields, &methods),
            &sargs,
            (slots, context),
            fields_give,
        );
        self.infer_from_contextual_results(props, &methods, &sargs, slots);
        never.retain(|&k| slots.get(k) == Some(&None));
        never
    }

    /// Does a property of object literal `arg` give a field of interface `pat` whose type names one
    /// of the open `slots`?
    pub(super) fn field_gives_slot(
        &mut self,
        arg: &ast::Expr,
        pat: TyId,
        slots: &[Option<TyId>],
    ) -> bool {
        let ast::ExprKind::Object(props) = &arg.kind else {
            return false;
        };
        let core = self.cx.ty.opt_payload(pat).unwrap_or(pat);
        let TyKind::Dyn(d, args) = self.cx.ty.kind(core).clone() else {
            return false;
        };
        let Some(info) = self.cx.iface(d).filter(|_| self.cx.dynamic(core).is_none()) else {
            return false;
        };
        let given = |name: &str| {
            props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(key, _) | ast::ObjectProp::Shorthand(key) => {
                    key.name == name
                }
                _ => false,
            })
        };
        let fields: Vec<TyId> = (info.fields.iter().filter(|f| given(&f.name)))
            .map(|f| f.ty)
            .collect();
        fields.into_iter().any(|t| {
            let mut named = vec![];
            let t = self.cx.subst(t, &args);
            crate::types::collect_params(&self.cx.ty, t, &mut named);
            named.iter().any(|&k| slots.get(k as usize) == Some(&None))
        })
    }

    /// Candidates from the parameters that arrow parameters `params` write the types of, beside
    /// others that take theirs from the method (`reduce: (s, a: number) => s + a`): those of the
    /// method are `method`.
    fn match_written_params(
        &mut self,
        params: &[ast::ArrowParam],
        method: &[TyId],
        sargs: &[TyId],
        slots: &mut [Option<TyId>],
    ) {
        for (p, want) in params.iter().zip(method) {
            let Some(have) = p.ty.as_ref().and_then(|t| self.resolve_quiet(t)) else {
                continue;
            };
            let want = self.cx.subst(*want, sargs);
            if super::iface_adapt::has_params(self.cx, want) {
                self.cx.match_ty(want, have, slots);
                self.match_fields(want, have, slots);
            }
        }
    }

    /// Candidates from the values the literal gives fields (`input: BookSchema` for `input?:
    /// Schema<unknown, S>`) for the slots that nothing else gives: those the parameters of an
    /// arrow of the literal take their types from, and with `all` (what the type parameters
    /// extend) the others too. Not from functions, which may be such arrows.
    fn infer_from_field_values(
        &mut self,
        props: &[ast::ObjectProp],
        (fields, methods): (&[(String, TyId)], &[Method]),
        sargs: &[TyId],
        (slots, context): (&mut [Option<TyId>], &[Option<TyId>]),
        all: Option<&[Option<TyId>]>,
    ) {
        let mut needed = match all {
            Some(_) => (0..slots.len() as u32).collect(),
            None => vec![],
        };
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            if !super::arrow_defaults::context_sensitive(value) {
                continue;
            }
            for (_, params, _) in methods.iter().filter(|(n, ..)| *n == key.name) {
                for p in params {
                    let p = self.cx.subst(*p, sargs);
                    crate::types::collect_params(&self.cx.ty, p, &mut needed);
                }
            }
        }
        let open = |k: &u32| {
            let none = |all: &[Option<TyId>]| all.get(*k as usize).is_some_and(Option::is_none);
            none(slots) && none(context)
        };
        needed.retain(open);
        if needed.is_empty() {
            return;
        }
        let mut found = slots.to_vec();
        let mut keys = vec![];
        for prop in props {
            let shorthand;
            let (key, value) = match prop {
                ast::ObjectProp::KeyValue(key, value) => (key, value),
                ast::ObjectProp::Shorthand(name) => {
                    shorthand = named(name);
                    (name, &shorthand)
                }
                _ => continue,
            };
            let Some((_, t)) = fields.iter().find(|(n, _)| *n == key.name) else {
                continue;
            };
            let want = self.cx.subst(*t, sargs);
            let want = self.cx.ty.opt_payload(want).unwrap_or(want);
            let function = matches!(self.cx.ty.kind(want), TyKind::FnPtr { .. });
            if function
                || !super::iface_adapt::has_params(self.cx, want)
                || super::arrow_defaults::context_sensitive(value)
            {
                continue;
            }
            // What says nothing by itself is left to the check.
            if super::args::deferred(value) && !super::ops::untyped(value) {
                continue;
            }
            // `key: "id"` for a `K extends keyof T`: what `K` extends says that it is `"id"`.
            if let TyKind::Param(k) = *self.cx.ty.kind(want) {
                if let Some(&Some(bound)) = all.and_then(|all| all.get(k as usize)) {
                    keys.push((want, bound, value.clone()));
                    continue;
                }
            }
            let Some(have) = self.remembered_type(value) else {
                continue;
            };
            // `init: 1` gives a `number`, `mode: "a"` a `string`, as an argument does; a value of a
            // declared `Mode` gives that.
            let have = match super::ops::untyped(value) || self.widening_arm(value) {
                true => self.cx.widened(have),
                false => have,
            };
            self.cx.match_ty(want, have, &mut found);
            self.match_fields(want, have, &mut found);
        }
        // Once the other fields gave the type whose keys they are.
        for (want, bound, value) in keys {
            let given = self.cx.subst_known(bound, &found);
            if self.cx.ty.has_error(given) {
                continue;
            }
            let have = self.remembered_trial(&value, given, |s| {
                s.expr(&value, Some(given), crate::body::Want::Borrow).ty
            });
            if let Some(have) = have {
                self.cx.match_ty(want, have, &mut found);
            }
        }
        for k in needed {
            slots[k as usize] = found[k as usize];
        }
    }

    /// Candidates from the results of arrows whose parameters take their types from the method
    /// (`handler: async ({ input }) => input.title`), once the slots those name are known: such an
    /// arrow is checked on its own with these parameters.
    fn infer_from_contextual_results(
        &mut self,
        props: &[ast::ObjectProp],
        methods: &[Method],
        sargs: &[TyId],
        slots: &mut [Option<TyId>],
    ) {
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            if !super::arrow_defaults::context_sensitive(value) || slots.iter().all(Option::is_some)
            {
                continue;
            }
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            let ret = self.cx.subst(*ret, sargs);
            if !super::iface_adapt::has_params(self.cx, ret) {
                continue;
            }
            let mut params = vec![];
            for p in ps {
                let p = self.cx.subst(*p, sargs);
                params.push(self.cx.subst_known(p, slots));
            }
            if params.iter().any(|p| self.cx.ty.has_error(*p)) {
                continue;
            }
            let unknown = self.cx.ty.error;
            let given = self.cx.ty.intern(TyKind::FnPtr {
                params,
                ret: unknown,
                throws: unknown,
                rest: false,
            });
            let have = self.remembered_trial(value, given, |s| {
                s.expr(value, Some(given), crate::body::Want::Borrow).ty
            });
            if let Some(&TyKind::FnPtr { ret: found, .. }) = have.map(|h| self.cx.ty.kind(h)) {
                self.cx.match_ty(ret, found, slots);
            }
        }
    }

    /// How many parameters the function named `e` has; `None` when `e` is no function of one
    /// signature, or a generic one.
    pub(super) fn takes_of_named(&mut self, e: &ast::Expr) -> Option<usize> {
        let t = self.remembered_type(e)?;
        match self.cx.ty.kind(t) {
            TyKind::FnPtr {
                params,
                rest: false,
                ..
            } => Some(params.len()),
            _ => None,
        }
    }

    /// Candidates from the fields of object type `have` for those of the same names in `want`,
    /// an interface or object type over the call's type parameters.
    fn match_fields(&mut self, want: TyId, have: TyId, slots: &mut [Option<TyId>]) {
        if want == have || !super::iface_adapt::has_params(self.cx, want) {
            return;
        }
        let fields: Vec<(String, TyId)> = match self.cx.ty.kind(want).clone() {
            TyKind::Dyn(d, args) if self.cx.dynamic(want).is_none() => match self.cx.iface(d) {
                Some(i) => (i.fields.iter())
                    .map(|f| (f.name.clone(), f.ty))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|(n, t)| (n, self.cx.subst(t, &args)))
                    .collect(),
                None => return,
            },
            TyKind::Adt(d, args) => match self.cx.adt(d) {
                Some(a) => (a.fields.iter())
                    .map(|f| (f.name.clone(), f.ty))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|(n, t)| (n, self.cx.subst(t, &args)))
                    .collect(),
                None => return,
            },
            _ => return,
        };
        for (name, wt) in fields {
            if let Some((_, ht)) = self.field_of(have, &name) {
                self.cx.match_ty(wt, ht, slots);
            }
        }
    }
}

/// The value of the shorthand property `{ name }`.
pub(super) fn named(name: &ast::Ident) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(name.clone()),
        span: name.span,
    }
}

/// How many parameters the arrow or generator function expression `e` takes, all with a written
/// type, and whether its result is written; `None` for one with type parameters or a rest
/// parameter, and for any other expression.
fn written_parts(e: &ast::Expr) -> Option<(usize, bool)> {
    match &e.kind {
        ast::ExprKind::Arrow {
            type_params,
            params,
            ret,
            ..
        } => (type_params.is_empty() && params.iter().all(|p| p.ty.is_some() && !p.rest))
            .then_some((params.len(), ret.is_some())),
        ast::ExprKind::Function(d) if d.sig.is_generator => {
            let own = |p: &ast::Param| !p.rest && !ast::is_method_this(&p.name);
            (d.sig.generics.is_empty() && d.sig.params.iter().all(own))
                .then_some((d.sig.params.len(), d.sig.ret.is_some()))
        }
        _ => None,
    }
}

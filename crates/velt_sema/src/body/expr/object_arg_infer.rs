//! Type arguments inferred from an object literal's function members, as TypeScript infers
//! them: `run({ handler: (rq: Ctx, n: number) => n * 2 })` for
//! `run<S, R>(o: Options<S, R>)` with `handler(rq: Ctx, input: S): R | Promise<R>` gives
//! `S = number` and `R = number`. A member arrow whose parameters are all written is checked on
//! its own (a trial, rolled back), and its type offers candidates as an arrow argument's does, and
//! so does the type of a function named there (`{ handler: load }`, `{ handler }`); the literal is
//! then checked against the interface at those arguments.
//!
//! An arrow may declare fewer parameters than the method (`handler: async (): Promise<T[]> =>
//! …`, sigx's `serverFn({ handler })`, #5216): its written parameters and result are candidates,
//! and a parameter of an interface type offers its fields (`({ input }: { input: number })` for
//! `HandlerArgs<S>` gives `S = number`). The slots only the left-out parameters name get their
//! defaults (`open_slots`).

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Candidates for `slots` from object literal `arg` where `pat` (an interface over the call's
    /// type parameters, or one or nothing) is expected. `context`: the slots the call's expected
    /// result gives.
    pub(super) fn infer_from_object_members(
        &mut self,
        arg: &ast::Expr,
        pat: TyId,
        (slots, context): (&mut [Option<TyId>], &[Option<TyId>]),
    ) {
        let ast::ExprKind::Object(props) = &arg.kind else {
            return;
        };
        let core = self.cx.ty.opt_payload(pat).unwrap_or(pat);
        let TyKind::Dyn(d, args) = self.cx.ty.kind(core).clone() else {
            return;
        };
        if self.cx.dynamic(core).is_some() || slots.iter().all(Option::is_some) {
            return;
        }
        let Some(info) = self.cx.iface(d) else {
            return;
        };
        let methods: Vec<(String, Vec<TyId>, TyId)> = (info.methods.iter())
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
        self.infer_from_field_values(props, &fields, &sargs, slots);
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
                ast::ExprKind::Arrow {
                    type_params,
                    params,
                    ret: written_ret,
                    ..
                } => {
                    if !type_params.is_empty() || params.iter().any(|p| p.ty.is_none() || p.rest) {
                        continue;
                    }
                    let bare = params.is_empty() && written_ret.is_none();
                    (Some(params.len()), bare)
                }
                // A named function's type is its own.
                ast::ExprKind::Ident(_) => (None, false),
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
        self.infer_from_contextual_results(props, &methods, &sargs, slots);
    }

    /// Candidates from the values the literal gives fields (`input: BookSchema` for `input?:
    /// Schema<unknown, S>`), but functions, whose parameters may be typed by what is found here.
    fn infer_from_field_values(
        &mut self,
        props: &[ast::ObjectProp],
        fields: &[(String, TyId)],
        sargs: &[TyId],
        slots: &mut [Option<TyId>],
    ) {
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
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
            // `input: 5` types `S` as the argument `5` would; a literal is left to the check.
            if !matches!(
                value.kind,
                ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } | ast::ExprKind::Call { .. }
            ) {
                continue;
            }
            let Some(have) = self.remembered_type(value) else {
                continue;
            };
            self.cx.match_ty(want, have, slots);
            self.match_fields(want, have, slots);
        }
    }

    /// Candidates from the results of arrows whose parameters take their types from the method
    /// (`handler: async ({ input }) => input.title`), once the slots those name are known: such an
    /// arrow is checked on its own with these parameters.
    fn infer_from_contextual_results(
        &mut self,
        props: &[ast::ObjectProp],
        methods: &[(String, Vec<TyId>, TyId)],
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

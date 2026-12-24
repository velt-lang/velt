//! Type arguments inferred from an object literal's function members, as TypeScript infers
//! them: `run({ handler: (rq: Ctx, n: number) => n * 2 })` for
//! `run<S, R>(o: Options<S, R>)` with `handler(rq: Ctx, input: S): R | Promise<R>` gives
//! `S = number` and `R = number`. A member arrow whose parameters are all written is checked on
//! its own (a trial, rolled back), and its type offers candidates as an arrow argument's does;
//! the literal is then checked against the interface at those arguments.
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
        let mut sargs = args.clone();
        sargs.push(self.cx.ty.error);
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            let ast::ExprKind::Arrow {
                type_params,
                params,
                ret: written_ret,
                ..
            } = &value.kind
            else {
                continue;
            };
            // An arrow without parameters or a written result says nothing by what it takes, and
            // its result is better typed by the call's context where that gives the slot
            // (`const n: i32 = pick({ get: () => 1 })`).
            let bare = params.is_empty() && written_ret.is_none();
            if !type_params.is_empty() || params.iter().any(|p| p.ty.is_none() || p.rest) {
                continue;
            }
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            if params.len() > ps.len() {
                continue;
            }
            let params: Vec<TyId> = (ps[..params.len()].iter())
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

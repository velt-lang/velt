//! Checked conversions from `any` / `unknown` to a generic interface at other type arguments
//! (#1185): `x as Ctx<any, any>` where `x` holds a value implementing `Ctx<P, S>` (an object
//! literal's struct, a class instance, an instance of a generic class). Node keeps the object;
//! Velt wraps it in an adapter to `Ctx<any, any>`, chosen at run time by the value's type.
//!
//! The values such an `any` may hold are not all known here: a generic function makes
//! instances of a generic class that only lowering sees (`new G<T>(x)` in `mk<T>`). So one
//! adapter is made per recorded target, generic over the arguments it adapts from: the
//! adapter to `Ctx<any, number>` wraps a `Ctx<T0, number>`, and its instance at `T0 = string`
//! is the adapter from `Ctx<string, number>`. Each slot converts between `T0` and `any` as a
//! generic function does (boxing, a checked conversion out of `any`). An argument of the target that
//! names type parameters of the function around it (`v as Ctx<any, S>` in `f<S>`) is a parameter of the
//! adapter's too, the same in what it wraps: the function's are none of the adapter's.
//!
//! The conversions are recorded while bodies are checked ([`FnCx::note_dynamic_iface`]); once
//! every body is checked, [`make_dynamic_iface_adapters`] makes the adapter of each target.
//! Lowering instantiates it for each type an `any` holds that implements the interface at
//! other arguments (velt_vir `any_iface.rs`). A program without such a conversion is unchanged.
//! One for a value made at `never` is made too (`iface_adapt_never.rs`).

use velt_common::Span;

use super::iface_adapt::{adaptable, has_params, is_dynamic_arg, Adapter, Mode};
use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{DefId, TyId, TyKind};
use crate::resolve::TyEnv;

/// A recorded conversion target: the interface, its type arguments, and where it was written.
pub(crate) type DynIfaceTarget = (DefId, Vec<TyId>, usize, Span);

impl FnCx<'_, '_> {
    /// Record a checked conversion of a dynamic value to `exp` (or `exp | null`), when it is a
    /// generic interface type other than a dynamic one.
    pub(super) fn note_dynamic_iface(&mut self, exp: TyId, span: Span) {
        let t = self.cx.ty.opt_payload(exp).unwrap_or(exp);
        let TyKind::Dyn(iface, args) = self.cx.ty.kind(t).clone() else {
            return;
        };
        if args.is_empty() || self.cx.dynamic(t).is_some() {
            return;
        }
        let mut known = self.cx.dyn_iface_targets.iter();
        if known.any(|(i, a, ..)| *i == iface && *a == args) {
            return;
        }
        self.cx
            .dyn_iface_targets
            .push((iface, args, self.module, span));
    }

    /// [`Self::note_dynamic_iface`] of a union's member `m`. With a generic method, only for the
    /// objects made at `never` where an argument is dynamic: another adapter may be unable to pass
    /// that method's call on, an error (`Ctx::adapter_uses`) in a program that may convert no object
    /// that needs it.
    pub(super) fn note_dynamic_member(&mut self, m: TyId, span: Span) {
        let TyKind::Dyn(iface, args) = self.cx.ty.kind(m).clone() else {
            return;
        };
        let generic = (self.cx.iface(iface))
            .is_some_and(|i| i.methods.iter().any(|m| !m.generics.names.is_empty()));
        if !generic || !args.iter().any(|t| is_dynamic_arg(self.cx, *t)) {
            return self.note_dynamic_iface(m, span);
        }
        // No argument is dynamic in this one.
        let target = (iface, vec![self.cx.ty.never; args.len()], self.module, span);
        let mut known = self.cx.dyn_iface_targets.iter();
        if !known.any(|(i, a, ..)| (i, a) == (&target.0, &target.1)) {
            self.cx.dyn_iface_targets.push(target);
        }
    }

    /// The generic adapter to `iface<to>` (module docs), made on first use: over one type
    /// parameter per dynamic argument of `to`, and one per argument over the type parameters around
    /// it. `None` when `to` has no dynamic one or a slot does not convert.
    pub(super) fn dynamic_adapter(
        &mut self,
        iface: DefId,
        to: &[TyId],
        span: Span,
    ) -> Option<Adapter> {
        let (mut from, mut to) = (to.to_vec(), to.to_vec());
        let (mut n, mut dynamic) = (0, false);
        for (f, t) in from.iter_mut().zip(&mut to) {
            let boxes = is_dynamic_arg(self.cx, *t);
            dynamic |= boxes;
            if boxes || has_params(self.cx, *t) {
                *f = self.cx.ty.param(n);
                n += 1;
            }
            if !boxes {
                *t = *f;
            }
        }
        if !dynamic || !adaptable(self.cx, iface, &from, &to, &mut Mode::generic()) {
            return None;
        }
        Some(self.iface_adapter(iface, &from, &to, n, span))
    }

    /// The generic adapter to `iface<to>` and its type arguments for a value of `iface<from>`:
    /// `from`'s arguments where `to`'s are dynamic, the others the same as `to`'s.
    pub(super) fn dynamic_adapter_at(
        &mut self,
        iface: DefId,
        from: &[TyId],
        to: &[TyId],
        span: Span,
    ) -> Option<(Adapter, Vec<TyId>)> {
        if from.len() != to.len() {
            return None;
        }
        let mut args = vec![];
        for (a, b) in from.iter().zip(to) {
            match is_dynamic_arg(self.cx, *b) {
                true => args.push(*a),
                false if a == b => args.extend(has_params(self.cx, *b).then_some(*a)),
                false => return None,
            }
        }
        let a = self.dynamic_adapter(iface, to, span)?;
        Some((a, args))
    }
}

/// Make the adapter of every recorded target (module docs).
pub(crate) fn make_dynamic_iface_adapters(cx: &mut Ctx) {
    let mut done = 0;
    let at_never = match cx.dyn_iface_targets.is_empty() {
        true => vec![],
        false => cx.types_at_never(),
    };
    while done < cx.dyn_iface_targets.len() {
        velt_common::give_up::point();
        let (iface, to, module, span) = cx.dyn_iface_targets[done].clone();
        let first = !(cx.dyn_iface_targets[..done].iter()).any(|(i, ..)| *i == iface);
        done += 1;
        let env = TyEnv::new(module, &[]);
        let mut g = FnCx::new(cx, module, env, Frame::new(FnKind::Free, None));
        g.dynamic_adapter(iface, &to, span);
        // The function around it may be called at `any`, where the value's argument converts too.
        let any = to.iter().copied().find(|t| is_dynamic_arg(g.cx, *t));
        if let Some(any) = any.filter(|_| to.iter().any(|t| has_params(g.cx, *t))) {
            let open = |t: &TyId| has_params(g.cx, *t);
            let at_any: Vec<TyId> = (to.iter())
                .map(|t| if open(t) { any } else { *t })
                .collect();
            g.dynamic_adapter(iface, &at_any, span);
        }
        if first {
            g.never_adapters(iface, &at_never, span);
        }
    }
}

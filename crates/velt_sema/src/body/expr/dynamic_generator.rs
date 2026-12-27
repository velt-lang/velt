//! What a function held as `any` returns where a function type returning a generator is expected
//! (`x.g = function* () { … }` with `x: any` and `g: () => Generator<number>`, #5444): the
//! generator, passed through a generator of the wanted type (std/lang/hooks/any_generator_view.velt),
//! which converts each value. It throws what the one held throws.
//!
//! A generator held as `any` converted to a generator type (`a as AsyncGenerator<string>`, alone or
//! inside an object type, #5864) goes the same way when its own type is another.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// In the closure calling a function held as `any` (`dynamic_as_fn`): its result `h`, an
    /// `any`, as the generator type `exp`. `Err(h)` for another conversion.
    pub(super) fn dynamic_generator(
        &mut self,
        h: hir::Expr,
        exp: hir::TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Adt(d, _) = *self.cx.ty.kind(exp) else {
            return Err(h);
        };
        if !self.dyn_fn.forwarding || !self.cx.is_generator_class(d) {
            return Err(h);
        }
        // Its `next()` is called on the program's behalf (`throws::any_calls::generator_throws`).
        self.cx.method_facts.any_iterated = true;
        self.generator_from_any(h, exp)
    }

    /// The `any` `h`, holding a generator, as the generator type `exp` through a generator of that
    /// type (module docs). `Err(h)` for a type whose `next()` takes values.
    pub(super) fn generator_from_any(
        &mut self,
        h: hir::Expr,
        exp: hir::TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let never = self.cx.ty.never;
        let (d, args) = match self.cx.ty.kind(exp).clone() {
            TyKind::Adt(d, args) if self.cx.is_generator_class(d) && args.len() >= 2 => (d, args),
            _ => return Err(h),
        };
        if args[2..].iter().any(|n| *n != never) {
            return Err(h);
        }
        let hook = match Some(d) == self.cx.async_generator_class() {
            true => ix::any_async_generator,
            false => ix::any_generator,
        };
        let span = h.span;
        let Some(f) = self.cx.hook_fn(&HOOKS[hook], span) else {
            return Err(h);
        };
        self.cx.fn_views.generators = true;
        let call = H::Call {
            callee: hir::Callee::Def(f, vec![args[0]]),
            args: vec![self.share_if_place(h)],
        };
        Ok(self.mk(call, exp, span))
    }

    /// A dynamic value is converted to `exp` ([`Ctx::note_generators_of`]).
    pub(super) fn note_generator_views(&mut self, exp: hir::TyId, span: Span) {
        // What a function held as `any` returns is no cast ([`Self::dynamic_generator`]).
        if self.cx.scopes[self.module].is_std || self.dyn_fn.forwarding {
            return;
        }
        let at = (self.module, span);
        (self.cx).note_generators_of(exp, self.cx.cast_range, self.body_def, at);
    }
}

impl Ctx<'_> {
    /// A dynamic value is converted to `exp`, in the type of an assertion written at `cast`, in
    /// the body of `body`: the generators it may hold are values of the generator types there
    /// (#5864). Each such type gets a conversion function (`dynamic_fn_views.rs`), and one
    /// written without an error type takes `any`'s errors.
    pub(crate) fn note_generators_of(
        &mut self,
        exp: hir::TyId,
        cast: Option<Span>,
        body: Option<hir::DefId>,
        (module, span): (usize, Span),
    ) {
        let gens = self.generators_in(exp);
        if gens.is_empty() {
            return;
        }
        // Their `next()` is called on the program's behalf.
        self.method_facts.any_iterated = true;
        self.any_generator_casts = true;
        self.seed_any_generators(exp, &gens, cast);
        let own = self.ty.core(exp).unwrap_or(exp);
        let mut held = false;
        for g in gens {
            // In a member of an object type, one whose errors are taken: no object held as `any`
            // has that type, so it is built from the members of the one held, which lowering reads
            // by name (velt_vir `any_object_fill.rs`).
            if g != own && self.generator_takes_errors(g) {
                self.note_dyn_members(body);
                held = true;
            }
            self.note_fn_views_in(g, module, span);
        }
        if held {
            for t in self.objects_in(exp) {
                let holders = &mut self.object_impls.views.generator_holders;
                if !holders.contains(&t) {
                    holders.push(t);
                }
            }
        }
    }
}

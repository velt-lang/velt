//! A generic call whose result is a bare type parameter `T`, expected as `R | undefined`
//! (`v = make(() => "made")` where `v` holds a `Map.get` result): as in TS, `T` is what the
//! arrow argument gives, `R`, so the call is an `R` and the assignment narrows `v` (#4966). The
//! expected result only hints at `T`; taken as it is, it made the arrow's result `R | undefined`.
//! An arrow whose result is that `T`, still unknown, is tried with `T = R`. It keeps `R` when
//! that check reports nothing of its own, else the expected `R | undefined` as before
//! (`make(() => m.get(k))`).
//!
//! A result `T | undefined` expected as `R | null | undefined` hints at `T = R` too, and an arrow may
//! give a `null` all the same (`show(match({ arm: () => here() }))`, where `here` gives one): then `T`
//! is `R | null`, as TypeScript has it from the arrow alone.

use velt_common::Span;
use velt_syntax::ast;

use super::args::{as_arrow, Callable};
use super::trial_memo::NamedLocal;
use crate::body::recheck::Mark;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

/// What is known of a callee's type parameters.
type Slots = Vec<Option<TyId>>;

/// One check of a call whose arrows may have to give nothing too: what is known of its type parameters,
/// what the context says of them and the wider of it, its parameters' types (an overload has others),
/// and the locals its arguments name.
pub(crate) type WiderCall = ([Slots; 3], Vec<TyId>, Vec<NamedLocal>);

impl FnCx<'_, '_> {
    /// `T` and `R` of a call to `c` expected as `exp`: its result is the bare type parameter
    /// `T`, and `exp` is an `R | undefined` (or `R | null`).
    pub(super) fn ret_core(&self, c: &Callable, exp: Option<TyId>) -> Option<(usize, TyId)> {
        let TyKind::Param(k) = *self.cx.ty.kind(c.ret) else {
            return None;
        };
        let core = self.cx.ty.core(exp?)?;
        Some((k as usize, core))
    }

    /// For arrow `arg` passed for a parameter of type `p_ty` returning `T` (`ret_core`), still
    /// unknown: `known[T]` is `R` when the arrow checks with that result.
    pub(super) fn arrow_result_core(
        &mut self,
        (arg, p_ty, owned): (&ast::Expr, TyId, bool),
        ret_core: Option<(usize, TyId)>,
        slots: &[Option<TyId>],
        known: &mut [Option<TyId>],
    ) {
        let Some((k, core)) = ret_core else {
            return;
        };
        let (Some(a), Some(None)) = (as_arrow(arg), slots.get(k)) else {
            return;
        };
        let TyKind::FnPtr { ret, .. } = self.cx.ty.kind(p_ty) else {
            return;
        };
        if !matches!(self.cx.ty.kind(*ret), TyKind::Param(j) if *j as usize == k) {
            return;
        }
        let mut tried = known.to_vec();
        tried[k] = Some(core);
        let expected = self.cx.subst_known(p_ty, &tried);
        if !matches!(self.cx.ty.kind(expected), TyKind::FnPtr { .. }) {
            return;
        }
        if self
            .trial_with(|s| s.closure(a, Some(expected), owned).ty)
            .is_some()
        {
            known[k] = Some(core);
        }
    }

    /// The slots of an awaited call to `c` whose type is another in the `whole` promise that is expected
    /// than in `context`, which leaves out that its value may be nothing.
    pub(super) fn awaited_wider(
        &mut self,
        c: &Callable,
        (_, whole): (Span, TyId),
        slots: &[Option<TyId>],
        context: &[Option<TyId>],
    ) -> Vec<(u32, TyId)> {
        let whole = self.cx.ty.without_error_types(whole);
        let mut met = slots.to_vec();
        let noted = self.cx.match_context(c.ret, whole, &mut met);
        let differ = (0u32..).zip(met.iter().zip(context));
        let differ = differ.filter_map(|(k, (m, c))| m.filter(|_| m != c).map(|m| (k, m)));
        differ.chain(noted).collect()
    }

    /// The arguments of a call, checked by `check` with the slots `context` gives; where that reports an
    /// error and an arrow among them may have to give nothing too, with the types of `wider` in their
    /// place, when only that fits. `context` is then the one used. (A call is remembered only when its
    /// first check failed, so that one in an arm isn't tried in every check of those around it.)
    pub(super) fn args_giving_nothing(
        &mut self,
        (c, args): (&Callable, &[ast::Expr]),
        span: Span,
        (wider, slots, context): (&[(u32, TyId)], &mut Slots, &mut Slots),
        check: impl Fn(&mut Self, &mut Slots, &mut Slots) -> Vec<hir::Expr>,
    ) -> Vec<hir::Expr> {
        let Some(whole) = self.wider_context((c, args), wider, slots, context) else {
            return check(self, slots, context);
        };
        let (given, narrow) = (slots.clone(), context.clone());
        let this = |s: &mut Self| -> WiderCall {
            let named = args.iter().flat_map(|a| s.named_local_types(a));
            let known = [given.clone(), narrow.clone(), whole.clone()];
            (
                known,
                c.params.iter().map(|p| p.ty).collect(),
                named.collect(),
            )
        };
        if self.wider_calls.contains_key(&span) {
            let this = this(self);
            let before = self.wider_calls[&span].iter().find(|(k, _)| *k == this);
            if let Some(&(_, wide)) = before {
                if wide {
                    *context = whole;
                }
                return check(self, slots, context);
            }
        }
        let (mark, temps) = (Mark::here(self.cx), self.call_temps.len());
        let hint = self.immediate_hint;
        for by in [&narrow, &whole] {
            context.clone_from(by);
            let frames = self.trial_frames();
            let checked = check(self, slots, context);
            let fits = !mark.own_errors(self.cx);
            if fits && *by == narrow {
                return checked;
            }
            if fits {
                let this = this(self);
                (self.wider_calls.entry(span).or_default()).push((this, true));
                return checked;
            }
            mark.rollback_keeping_bodies(self.cx);
            self.call_temps.truncate(temps);
            self.restore_trial_frames(frames);
            self.immediate_hint = hint;
            slots.clone_from(&given);
            self.wrapper_calls.retain(|k, _| k.0 != span);
        }
        let this = this(self);
        (self.wider_calls.entry(span).or_default()).push((this, false));
        *context = narrow;
        check(self, slots, context)
    }

    /// `context` with the types of `wider` for the slots that are still unknown and that an argument with
    /// an arrow names; `None` where there is none.
    fn wider_context(
        &self,
        (c, args): (&Callable, &[ast::Expr]),
        wider: &[(u32, TyId)],
        slots: &[Option<TyId>],
        context: &[Option<TyId>],
    ) -> Option<Slots> {
        if wider.is_empty() {
            return None;
        }
        let mut named = vec![];
        for (_, p) in args.iter().zip(&c.params).filter(|(a, _)| holds_arrow(a)) {
            crate::types::collect_params(&self.cx.ty, p.ty, &mut named);
        }
        let (mut any, mut whole) = (false, context.to_vec());
        for &(k, t) in wider.iter().filter(|(k, _)| named.contains(k)) {
            let at = k as usize;
            if slots[at].is_none() && context[at].is_some_and(|narrow| narrow != t) {
                whole[at] = Some(t);
                any = true;
            }
        }
        any.then_some(whole)
    }
}

/// Is `e` an arrow, or a literal with one in it?
fn holds_arrow(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Arrow { .. } => true,
        ast::ExprKind::Paren(x) => holds_arrow(x),
        ast::ExprKind::Object(_) | ast::ExprKind::Array(_) => true,
        _ => false,
    }
}

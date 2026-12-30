//! The element of a `for…of` over a shared array (for_of_shared.rs) converted from `any` to an
//! object type that keeps extra keys (extra_keys.rs), where that is all the body does with it:
//! `for (const s of xs) { const p: P = s; … }`. The loop holds a reference of its own to the
//! element, and the object made keeps one to its source, so the loop's becomes the object's
//! instead of a second one being counted and the first released.

use velt_sema::hir::{self, Callee, ExprKind as E, Intrinsic, LocalId, PatKind, StmtKind, TyId};

use super::module_state::walk_block_all;
use super::FnLower;
use crate::vir::{Operand, Place};

/// The element a loop's body may take ([`FnLower::takes_element`]).
pub(super) struct Element {
    /// The loop's variable.
    var: LocalId,
    /// The loop's own reference, a pending temporary of the body's scope.
    held: Place,
}

/// The variable whose share `a`, the operand of a conversion, is.
fn shared_local(a: &hir::Expr) -> Option<LocalId> {
    let E::Call {
        callee: Callee::Intrinsic(Intrinsic::Share),
        args,
    } = &a.kind
    else {
        return None;
    };
    match args[..] {
        [hir::Expr {
            kind: E::Local(l, _),
            ..
        }] => Some(l),
        _ => None,
    }
}

/// Is a share of `var` converted from `any` by the whole initializer of a `let` standing in
/// `body` itself (run once for each element, whatever the statements before it do), and `var`
/// used nowhere else there? A closure may use it unseen.
fn only_converted(var: LocalId, body: &hir::Block) -> bool {
    let converts = body.stmts.iter().any(|s| {
        let init = match &s.kind {
            StmtKind::Let {
                init: Some(init), ..
            } => init,
            StmtKind::LetPat { init, .. } => init,
            _ => return false,
        };
        matches!(&init.kind, E::Call { callee: Callee::Intrinsic(Intrinsic::AnyTo), args }
            if args.first().and_then(shared_local) == Some(var))
    });
    if !converts {
        return false;
    }
    let (mut uses, mut closures) = (0, false);
    walk_block_all(body, &mut |e| match &e.kind {
        E::Local(l, _) if *l == var => uses += 1,
        E::Closure(_) => closures = true,
        _ => {}
    });
    uses == 1 && !closures
}

impl FnLower<'_, '_> {
    /// Entering `body` with its element bound by `binding`, the loop's reference to it at `held`:
    /// what its conversion may take, for [`Self::take_element`].
    pub(super) fn takes_element(
        &mut self,
        binding: &hir::Pat,
        held: &Place,
        body: &hir::Block,
    ) -> Option<Element> {
        // Most programs have no type whose objects keep extra keys.
        if self.cx.hir.extra_keys().is_empty() {
            return None;
        }
        let PatKind::Binding(var, _) = binding.kind else {
            return None;
        };
        // One in an initializer outside every body is declared only when it is bound.
        if self.init_local(var) || self.info[var.0 as usize].cell || !only_converted(var, body) {
            return None;
        }
        Some(Element {
            var,
            held: held.clone(),
        })
    }

    /// The operand `a` of a conversion from `any` to `ty`, when it is a share of the element of
    /// the loop around it that the loop gives up here (module docs).
    pub(super) fn take_element(&mut self, a: &hir::Expr, ty: TyId) -> Option<Operand> {
        let var = shared_local(a)?;
        if self.element.as_ref()?.var != var {
            return None;
        }
        self.cx.extras_slot(ty)?;
        let held = self.element.take()?.held;
        self.take_temp(&held).then_some(Operand::Copy(held))
    }
}

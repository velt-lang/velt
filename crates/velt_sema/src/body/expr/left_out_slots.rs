//! The slots an object literal argument of a generic call offers nothing (#5215, #5216): one no
//! field of its type names, one only the parameters an annotated arrow member leaves out of its
//! field's function type or of an interface method name. [`FnCx::fix_for_context_sensitive`]
//! fixes them (`open_slots`), and `arg_order` checks such a literal after the arguments that may
//! give them (`unoffered_slots`).

use velt_syntax::ast;

use super::args::Callable;
use super::arrow_defaults::OpenSlots;
use super::method_value::strip_parens;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The slots of `pty` that the object literal `arg` offers nothing (`open_slots`): one no
    /// field of its type names (`Pair<A, B>` with no `B` field), one only the parameters an
    /// annotated arrow field leaves out name. `arg_order` checks such a literal after the
    /// arguments that may give them (#5215).
    pub(super) fn unoffered_slots(&mut self, c: &Callable, arg: &ast::Expr, pty: TyId) -> Vec<u32> {
        if !matches!(strip_parens(arg).kind, ast::ExprKind::Object(_)) {
            return vec![];
        }
        let mut known = vec![None; c.slot_names.len()];
        let mut open = OpenSlots::default();
        let before = self.cx.diags.len();
        self.open_slots(arg, pty, &mut known, &mut open);
        self.cx.diags.truncate(before);
        open.fix
    }

    /// The slots only the parameters that arrow or generator members of `props` leave out of the
    /// methods of interface `core` name (not those of the parameters they declare or of the result).
    pub(super) fn left_out_method_slots(
        &mut self,
        core: TyId,
        props: &[ast::ObjectProp],
        open: &mut OpenSlots,
    ) {
        let TyKind::Dyn(d, args) = self.cx.ty.kind(core).clone() else {
            return;
        };
        if self.cx.dynamic(core).is_some() {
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
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            let Some(taken) = params_taken(value) else {
                continue;
            };
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            if taken >= ps.len() {
                continue;
            }
            let mut kept = vec![];
            for t in ps[..taken].iter().chain([ret]) {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut kept);
            }
            let mut left = vec![];
            for t in &ps[taken..] {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut left);
            }
            open.fix
                .extend(left.into_iter().filter(|s| !kept.contains(s)));
        }
    }

    /// Is `value` an arrow or a generator function expression (without a rest parameter) that
    /// declares fewer parameters than the function type of `core`'s field `key`?
    pub(super) fn leaves_out(&mut self, core: TyId, key: &ast::Ident, value: &ast::Expr) -> bool {
        let Some(taken) = params_taken(value) else {
            return false;
        };
        let Some((_, t)) = self.field_of(core, &key.name) else {
            return false;
        };
        let t = self.arrow_type(t);
        match self.cx.ty.kind(t) {
            TyKind::FnPtr {
                params: ptys, rest, ..
            } => !rest && taken < ptys.len(),
            _ => false,
        }
    }

    /// The slots only the parameters that generator function expression `arg` leaves out of
    /// function type `core` name.
    pub(super) fn generator_open_slots(
        &mut self,
        arg: &ast::Expr,
        core: TyId,
        open: &mut OpenSlots,
    ) {
        let (Some(n), TyKind::FnPtr { params, ret, .. }) =
            (params_taken(arg), self.cx.ty.kind(core).clone())
        else {
            return;
        };
        let (mut kept, mut left) = (vec![], vec![]);
        for t in params.iter().take(n).chain([&ret]) {
            crate::types::collect_params(&self.cx.ty, *t, &mut kept);
        }
        for t in params.iter().skip(n) {
            crate::types::collect_params(&self.cx.ty, *t, &mut left);
        }
        open.fix
            .extend(left.into_iter().filter(|s| !kept.contains(s)));
    }

    /// What an arrow is where `t` is expected: the one function type of a union (`string | ((p: P)
    /// => string)`), else `t` without its nothing.
    pub(super) fn arrow_type(&mut self, t: TyId) -> TyId {
        let core = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(core).unwrap_or_default();
        let is_fn = |m: &TyId| matches!(self.cx.ty.kind(*m), TyKind::FnPtr { .. });
        let mut fns = members.into_iter().filter(is_fn);
        match (fns.next(), fns.next()) {
            (Some(f), None) => f,
            _ => core,
        }
    }
}

/// How many parameters the arrow or generator function expression `e` declares; `None` for one
/// with a rest parameter, and for any other expression.
pub(super) fn params_taken(e: &ast::Expr) -> Option<usize> {
    match &strip_parens(e).kind {
        ast::ExprKind::Arrow { params, .. } => {
            (!params.iter().any(|p| p.rest)).then_some(params.len())
        }
        ast::ExprKind::Function(d) if d.sig.is_generator => {
            let own = (d.sig.params.iter()).filter(|p| !ast::is_method_this(&p.name));
            (!d.sig.params.iter().any(|p| p.rest)).then_some(own.count())
        }
        _ => None,
    }
}

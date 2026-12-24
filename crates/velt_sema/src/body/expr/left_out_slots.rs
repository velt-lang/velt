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

    /// The slots only the parameters that the functions of `props` leave out of the methods of
    /// interface `core` name (not those of the parameters they declare or of the result).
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
            let Some((key, takes)) = self.member_takes(prop) else {
                continue;
            };
            let Some((_, ps, ret)) = methods.iter().find(|(n, ..)| *n == key.name) else {
                continue;
            };
            if takes >= ps.len() {
                continue;
            }
            let mut kept = vec![];
            for t in ps[..takes].iter().chain([ret]) {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut kept);
            }
            let mut left = vec![];
            for t in &ps[takes..] {
                let t = self.cx.subst(*t, &args);
                crate::types::collect_params(&self.cx.ty, t, &mut left);
            }
            open.fix
                .extend(left.into_iter().filter(|s| !kept.contains(s)));
        }
    }

    /// The name of the function that `prop` gives a member (an arrow, or a function named there or
    /// by a shorthand), and how many parameters it declares. `None` for one with a rest parameter
    /// and for any other value.
    fn member_takes<'e>(&mut self, prop: &'e ast::ObjectProp) -> Option<(&'e ast::Ident, usize)> {
        let (key, value) = match prop {
            ast::ObjectProp::KeyValue(key, value) => (key, strip_parens(value)),
            ast::ObjectProp::Shorthand(name) => {
                return Some((
                    name,
                    self.takes_of_named(&super::object_arg_infer::named(name))?,
                ))
            }
            _ => return None,
        };
        let takes = match &value.kind {
            ast::ExprKind::Arrow { params, .. } if !params.iter().any(|p| p.rest) => params.len(),
            ast::ExprKind::Ident(_) => self.takes_of_named(value)?,
            _ => return None,
        };
        Some((key, takes))
    }

    /// Is `value` an arrow (without a rest parameter) that declares fewer parameters than the
    /// function type of `core`'s field `key`?
    pub(super) fn leaves_out(&mut self, core: TyId, key: &ast::Ident, value: &ast::Expr) -> bool {
        let ast::ExprKind::Arrow { params, .. } = &strip_parens(value).kind else {
            return false;
        };
        if params.iter().any(|p| p.rest) {
            return false;
        }
        let Some((_, t)) = self.field_of(core, &key.name) else {
            return false;
        };
        let t = self.arrow_type(t);
        match self.cx.ty.kind(t) {
            TyKind::FnPtr {
                params: ptys, rest, ..
            } => !rest && params.len() < ptys.len(),
            _ => false,
        }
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

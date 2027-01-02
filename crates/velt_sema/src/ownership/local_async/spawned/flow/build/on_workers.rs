//! The tasks a body starts on workers it installed.

use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, LocalId};
use crate::ownership::local_async::changes::in_library;

use super::super::super::{unshared, Whose};
use super::super::place;
use super::Build;

impl Build<'_, '_> {
    /// The install and the task's closure of a call of `Installed.spawnOn`.
    pub(super) fn on_workers(
        &self,
        callee: &Callee,
        args: &[Expr],
    ) -> Option<(LocalId, (DefId, Option<LocalId>))> {
        let Callee::Def(d, _) = callee else {
            return None;
        };
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let own = f.self_ty.is_some() && in_library(self.cx, *d);
        if !own || !f.name.contains("spawnOn") {
            return None;
        }
        let Some((Whose::Local(l), fields)) = place(self.cx, args.first()?) else {
            return None;
        };
        let task = args[1..].iter().find_map(|a| match unshared(a).kind {
            E::Closure(k) => Some((k, None)),
            E::Local(x, _) => self.flow.closures.get(&x).map(|k| (*k, Some(x))),
            _ => None,
        });
        task.filter(|_| fields.is_empty()).map(|k| (l, k))
    }
}

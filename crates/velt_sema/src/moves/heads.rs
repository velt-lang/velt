//! The variables of the heads of `for (let …)` loops.

use super::Vars;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, LocalId, Pat, PatKind, Stmt, StmtKind};

/// The `for (let …)` variables of each function ([`super::Outcome::per_iteration`]): JS copies every
/// variable the head declares into each iteration, whether the update assigns it or not. A
/// `for` loop with a `let` head is a block of the `let`s and a `while` with the update as its
/// step, both spanning the whole loop (`crate::body::loops`); a block written as such ends
/// with its closing brace, so it never spans the same code as the `while` it holds.
///
/// The second set has the names a pattern in the head binds (`let [i, j] = …`) too.
pub(super) fn per_iteration(cx: &mut Ctx) -> (Vars, Vars) {
    use crate::visit_ref::Visit;
    struct ForHeads(Vec<LocalId>, Vec<LocalId>);
    impl Visit for ForHeads {
        fn stmt(&mut self, s: &Stmt) {
            let StmtKind::Block(b) = &s.kind else {
                return;
            };
            let Some((last, head)) = b.stmts.split_last() else {
                return;
            };
            if !matches!(last.kind, StmtKind::While { .. }) || last.span != b.span {
                return;
            }
            for s in head {
                match &s.kind {
                    StmtKind::Let { local, .. } => self.0.push(*local),
                    StmtKind::LetPat { pat, .. } => bound_names(pat, &mut self.1),
                    _ => {}
                }
            }
        }
    }
    let (mut out, mut all) = (Vars::default(), Vars::default());
    for i in cx.unit_defs() {
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let mut heads = ForHeads(vec![], vec![]);
        crate::visit_ref::block(&f.body.block, &mut heads);
        let of = |l: LocalId| (DefId(i as u32), l);
        all.extend(heads.0.iter().chain(&heads.1).map(|l| of(*l)));
        out.extend(heads.0.into_iter().map(of));
    }
    (out, all)
}

/// The variables pattern `p` binds.
fn bound_names(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|x| bound_names(x, out));
            out.extend(*rest);
        }
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|x| bound_names(x, out))
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| bound_names(x, out)),
        PatKind::Some(x) => bound_names(x, out),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
    }
}

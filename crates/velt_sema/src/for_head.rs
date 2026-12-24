//! The head of a `for (let …)` loop: a block of its `let`s and a `while` with the update as its
//! step, both spanning the whole loop (`crate::body::loops`). A block written as such ends with
//! its closing brace, so it never spans the same code as the `while` it holds.
//!
//! JavaScript gives each iteration variables of its own: when the body ends, before the update,
//! their values are copied into new ones, and once before the first iteration.

use velt_common::Span;

use crate::hir::{Block, ExprKind, LocalId, Pat, PatKind, StmtKind};

/// What the head of a `for (let …)` loop declares.
pub struct ForHead {
    /// The span of the loop, which its `while` has too.
    pub span: Span,
    pub lets: Vec<LocalId>,
    /// Do all of them start with a literal (so no closure made in the head keeps one)?
    pub literals: bool,
}

/// The head of block `b`, when it is a `for (let …)` loop.
pub fn for_head(b: &Block) -> Option<ForHead> {
    let (last, head) = b.stmts.split_last()?;
    if !matches!(last.kind, StmtKind::While { .. }) || last.span != b.span {
        return None;
    }
    let (mut lets, mut literals) = (vec![], true);
    for s in head {
        match &s.kind {
            StmtKind::Let { local, init } => {
                lets.push(*local);
                literals &= (init.as_ref()).is_none_or(|e| matches!(e.kind, ExprKind::Lit(_)));
            }
            StmtKind::LetPat { pat, .. } => {
                bindings(pat, &mut lets);
                literals = false;
            }
            _ => literals = false,
        }
    }
    Some(ForHead {
        span: b.span,
        lets,
        literals,
    })
}

/// The variables pattern `p` binds.
fn bindings(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|x| bindings(x, out));
            out.extend(*rest);
        }
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|x| bindings(x, out))
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| bindings(x, out)),
        PatKind::Some(x) => bindings(x, out),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
    }
}

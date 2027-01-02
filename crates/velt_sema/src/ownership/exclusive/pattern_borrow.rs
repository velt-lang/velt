//! The names a destructuring declaration binds by reference (`const { name, rows: [row] } = g`)
//! each hold the value they were given, whatever changes `g` afterwards, as in JavaScript. A name
//! whose part of `g` the rest of its block may change (`g.name = …`, `g.rows.shift()`, a call that
//! may do either: the check of a by-reference `const`, `super::let_borrow`) is marked
//! `UseMode::BorrowMut`: lowering gives it a share of its own. The others stay plain references.

use velt_common::Diagnostic;

use crate::hir::{
    Callee, Expr, ExprKind as E, Intrinsic, Lit, LocalDef, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, UseMode,
};

use super::let_borrow::check_let;
use super::uses::Collector;

/// Mark the names of pattern declaration `s` that `rest` and `value`, the rest of its block,
/// may leave without their value. A changed one that cannot be shared (`shared`, per local) is
/// reported.
pub(super) fn mark_changed(
    col: &Collector,
    locals: &[LocalDef],
    shared: &[bool],
    s: &mut Stmt,
    rest: &mut [Stmt],
    mut value: Option<&mut Expr>,
    out: &mut Vec<Diagnostic>,
) {
    let span = s.span;
    let S::LetPat { pat, init } = &mut s.kind else {
        return;
    };
    // Given away in part (`share(g)`: another name of the pattern is moved), it is still `g`.
    let from = match &init.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => &args[0],
        _ => &*init,
    };
    if matches!(pat.kind, PatKind::Binding(..)) || col.place_of(from).is_none() {
        return;
    }
    let mut names = vec![];
    parts(pat, from, &mut names);
    let mut changed = vec![];
    for (name, part) in names {
        // Checked as `const name = <part>`.
        let mut alone = Stmt {
            kind: S::LetPat {
                pat: Box::new(Pat {
                    ty: part.ty,
                    span: part.span,
                    kind: PatKind::Binding(name, UseMode::Borrow),
                }),
                init: Box::new(part),
            },
            span,
        };
        let Some((d, _)) = check_let(col, locals, &mut alone, rest, value.as_deref_mut()) else {
            continue;
        };
        match shared[name.0 as usize] {
            true => changed.push(name),
            false => out.push(d),
        }
    }
    if !changed.is_empty() {
        own(pat, &changed);
    }
}

/// The names `pat` binds by reference, each with its part of `base` as a place.
fn parts(pat: &Pat, base: &Expr, out: &mut Vec<(LocalId, Expr)>) {
    let part = |p: &Pat, kind: E| Expr {
        kind,
        ty: p.ty,
        span: p.span,
    };
    let field = |p: &Pat, index: u32| {
        let base = Box::new(base.clone());
        let mode = UseMode::Borrow;
        part(p, E::Field { base, index, mode })
    };
    if !binds_by_ref(pat) {
        return;
    }
    match &pat.kind {
        PatKind::Binding(l, _) => out.push((*l, base.clone())),
        PatKind::Adt { fields } => {
            for (i, p) in fields {
                parts(p, &field(p, *i), out);
            }
        }
        PatKind::Tuple(ps) => {
            for (i, p) in ps.iter().enumerate() {
                parts(p, &field(p, i as u32), out);
            }
        }
        PatKind::Array { elems, .. } => {
            for (i, p) in elems.iter().enumerate() {
                let index = Box::new(part(p, E::Lit(Lit::Int(velt_common::U128::new(i as u128)))));
                let base = Box::new(base.clone());
                let mode = UseMode::Borrow;
                parts(p, &part(p, E::Index { base, index, mode }), out);
            }
        }
        PatKind::Some(p) => {
            let base = Box::new(base.clone());
            parts(p, &part(p, E::UnwrapSome(base, UseMode::Borrow)), out);
        }
        // The payload lives in the value itself.
        PatKind::Variant { args: ps, .. } => ps.iter().for_each(|p| parts(p, base, out)),
        _ => {}
    }
}

/// Does `pat` bind a name by reference?
fn binds_by_ref(pat: &Pat) -> bool {
    match &pat.kind {
        PatKind::Binding(_, mode) => *mode == UseMode::Borrow,
        PatKind::Adt { fields } => fields.iter().any(|(_, p)| binds_by_ref(p)),
        PatKind::Array { elems: ps, .. }
        | PatKind::Tuple(ps)
        | PatKind::Variant { args: ps, .. } => ps.iter().any(binds_by_ref),
        PatKind::Some(p) => binds_by_ref(p),
        _ => false,
    }
}

/// Mark the names `changed` of `pat`.
fn own(pat: &mut Pat, changed: &[LocalId]) {
    match &mut pat.kind {
        PatKind::Binding(l, mode) if changed.contains(l) => *mode = UseMode::BorrowMut,
        PatKind::Adt { fields } => fields.iter_mut().for_each(|(_, p)| own(p, changed)),
        PatKind::Array { elems: ps, .. }
        | PatKind::Tuple(ps)
        | PatKind::Variant { args: ps, .. } => ps.iter_mut().for_each(|p| own(p, changed)),
        PatKind::Some(p) => own(p, changed),
        _ => {}
    }
}

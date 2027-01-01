//! Constants that are closure groups of their own: an arrow function that uses itself as a value (`const tick
//! = () => { setTimeout(tick, 10); }`). Capturing itself, it would hold its own environment, and never be
//! freed.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E, StmtKind as S};

use super::scan::{reads_of, returns_value, Scan};
use super::ClosureGroup;

/// Is `v` a constant that is a function naming itself? Maybe.
pub(crate) fn names_itself(v: &ast::VarDecl) -> bool {
    let (ast::PatternKind::Ident(name), Some(e)) = (&v.pattern.kind, &v.init) else {
        return false;
    };
    matches!(e.kind, E::Arrow { .. }) && velt_syntax::scope::expr_uses(e, &name.name)
}

/// The group of `v`, statement `at` of a block whose variables are `declared` at the statements given, where
/// it is a constant that is an arrow function using itself as a value, and may be one (module docs).
/// `locals`: the variables of the functions around it.
///
/// Not one that captures nothing else: it has no environment, by which a function is told from another. Nor
/// one whose type is found from its body, or is written of the constant, which a member's isn't read from.
pub(super) fn own_group(
    (v, at): (&ast::VarDecl, usize),
    declared: &FxHashMap<String, usize>,
    locals: &FxHashSet<String>,
) -> Option<ClosureGroup> {
    if v.kind != ast::VarKind::Const || v.ty.is_some() || !names_itself(v) {
        return None;
    }
    let (ast::PatternKind::Ident(name), Some(e)) = (&v.pattern.kind, &v.init) else {
        return None;
    };
    let E::Arrow {
        type_params,
        params,
        ret,
        body,
        ..
    } = &e.kind
    else {
        return None;
    };
    let typed = match body {
        ast::ArrowBody::Block(b) => ret.is_some() || !returns_value(b),
        ast::ArrowBody::Expr(_) => ret.is_some(),
    };
    if v.pattern.span != name.span
        || !type_params.is_empty()
        || !typed
        || params.iter().any(|p| p.ty.is_none())
    {
        return None;
    }
    let sc = reads_of(e);
    if sc.this || !sc.held.contains(&name.name) {
        return None;
    }
    let mut captures: Vec<String> = (sc.refs.iter())
        .filter(|n| **n != name.name && locals.contains(*n) && velt_syntax::scope::expr_uses(e, n))
        .cloned()
        .collect();
    // One declared further on in the block is there only once it is called.
    if captures.is_empty()
        || captures
            .iter()
            .any(|n| declared.get(n).is_some_and(|&j| j >= at))
    {
        return None;
    }
    captures.sort();
    Some(ClosureGroup {
        names: vec![name.name.clone()],
        name_spans: vec![v.pattern.span],
        arrow_spans: vec![e.span],
        captures,
        arrows: vec![],
    })
}

/// The statements that declare each variable of a block.
pub(super) fn declared_at(stmts: &[ast::Stmt]) -> FxHashMap<String, usize> {
    let mut declared: FxHashMap<String, usize> = FxHashMap::default();
    for (j, s) in stmts.iter().enumerate() {
        if let S::Var(v) = &s.kind {
            let mut sc = Scan::default();
            sc.pattern(&v.pattern);
            for b in sc.binds {
                declared.entry(b).or_insert(j);
            }
        }
    }
    declared
}

//! Declarations a block holds as values (`return inner`, `[a, b]`, `set.add(h)`): in JS each
//! evaluation of a declaration is a new function object, so one held where the program can see
//! its identity becomes a closure constant, which is one value per evaluation (#1582, #4367).
//! The nested functions using it become closure constants too, as they capture it; functions
//! calling each other then form a recursive closure group.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast;

use super::graph::sccs;
use super::scan::body_holds;
use super::{group_misfit, Cand};

/// Mark in `conv` the candidates to convert: those already marked, the held ones (`held`), and
/// the ones using a marked one. A held one stays a declaration when converting it would make a
/// recursive group that doesn't fit (`group_misfit`), would convert a decorated one or one with
/// a parameter initializer, or one that a nested function staying a declaration (a generic one,
/// an overloaded one, one using `this`) uses (`pinned`: the names those use), as it couldn't see
/// a closure constant: those are reported as not supported where they capture a local, and a
/// held declaration that captures nothing compiles as before.
pub(super) fn mark(
    stmts: &[ast::Stmt],
    cands: &[Cand],
    held: &FxHashSet<String>,
    pinned: &FxHashSet<String>,
    conv: &mut Vec<bool>,
) {
    spread(cands, conv);
    for (i, c) in cands.iter().enumerate() {
        if conv[i] || !held.contains(&c.name.name) {
            continue;
        }
        let mut trial = conv.clone();
        trial[i] = true;
        spread(cands, &mut trial);
        let used_by_kept =
            (0..cands.len()).any(|a| trial[a] && !conv[a] && pinned.contains(&cands[a].name.name));
        if !used_by_kept && fits(stmts, cands, conv, &trial) {
            *conv = trial;
        }
    }
}

/// Mark the candidates using a marked one, until none is left.
fn spread(cands: &[Cand], conv: &mut [bool]) {
    loop {
        let names: FxHashSet<&str> = (cands.iter().zip(&*conv))
            .filter(|(_, &v)| v)
            .map(|(c, _)| c.name.name.as_str())
            .collect();
        let mut changed = false;
        for (i, c) in cands.iter().enumerate() {
            if !conv[i] && c.free.iter().any(|n| names.contains(n.as_str())) {
                conv[i] = true;
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

/// Do the candidates `trial` adds to `before` convert without a new error or a lost default:
/// none decorated, none with a parameter initializer (`Cand::inits`: a closure constant drops
/// them), and every recursive group holding one of them fits.
fn fits(stmts: &[ast::Stmt], cands: &[Cand], before: &[bool], trial: &[bool]) -> bool {
    let added = |a: usize| trial[a] && !before[a];
    if (0..cands.len()).any(|a| added(a) && (cands[a].decorated.is_some() || cands[a].inits)) {
        return false;
    }
    let idx: Vec<usize> = (0..cands.len()).filter(|&a| trial[a]).collect();
    let edges: FxHashMap<usize, Vec<usize>> = (idx.iter())
        .map(|&a| {
            let uses = (idx.iter().copied())
                .filter(|&b| cands[a].free.contains(&cands[b].name.name))
                .collect();
            (a, uses)
        })
        .collect();
    // A group whose member reads itself or another member as a value stays as it was
    // (`scan::body_holds`): that read would be a new value, not the one called.
    // One function reading itself is no group: a closure constant using itself (`self_held`).
    sccs(&idx, &edges).iter().all(|g| {
        let cyclic = g.len() > 1 || edges[&g[0]].contains(&g[0]);
        let names: Vec<&str> = g.iter().map(|&a| cands[a].name.name.as_str()).collect();
        !cyclic
            || self_held(stmts, cands, g)
            || !g.iter().any(|&a| added(a))
            || g.iter().all(|&a| {
                group_misfit(stmts, &cands[a]).is_none() && !body_holds(&stmts[cands[a].at], &names)
            })
    })
}

/// Is `g` one function that reads itself as a value (`function inner() { return inner; }`)?
/// It becomes the closure constant `const inner = () => { return inner; }`, which uses the
/// constant it initializes: one value per evaluation of the declaration, and the one a read
/// inside it gives (#4436). No recursive group, unless it has an environment that tells its
/// values apart ([`one_environment`]): a group member's read of itself is a new value otherwise.
pub(super) fn self_held(stmts: &[ast::Stmt], cands: &[Cand], g: &[usize]) -> bool {
    let [a] = g else {
        return false;
    };
    let c = &cands[*a];
    c.free.contains(&c.name.name)
        && !c.inits
        && c.decorated.is_none()
        && body_holds(&stmts[c.at], &[c.name.name.as_str()])
}

/// Does the function `c`, which reads itself as a value, give the value that was called for it as the
/// member of a recursive group? It does where it captures one of the variables `around` it: a read
/// then is its code with the environment it runs with, as the value called is, and two evaluations of
/// the declaration have two environments. It holds no reference to itself so, where a closure constant
/// using itself is in the variable it captures: a cycle, for each evaluation. An async one holds its
/// captures while it runs, not its environment, and its read is a new one.
pub(super) fn one_environment(stmts: &[ast::Stmt], c: &Cand, around: &FxHashSet<String>) -> bool {
    let ast::StmtKind::Item(item) = &stmts[c.at].kind else {
        return false;
    };
    let ast::ItemKind::Function(f) = &item.kind else {
        return false;
    };
    !f.sig.is_async
        && group_misfit(stmts, c).is_none()
        && c.free
            .iter()
            .any(|n| *n != c.name.name && around.contains(n))
}

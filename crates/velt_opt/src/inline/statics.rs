//! Whether a call passes a static, for the inliner's nested limit (module docs, #2707).

use velt_vir::vir::{Const, Function, Operand, Rvalue, Stmt};

/// Whether a call in `func` with `args` passes a static (a string literal, a table): itself, or a
/// local `func` stores one in (itself, cast to an address, or as a field of a value it builds: a
/// `string` literal is `{ static, length, 0 }`), or the address of such a local (an `any` key is
/// a pair whose second half is the key's text; `Lexer.at("//")` takes its `string` by address,
/// #4336). A callee given a compile-time key folds its tests of it once inlined,
/// so a nested call that passes one keeps the loop limit: a JSON tape's `find` (881 statements)
/// looking up a literal name, a proxy's `get` trap reading a literal property.
///
/// It does not follow the flow: a local assigned a static anywhere in `func` (in any inlined copy
/// too) counts for every call that passes it, even one that sees another value on its way
/// (`let k = cond ? "a" : dyn`). That errs only toward the old limit (`LOOP_COST`).
pub(super) fn passes_static(func: &Function, args: &[Operand]) -> bool {
    use velt_vir::vir::Local;
    let is_static = |o: &Operand| matches!(o, Operand::Const(Const::Static(_), _));
    if args.iter().any(is_static) {
        return true;
    }
    let mut holds = rustc_hash::FxHashSet::<Local>::default();
    let mut points: Vec<(Local, Local)> = vec![];
    // A string literal is a value built from its static (`agg { cast static as u64, len, 0 }`).
    let mut builds: Vec<(Local, &[Operand])> = vec![];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        match s {
            Stmt::Assign(p, Rvalue::Use(o) | Rvalue::Cast(o, _)) if is_static(o) => {
                holds.insert(p.local);
            }
            Stmt::Assign(p, Rvalue::Aggregate(_, ops)) if p.proj.is_empty() => {
                builds.push((p.local, ops))
            }
            Stmt::Assign(p, Rvalue::AddrOf(q)) if p.proj.is_empty() => {
                points.push((p.local, q.local))
            }
            _ => {}
        }
    }
    for (l, ops) in builds {
        let field = |o: &Operand| match o {
            Operand::Copy(p) => p.proj.is_empty() && holds.contains(&p.local),
            o => is_static(o),
        };
        if ops.iter().any(field) {
            holds.insert(l);
        }
    }
    let held =
        |l: Local| holds.contains(&l) || points.iter().any(|&(p, q)| p == l && holds.contains(&q));
    args.iter()
        .any(|a| matches!(a, Operand::Copy(p) if p.proj.is_empty() && held(p.local)))
}

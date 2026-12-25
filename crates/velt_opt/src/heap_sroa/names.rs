//! Names of one object that never change: `a = b`, the only assignment of `a`, when no assignment
//! of `b` can run after it. Every `a` is then `b`.
//!
//! An inlined callee's receiver is such a name (`this = seq` in the grown path of a `push`), made
//! wherever the callee was inlined. In a loop it is a copy per iteration of the object its web
//! would hold in locals, which `cost` refuses (#4172); it is none.

use velt_vir::vir::{Function, Local, Rvalue, Stmt, Terminator};

use super::webs::moved;
use crate::srclocs::retain_stmts;
use crate::visit::{derefs, places_mut, stmt_places, successors, PlaceUse};

/// Replaces such names among `locals` by what they name; whether there was any.
pub(super) fn forward(func: &mut Function, locals: &[Local]) -> bool {
    let params = func.params.len();
    let mut among = vec![false; func.locals.len()];
    locals.iter().for_each(|l| among[l.0 as usize] = true);
    let mut any = false;
    // Again while there are any: a name that was replaced may have been assigned after a copy of
    // it. Each round removes a statement.
    loop {
        let found = find(func, &among, params);
        let mut names = vec![None; func.locals.len()];
        let mut gone = vec![Vec::new(); func.blocks.len()];
        for f in &found {
            // Not two that name each other, on paths that exclude each other (nothing reads
            // either then, or it was never assigned).
            if end(&names, f.object) != f.name {
                names[f.name.0 as usize] = Some(f.object);
                gone[f.block].push(f.stmt);
            }
        }
        places_mut(func, &mut |p| p.local = end(&names, p.local));
        if gone.iter().all(|g| g.is_empty()) {
            return any;
        }
        any = true;
        for (b, stmts) in gone.iter().enumerate() {
            if !stmts.is_empty() {
                let mut k = 0;
                retain_stmts(func, b, |_| {
                    k += 1;
                    !stmts.contains(&(k - 1))
                });
            }
        }
    }
}

/// What `l` names in the end.
fn end(names: &[Option<Local>], mut l: Local) -> Local {
    while let Some(next) = names[l.0 as usize] {
        l = next;
    }
    l
}

/// Where a local is assigned: block and statement (the terminator's is `stmts.len()`).
type Defs = Vec<Vec<(usize, usize)>>;

fn defs(func: &Function) -> (Defs, Vec<bool>) {
    let mut defs: Defs = vec![Vec::new(); func.locals.len()];
    let mut taken = vec![false; func.locals.len()];
    for (b, block) in func.blocks.iter().enumerate() {
        for (i, s) in block.stmts.iter().enumerate() {
            if let Stmt::Assign(d, _) = s {
                if !derefs(d) {
                    defs[d.local.0 as usize].push((b, i));
                }
            }
            stmt_places(s, &mut |p, use_| {
                if use_ == PlaceUse::AddrOf && !derefs(p) {
                    taken[p.local.0 as usize] = true;
                }
            });
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if !derefs(d) {
                defs[d.local.0 as usize].push((b, block.stmts.len()));
            }
        }
    }
    (defs, taken)
}

/// A copy that only names an object, and where it is.
struct Name {
    block: usize,
    stmt: usize,
    name: Local,
    object: Local,
}

/// Such copies, as the function is now.
fn find(func: &Function, among: &[bool], params: usize) -> Vec<Name> {
    let (defs, taken) = defs(func);
    let mut found: Vec<Name> = Vec::new();
    for (block, b) in func.blocks.iter().enumerate() {
        for (stmt, s) in b.stmts.iter().enumerate() {
            let Stmt::Assign(d, rv) = s else { continue };
            let Some((src, 0)) = moved(rv) else { continue };
            let copy = matches!(rv, Rvalue::Use(_)) && d.proj.is_empty() && src.proj.is_empty();
            let (name, object) = (d.local, src.local);
            let (i, j) = (name.0 as usize, object.0 as usize);
            let named = func.locals[i].debug.is_some();
            if !copy || i == j || named || taken[i] || taken[j] || !(among[i] && among[j]) {
                continue;
            }
            if i < params || defs[i].len() != 1 || runs_after(func, &defs[j], block, stmt) {
                continue;
            }
            found.push(Name {
                block,
                stmt,
                name,
                object,
            });
        }
    }
    found
}

/// Whether an assignment of `defs` can run after statement `stmt` of block `block`.
fn runs_after(func: &Function, defs: &[(usize, usize)], block: usize, stmt: usize) -> bool {
    if defs.iter().any(|&(b, s)| b == block && s > stmt) {
        return true;
    }
    let mut seen = vec![false; func.blocks.len()];
    let mut work: Vec<usize> = (successors(&func.blocks[block].term).iter())
        .map(|s| s.0 as usize)
        .collect();
    while let Some(b) = work.pop() {
        if std::mem::replace(&mut seen[b], true) {
            continue;
        }
        if defs.iter().any(|&(d, _)| d == b) {
            return true;
        }
        work.extend((successors(&func.blocks[b].term).iter()).map(|s| s.0 as usize));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::Ty::*;
    use velt_vir::vir::{Callee, ExternId, Place};

    /// `b = p; loop { a = b; keep a's field; [b = null] }`, the last only with `changes`.
    fn looped(changes: bool) -> Function {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let (entry, body, exit) = (fb.block(), fb.block(), fb.block());
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.goto(entry, body);
        fb.assign(body, a, Rvalue::Use(copy_local(b)));
        if changes {
            fb.assign(body, b, Rvalue::Use(int(0, Ptr)));
        }
        fb.branch(body, Local(1), body, exit);
        fb.ret(exit, copy_local(a));
        fb.finish()
    }

    #[test]
    fn a_name_whose_object_never_changes_is_replaced() {
        let mut f = looped(false);
        assert!(forward(&mut f, &[Local(2), Local(3)]));
        assert_eq!(f.blocks[1].stmts, vec![]);
        let ret = Terminator::Return(copy_local(Local(3)));
        assert_eq!(f.blocks[2].term, ret);
    }

    /// `b = p; if c { a = b; d = a; return d }`: both names become `b`, in one go.
    #[test]
    fn a_name_of_a_name_is_replaced() {
        let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
        let (a, b, d) = (fb.local(Ptr), fb.local(Ptr), fb.local(Ptr));
        let entry = fb.block();
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.assign(entry, a, Rvalue::Use(copy_local(b)));
        fb.assign(entry, d, Rvalue::Use(copy_local(a)));
        fb.ret(entry, copy_local(d));
        let mut f = fb.finish();
        assert!(forward(&mut f, &[a, b, d]));
        assert_eq!(f.blocks[0].stmts.len(), 1);
        assert_eq!(f.blocks[0].term, Terminator::Return(copy_local(b)));
    }

    /// `if c { a = b } else { b = a }`: neither is assigned after the other's copy, and neither
    /// is an object. One copy goes, and the pass ends.
    #[test]
    fn names_that_name_each_other_end() {
        let mut fb = FuncBuilder::export("main", &[Bool], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let (entry, left, right) = (fb.block(), fb.block(), fb.block());
        fb.branch(entry, Local(0), left, right);
        fb.assign(left, a, Rvalue::Use(copy_local(b)));
        fb.ret(left, copy_local(a));
        fb.assign(right, b, Rvalue::Use(copy_local(a)));
        fb.ret(right, copy_local(b));
        let mut f = fb.finish();
        assert!(forward(&mut f, &[a, b]));
    }

    /// An assignment that only another path makes runs on no path from the copy.
    #[test]
    fn a_name_whose_object_changes_on_another_path_is_replaced() {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let (entry, left, right, join) = (fb.block(), fb.block(), fb.block(), fb.block());
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.branch(entry, Local(1), left, right);
        fb.assign(left, a, Rvalue::Use(copy_local(b)));
        fb.goto(left, join);
        fb.assign(right, b, Rvalue::Use(int(0, Ptr)));
        fb.ret(right, copy_local(b));
        fb.ret(join, copy_local(a));
        let mut f = fb.finish();
        assert!(forward(&mut f, &[a, b]));
        assert_eq!(f.blocks[3].term, Terminator::Return(copy_local(b)));
    }

    #[test]
    fn a_name_whose_object_changes_in_its_block_stays() {
        let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let entry = fb.block();
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.assign(entry, a, Rvalue::Use(copy_local(b)));
        fb.assign(entry, b, Rvalue::Use(int(0, Ptr)));
        fb.ret(entry, copy_local(a));
        assert!(!forward(&mut fb.finish(), &[a, b]));
    }

    /// An assignment of the name's object in a block that follows.
    #[test]
    fn a_name_whose_object_changes_in_a_later_block_stays() {
        let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let (entry, between, later) = (fb.block(), fb.block(), fb.block());
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.assign(entry, a, Rvalue::Use(copy_local(b)));
        fb.goto(entry, between);
        fb.goto(between, later);
        fb.assign(later, b, Rvalue::Use(int(0, Ptr)));
        fb.ret(later, copy_local(a));
        assert!(!forward(&mut fb.finish(), &[a, b]));
    }

    /// `b = p; a = b; q = &a or &b; return a`: a pointer can change either after the copy.
    #[test]
    fn a_name_or_object_whose_address_is_taken_stays() {
        for of_name in [true, false] {
            let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
            let (a, b, q) = (fb.local(Ptr), fb.local(Ptr), fb.local(Ptr));
            let entry = fb.block();
            fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
            fb.assign(entry, a, Rvalue::Use(copy_local(b)));
            let taken = if of_name { a } else { b };
            fb.assign(entry, q, Rvalue::AddrOf(Place::local(taken)));
            fb.ret(entry, copy_local(a));
            assert!(!forward(&mut fb.finish(), &[a, b]), "{of_name}");
        }
    }

    /// `a = a`, its only assignment, names nothing (and is not followed forever).
    #[test]
    fn a_copy_of_itself_is_no_name() {
        let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
        let a = fb.local(Ptr);
        let entry = fb.block();
        fb.assign(entry, a, Rvalue::Use(copy_local(a)));
        fb.ret(entry, copy_local(a));
        assert!(!forward(&mut fb.finish(), &[a]));
    }

    /// `x = a; a = b; return x`, `a` and `b` params: `a`'s entry value is read before the copy.
    #[test]
    fn a_param_assigned_once_is_no_name() {
        let mut fb = FuncBuilder::export("main", &[Ptr, Ptr], Ptr);
        let (a, b) = (fb.param(0), fb.param(1));
        let x = fb.local(Ptr);
        let entry = fb.block();
        fb.assign(entry, x, Rvalue::Use(copy_local(a)));
        fb.assign(entry, a, Rvalue::Use(copy_local(b)));
        fb.ret(entry, copy_local(x));
        let mut f = fb.finish();
        forward(&mut f, &[a, b, x]);
        assert_eq!(f.blocks[0].term, Terminator::Return(copy_local(x)), "{f:?}");
        let entry_value = Stmt::Assign(Place::local(x), Rvalue::Use(copy_local(a)));
        assert_eq!(f.blocks[0].stmts[0], entry_value);
    }

    /// `b = p; a = b; b = call(); return a`: the call assigns the object after the copy.
    #[test]
    fn a_name_whose_object_a_call_assigns_after_it_stays() {
        let mut fb = FuncBuilder::export("main", &[Ptr], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let entry = fb.block();
        fb.assign(entry, b, Rvalue::Use(copy_local(Local(0))));
        fb.assign(entry, a, Rvalue::Use(copy_local(b)));
        let next = fb.call(entry, Callee::Extern(ExternId(0)), vec![], Some(b));
        fb.ret(next, copy_local(a));
        assert!(!forward(&mut fb.finish(), &[a, b]));
    }

    /// A source variable keeps its name, for a debugger to show.
    #[test]
    fn a_described_name_stays() {
        let mut f = described(looped(false), Local(2));
        assert!(!forward(&mut f, &[Local(2), Local(3)]));
    }

    /// `f` with local `l` described for debuggers (a source variable).
    fn described(mut f: Function, l: Local) -> Function {
        use velt_vir::vir::{DebugTyId, LocalDebug, SrcLoc};
        let decl = SrcLoc {
            file: 0,
            line: 1,
            col: 1,
        };
        f.locals[l.0 as usize].debug = Some(Box::new(LocalDebug {
            decl,
            end: None,
            ty: DebugTyId(0),
            by_ref: false,
            param: false,
        }));
        f
    }

    #[test]
    fn a_name_whose_object_changes_after_it_stays() {
        let mut f = looped(true);
        assert!(!forward(&mut f, &[Local(2), Local(3)]));
    }
}

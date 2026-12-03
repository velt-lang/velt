//! Where a function mentions each local, found once for all its families: a family looks at
//! the points that name its locals instead of walking the function.

use velt_vir::vir::{Function, Local, Rvalue, Stmt, Terminator};

use super::Point;
use crate::visit::{rvalue_operands, stmt_places, successors, term_places};

pub(super) struct Index {
    /// The points naming local `l`, in order: `points[starts[l]..starts[l + 1]]`.
    starts: Vec<u32>,
    points: Vec<(u32, u32)>,
    /// The successors of block `b`: `succs[succ_starts[b]..succ_starts[b + 1]]`.
    succ_starts: Vec<u32>,
    succs: Vec<u32>,
}

impl Index {
    pub(super) fn of(func: &Function) -> Index {
        // Every mention, a point possibly twice for one local.
        let mut named: Vec<(u32, (u32, u32))> = vec![];
        let mut succ_starts = vec![0];
        let mut succs = vec![];
        for (bi, block) in func.blocks.iter().enumerate() {
            for (si, s) in block.stmts.iter().enumerate() {
                let at = (bi as u32, si as u32);
                stmt_places(s, &mut |p, _| named.push((p.local.0, at)));
            }
            let at = (bi as u32, block.stmts.len() as u32);
            term_places(&block.term, &mut |p, _| named.push((p.local.0, at)));
            succs.extend(successors(&block.term).iter().map(|s| s.0));
            succ_starts.push(succs.len() as u32);
        }
        let mut starts = vec![0u32; func.locals.len() + 1];
        for (l, _) in &named {
            starts[*l as usize + 1] += 1;
        }
        for l in 1..starts.len() {
            starts[l] += starts[l - 1];
        }
        // The mentions come in order, so the points of each local do too.
        let mut next = starts.clone();
        let mut points = vec![(0, 0); named.len()];
        for (l, at) in named {
            let i = &mut next[l as usize];
            points[*i as usize] = at;
            *i += 1;
        }
        Index {
            starts,
            points,
            succ_starts,
            succs,
        }
    }

    /// The points naming `l`, in order (a point more than once when it names `l` more than
    /// once).
    pub(super) fn mentions(&self, l: Local) -> impl Iterator<Item = Point> + '_ {
        let l = l.0 as usize;
        (self.points[self.starts[l] as usize..self.starts[l + 1] as usize].iter())
            .map(|&(b, s)| (b as usize, s as usize))
    }

    /// The successors of block `b`, in order.
    pub(super) fn successors(&self, b: usize) -> impl Iterator<Item = usize> + '_ {
        (self.succs[self.succ_starts[b] as usize..self.succ_starts[b + 1] as usize].iter())
            .map(|&s| s as usize)
    }

    /// The statements of `func` naming `l`.
    pub(super) fn stmts<'a>(
        &'a self,
        func: &'a Function,
        l: Local,
    ) -> impl Iterator<Item = (Point, &'a Stmt)> + 'a {
        self.mentions(l)
            .filter_map(move |(b, s)| Some(((b, s), func.blocks[b].stmts.get(s)?)))
    }

    /// The blocks of `func` whose terminator names `l`.
    pub(super) fn terms<'a>(
        &'a self,
        func: &'a Function,
        l: Local,
    ) -> impl Iterator<Item = (usize, &'a Terminator)> + 'a {
        self.mentions(l)
            .filter(move |&(b, s)| s == func.blocks[b].stmts.len())
            .map(move |(b, _)| (b, &func.blocks[b].term))
    }

    /// The whole locals assigned by the statements of `func` that read `l` in a way `takes`
    /// accepts.
    pub(super) fn assigned<'a>(
        &'a self,
        func: &'a Function,
        l: Local,
        takes: impl Fn(&Rvalue) -> bool + 'a,
    ) -> impl Iterator<Item = Local> + 'a {
        // A point names `l` once per mention: each statement once, and only one reading it.
        let mut last = None;
        self.stmts(func, l).filter_map(move |(at, s)| match s {
            Stmt::Assign(d, rv)
                if last.replace(at) != Some(at)
                    && d.proj.is_empty()
                    && takes(rv)
                    && reads(rv, l) =>
            {
                Some(d.local)
            }
            _ => None,
        })
    }
}

/// Whether `rv` reads `l` (an operand naming it, also through a projection).
fn reads(rv: &Rvalue, l: Local) -> bool {
    let mut found = false;
    rvalue_operands(rv, &mut |op| {
        found |= matches!(op, velt_vir::vir::Operand::Copy(p) if p.local == l);
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::{BinOp, Callee, FuncId, Ty};

    #[test]
    fn finds_every_point_naming_a_local() {
        // `x = &a; y = *x; a = y + y; call y = f(x, x) -> bb1; bb1: if (c) bb1 else bb2;
        // bb2: return y`.
        let mut fb = FuncBuilder::export("f", &[Ty::Bool, Ty::Ptr], Ty::I64);
        let (c, b0) = (fb.param(0), fb.block());
        let [a, x, y] = [Ty::I64, Ty::Ptr, Ty::I64].map(|t| fb.local(t));
        fb.assign(b0, x, Rvalue::AddrOf(velt_vir::vir::Place::local(a)));
        fb.assign(b0, y, Rvalue::Use(copy_place(deref(x, Ty::I64))));
        fb.assign(b0, a, bin(BinOp::Add, copy_local(y), copy_local(y)));
        let args = vec![copy_local(x), copy_local(x)];
        let b1 = fb.call(b0, Callee::Func(FuncId(0)), args, Some(y));
        let b2 = fb.block();
        fb.branch(b1, c, b1, b2);
        fb.ret(b2, copy_local(y));
        let func = fb.finish();
        let index = Index::of(&func);
        let points = |l| {
            let mut p: Vec<Point> = index.mentions(l).collect();
            assert!(p.is_sorted());
            p.dedup();
            p
        };
        assert_eq!(points(a), [(0, 0), (0, 2)]);
        assert_eq!(points(x), [(0, 0), (0, 1), (0, 3)]);
        assert_eq!(points(y), [(0, 1), (0, 2), (0, 3), (2, 0)]);
        assert_eq!(points(c), [(1, 0)]);
        let terms: Vec<usize> = index.terms(&func, y).map(|(b, _)| b).collect();
        assert_eq!(terms, [0, 2]);
        let sums = |rv: &Rvalue| matches!(rv, Rvalue::Binary(..));
        // `a = y + y` once; `a` is only its destination.
        assert_eq!(index.assigned(&func, y, sums).collect::<Vec<_>>(), [a]);
        assert_eq!(index.assigned(&func, a, sums).count(), 0);
        let next = |b| index.successors(b).collect::<Vec<_>>();
        assert_eq!([next(0), next(1), next(2)], [vec![1], vec![1, 2], vec![]]);
    }
}

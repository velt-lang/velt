//! How many loops each block of a function is in, in time near linear in its blocks: each loop's
//! body is walked once, the bodies of the loops inside it skipped as one block (their headers
//! kept in a union-find), as in Havlak's loop nesting. Building every natural loop's body as a
//! set instead costs blocks × loops.

use velt_vir::vir::Function;

use crate::map_probe::region::{predecessors, Dominators};
use crate::visit::successors;

#[cfg(test)]
thread_local! {
    /// The work `depths` did on this thread (see [`charge`]), which tests read to check that it
    /// grows linearly: a count, unlike a time, doesn't depend on how busy the machine is.
    pub(super) static WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts `n` steps of work: a block taken from the worklist, a step up the union-find, or a
/// per-block array made (its length).
#[inline]
fn charge(n: usize) {
    #[cfg(test)]
    WORK.with(|w| w.set(w.get() + n as u64));
    let _ = n;
}

/// `vec![v; n]` for an array with an entry per block, counted.
fn per_block<T: Clone>(n: usize, v: T) -> Vec<T> {
    charge(n);
    vec![v; n]
}

/// Per block, the number of loops it is in; `None` when the control flow is irreducible (a loop
/// entered elsewhere than at its header).
pub(super) fn depths(func: &Function) -> Option<Vec<u32>> {
    let n = func.blocks.len();
    // The predecessors and the dominator tree: one array each.
    charge(2 * n);
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let reachable = |b: usize| doms.dominates(b, b);
    let mut latches: Vec<Vec<usize>> = per_block(n, vec![]);
    for u in (0..n).filter(|&u| reachable(u)) {
        for v in successors(&func.blocks[u].term) {
            let v = v.0 as usize;
            if v < n && reachable(v) && doms.rank(v) <= doms.rank(u) {
                if !doms.dominates(v, u) {
                    return None;
                }
                latches[v].push(u);
            }
        }
    }
    let mut headers: Vec<usize> = (0..n).filter(|&h| !latches[h].is_empty()).collect();
    // Inner loops first: a loop's header dominates the headers of the loops inside it.
    headers.sort_unstable_by_key(|&h| std::cmp::Reverse(doms.rank(h)));
    // Per block, the innermost loop's header (a header's own entry is its parent loop's).
    let mut inner: Vec<Option<usize>> = per_block(n, None);
    let mut rep: Vec<usize> = per_block(n, 0);
    for (b, r) in rep.iter_mut().enumerate() {
        *r = b;
    }
    let mut seen = per_block(n, usize::MAX);
    for &h in &headers {
        let mut work = latches[h].clone();
        while let Some(b) = work.pop() {
            charge(1);
            let b = find(&mut rep, b);
            if b == h || seen[b] == h {
                continue;
            }
            seen[b] = h;
            // A block of no loop yet, or the header of a loop inside this one.
            inner[b] = Some(h);
            rep[b] = h;
            work.extend(preds[b].iter().copied().filter(|&p| reachable(p)));
        }
    }
    // Outer loops first, so that a header's parent has its depth.
    let mut depth = per_block(n, 0u32);
    for &h in headers.iter().rev() {
        depth[h] = 1 + inner[h].map_or(0, |p| depth[p]);
    }
    for b in 0..n {
        if latches[b].is_empty() {
            depth[b] = inner[b].map_or(0, |h| depth[h]);
        }
    }
    Some(depth)
}

/// The outermost header found so far of the loops `b` is in, or `b`.
fn find(rep: &mut [usize], mut b: usize) -> usize {
    let mut root = b;
    while rep[root] != root {
        charge(1);
        root = rep[root];
    }
    while rep[b] != root {
        charge(1);
        let next = rep[b];
        rep[b] = root;
        b = next;
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariant_reads::natural_loops;
    use crate::testkit::builder::*;
    use velt_vir::vir::{BlockId, Local, Ty};

    /// The depths natural loops' bodies give (blocks × loops).
    fn by_bodies(func: &Function) -> Option<Vec<u32>> {
        let preds = predecessors(func);
        let doms = Dominators::new(func, &preds);
        let loops = natural_loops(func, &preds, &doms)?;
        let mut depth = vec![0u32; func.blocks.len()];
        for lp in &loops {
            for (d, _) in depth.iter_mut().zip(&lp.body).filter(|(_, &inside)| inside) {
                *d += 1;
            }
        }
        Some(depth)
    }

    /// A function of `n` blocks, block `b` going to `edges[b]` (one or two blocks, none returns).
    fn cfg(edges: &[Vec<usize>]) -> Function {
        let mut fb = FuncBuilder::export("f", &[Ty::Bool], Ty::Unit);
        let blocks: Vec<BlockId> = edges.iter().map(|_| fb.block()).collect();
        for (b, to) in edges.iter().enumerate() {
            match to[..] {
                [] => fb.ret(blocks[b], unit()),
                [t] => fb.goto(blocks[b], blocks[t]),
                [t, e, ..] => fb.branch(blocks[b], Local(0), blocks[t], blocks[e]),
            }
        }
        fb.finish()
    }

    fn unit() -> velt_vir::vir::Operand {
        velt_vir::vir::Operand::Const(velt_vir::vir::Const::Unit, Ty::Unit)
    }

    #[test]
    fn nested_and_sibling_loops() {
        // 0 → 1 (outer header) → 2 (inner header) ⇄ 3; 2 → 4 → 1 or 5; 5 ⇄ 5 (self loop) → 6.
        let edges = vec![
            vec![1],
            vec![2],
            vec![3, 4],
            vec![2],
            vec![1, 5],
            vec![5, 6],
            vec![],
        ];
        let f = cfg(&edges);
        assert_eq!(depths(&f), Some(vec![0, 1, 2, 2, 1, 1, 0]));
        assert_eq!(depths(&f), by_bodies(&f));
    }

    #[test]
    fn a_loop_entered_in_its_middle_is_irreducible() {
        // 0 → 1 or 2; 1 ⇄ 2.
        let f = cfg(&[vec![1, 2], vec![2], vec![1, 3], vec![]]);
        assert_eq!(depths(&f), None);
    }

    /// Random control flow, reducible or not: the same depths as from the loops' bodies.
    #[test]
    fn random_functions_agree_with_the_loops_bodies() {
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = |m: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % m as u64) as usize
        };
        let mut reducible = 0;
        for _ in 0..2000 {
            let n = 2 + next(12);
            let edges: Vec<Vec<usize>> = (0..n)
                .map(|b| match next(4) {
                    0 if b > 0 => vec![],
                    1 => vec![next(n)],
                    // Mostly forward, sometimes back: loops, nested or not.
                    _ => vec![(b + 1 + next(2)).min(n - 1), next(n)],
                })
                .collect();
            let f = cfg(&edges);
            let d = depths(&f);
            reducible += d.is_some() as usize;
            assert_eq!(d, by_bodies(&f), "{edges:?}");
        }
        assert!(reducible > 200, "{reducible}");
    }
}

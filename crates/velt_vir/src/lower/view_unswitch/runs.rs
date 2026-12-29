//! Runs of accesses outside loops: `p[i] * p[i] + p[i + 1] * p[i + 1]` on a plain array of a view type
//! runs as in a program without views too.
//!
//! Each access has a way on for a view, which calls the prelude's helpers and comes back. A plain array
//! never takes it, but the code after it is reached from there too, so the backend must assume that
//! the header and the elements changed: every access reads the header's length and data again, checks
//! its bounds again and reads an element it has read. Loops have a copy without these ways back
//! (module docs of view_unswitch); a run of accesses gets one in the same way. The function goes into
//! the copy, and where an access finds a view, or an index past the length, it goes on in the original
//! at the same point, for good.
//!
//! A run is the blocks from one access to others near it that only it leads to, outside every loop. A
//! lone access is left as it is: there is nothing after it to do twice.
//!
//! Release builds only. Cranelift compiles the copy and the original both in full, so a function has
//! copies of so many blocks at most there, and its later runs are left as they are. LLVM drops most of the
//! original's work for the copy's, and builds a function of hundreds of runs in half the time with them.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Tests, Version};
use crate::lower::cfg::successors;
use crate::lower::FnLower;
use crate::vir::{BlockId, Local, Operand, Terminator};

/// So many blocks after an access without another one, a run ends: what stands between two is copied.
const GAP: u32 = 12;
/// The most blocks of a run.
const MOST: usize = 600;
/// The most blocks of all runs of a function that Cranelift compiles.
const MOST_BY_CRANELIFT: usize = 2000;

impl FnLower<'_, '_> {
    /// The runs of the function, whose tests are not in `handled`, those of its loops' versions.
    pub(super) fn view_runs(&self, handled: &FxHashSet<Local>) -> Vec<Version> {
        // A debug build (as `LowerOptions::shapes` says) has none: its code reads memory again at
        // every access anyway, and the copy would only be more to compile.
        if self.cx.finds_keys_in_tables {
            return vec![];
        }
        let new = |t: &&Local| !handled.contains(*t);
        let slows: FxHashSet<Local> = (self.view_loops.slows.iter().filter(new).copied()).collect();
        let tests: FxHashSet<Local> = (self.view_loops.tests.iter().map(|t| &t.0))
            .filter(new)
            .copied()
            .collect();
        // (A question of the length alone is no access: it has nothing after it to do again.)
        if slows.len() < 2 {
            return vec![];
        }
        let n = self.blocks.len();
        let next = |b: usize| {
            let term = self.blocks[b].1.as_ref().filter(|_| self.live[b]);
            term.map(successors).unwrap_or_default()
        };
        let cond = |b: usize| match &self.blocks[b].1 {
            Some(Terminator::Branch {
                cond: Operand::Copy(p),
                els,
                ..
            }) if self.live[b] && p.proj.is_empty() => Some((p.local, *els)),
            _ => None,
        };
        // The accesses: a test of a header itself, but for the one an index past the length is tested
        // with after it.
        let mut past = FxHashSet::default();
        for b in 0..n {
            if let Some((_, els)) = cond(b).filter(|(c, _)| slows.contains(c)) {
                past.insert(els);
            }
        }
        let access: Vec<bool> = (0..n)
            .map(|b| {
                cond(b).is_some_and(|(c, _)| {
                    slows.contains(&c)
                        || tests.contains(&c)
                            && !self.view_loops.asks.contains(&c)
                            && !past.contains(&BlockId(b as u32))
                })
            })
            .collect();
        if access.iter().filter(|a| **a).count() < 2 {
            return vec![];
        }
        let mut before: Vec<Vec<usize>> = vec![vec![]; n];
        for b in 0..n {
            for s in next(b) {
                before[s.0 as usize].push(b);
            }
        }
        let looped = in_cycles(n, &next);
        let mut taken = vec![false; n];
        let mut runs = vec![];
        let mut left = match self.cx.cpu_checks.no_extensions {
            true => MOST_BY_CRANELIFT,
            false => usize::MAX,
        };
        for h in self.reverse_postorder(&next) {
            if !access[h] || taken[h] || looped[h] {
                continue;
            }
            let free = |b: usize| !looped[b] && !taken[b];
            let run = run_from(h, &next, &before, &access, &free);
            if run.iter().filter(|&&b| access[b]).count() < 2 {
                continue;
            }
            let Some(after) = left.checked_sub(run.len()) else {
                break;
            };
            left = after;
            run.iter().for_each(|&b| taken[b] = true);
            let of = |set: &FxHashSet<Local>| -> FxHashSet<Local> {
                let here = run.iter().filter_map(|&b| cond(b)).map(|c| c.0);
                here.filter(|c| set.contains(c)).collect()
            };
            runs.push(Version {
                h: BlockId(h as u32),
                region: run.iter().map(|&b| BlockId(b as u32)).collect(),
                boxes: vec![],
                tests: Tests {
                    plain: FxHashSet::default(),
                    leave: of(&tests),
                    slows: of(&slows),
                    tuples: FxHashSet::default(),
                },
                run: true,
            });
        }
        runs
    }

    /// The live blocks in reverse postorder.
    fn reverse_postorder(
        &self,
        next: &impl Fn(usize) -> crate::lower::cfg::Successors,
    ) -> Vec<usize> {
        let mut seen = vec![false; self.blocks.len()];
        let mut post = vec![];
        let mut stack = vec![(0, next(0), 0)];
        seen[0] = true;
        while let Some((b, to, i)) = stack.last_mut() {
            match to.get(*i).map(|s| s.0 as usize) {
                Some(s) => {
                    *i += 1;
                    if !std::mem::replace(&mut seen[s], true) {
                        stack.push((s, next(s), 0));
                    }
                }
                None => {
                    post.push(*b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        post
    }

    /// The function's first block, which nothing jumps to, as one that may start a run: its code moves to
    /// a new block. Gives that block.
    pub(super) fn split_entry(&mut self) -> BlockId {
        let body = self.new_block();
        let (first, b) = (0, body.0 as usize);
        self.blocks.swap(first, b);
        self.block_locs.swap(first, b);
        self.live[b] = true;
        self.blocks[first] = (vec![], Some(Terminator::Goto(body)));
        self.block_locs[first] = (vec![], self.block_locs[b].1);
        body
    }
}

/// The run that starts with the access in block `h`: the blocks from which another access of it is
/// reached, and those accesses' own, entered through `h` alone; in order.
fn run_from(
    h: usize,
    next: &impl Fn(usize) -> crate::lower::cfg::Successors,
    before: &[Vec<usize>],
    access: &[bool],
    free: &impl Fn(usize) -> bool,
) -> Vec<usize> {
    // How far each is from the last access.
    let mut far: FxHashMap<usize, u32> = FxHashMap::default();
    far.insert(h, 0);
    let mut work = std::collections::VecDeque::from([h]);
    while let Some(b) = work.pop_front() {
        let on = far[&b] + 1;
        for s in next(b) {
            let s = s.0 as usize;
            let at = if access.get(s) == Some(&true) { 0 } else { on };
            let nearer = far.get(&s).is_none_or(|&f| at < f);
            if nearer && at <= GAP && free(s) && (far.len() < MOST || far.contains_key(&s)) {
                far.insert(s, at);
                work.push_back(s);
            }
        }
    }
    let mut run: FxHashSet<usize> = far.into_keys().collect();
    // Those another way leads to, and those after them, are not in it.
    let mut work: Vec<usize> = run.iter().copied().collect();
    while let Some(b) = work.pop() {
        if b != h && run.contains(&b) && before[b].iter().any(|p| !run.contains(p)) {
            run.remove(&b);
            work.extend(next(b).iter().map(|s| s.0 as usize));
        }
    }
    // What leads to no other access.
    let mut leads: FxHashSet<usize> = (run.iter().copied()).filter(|&b| access[b]).collect();
    let mut work: Vec<usize> = leads.iter().copied().collect();
    while let Some(b) = work.pop() {
        if b == h {
            continue;
        }
        for &p in &before[b] {
            if run.contains(&p) && leads.insert(p) {
                work.push(p);
            }
        }
    }
    let mut run: Vec<usize> = leads.into_iter().collect();
    run.sort_unstable();
    run
}

/// Which of the blocks `0..n` can be reached from themselves.
fn in_cycles(n: usize, next: &impl Fn(usize) -> crate::lower::cfg::Successors) -> Vec<bool> {
    // Tarjan's components, without recursion.
    const NEW: u32 = u32::MAX;
    let (mut index, mut low) = (vec![NEW; n], vec![0u32; n]);
    let (mut on, mut looped) = (vec![false; n], vec![false; n]);
    let (mut stack, mut count) = (vec![], 0);
    for root in 0..n {
        if index[root] != NEW {
            continue;
        }
        let mut calls = vec![(root, next(root), 0)];
        (index[root], low[root]) = (count, count);
        count += 1;
        stack.push(root);
        on[root] = true;
        while let Some((b, to, i)) = calls.last_mut() {
            let b = *b;
            if let Some(s) = to.get(*i).map(|s| s.0 as usize) {
                *i += 1;
                looped[b] |= s == b;
                if index[s] == NEW {
                    (index[s], low[s]) = (count, count);
                    count += 1;
                    stack.push(s);
                    on[s] = true;
                    calls.push((s, next(s), 0));
                } else if on[s] {
                    low[b] = low[b].min(index[s]);
                }
                continue;
            }
            calls.pop();
            if let Some((p, ..)) = calls.last() {
                low[*p] = low[*p].min(low[b]);
            }
            if low[b] == index[b] {
                let from = stack.iter().rposition(|&x| x == b).unwrap_or(0);
                let many = stack.len() - from > 1;
                for x in stack.drain(from..) {
                    on[x] = false;
                    looped[x] |= many;
                }
            }
        }
    }
    looped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lower::cfg::Successors;

    /// The blocks that `to` gives each one's ways on.
    fn graph(to: &[&[u32]]) -> (impl Fn(usize) -> Successors, Vec<Vec<usize>>) {
        let to: Vec<Vec<u32>> = to.iter().map(|t| t.to_vec()).collect();
        let mut before = vec![vec![]; to.len()];
        for (b, t) in to.iter().enumerate() {
            t.iter().for_each(|&s| before[s as usize].push(b));
        }
        let next = move |b: usize| to[b].iter().map(|&s| BlockId(s)).collect::<Successors>();
        (next, before)
    }

    fn run(to: &[&[u32]], access: &[usize], h: usize) -> Vec<usize> {
        let (next, before) = graph(to);
        let access: Vec<bool> = (0..to.len()).map(|b| access.contains(&b)).collect();
        let looped = in_cycles(to.len(), &next);
        run_from(h, &next, &before, &access, &|b| !looped[b])
    }

    #[test]
    fn a_run_is_what_lies_between_accesses() {
        // 0 and 3 are accesses, each with a way aside (1, 4); what follows the last is not in it.
        let line: &[&[u32]] = &[&[2, 1], &[2], &[3], &[5, 4], &[5], &[6], &[]];
        assert_eq!(run(line, &[0, 3], 0), [0, 1, 2, 3]);
        assert_eq!(run(line, &[0, 3], 3), [3]);
    }

    #[test]
    fn a_block_another_way_leads_to_ends_a_run() {
        // 1 starts the run; 0 leads to 3 past it.
        let past: &[&[u32]] = &[&[1, 3], &[2], &[3], &[4], &[]];
        assert_eq!(run(past, &[1, 3], 1), [1]);
        assert_eq!(run(past, &[1, 2, 3], 1), [1, 2]);
    }

    #[test]
    fn a_loop_is_in_no_run() {
        let looped: &[&[u32]] = &[&[1], &[2], &[1, 3], &[]];
        let (next, _) = graph(looped);
        assert_eq!(in_cycles(4, &next), [false, true, true, false]);
        assert_eq!(run(looped, &[0, 2, 3], 0), [0]);
        let own: &[&[u32]] = &[&[0, 1], &[]];
        assert_eq!(in_cycles(2, &graph(own).0), [true, false]);
    }

    #[test]
    fn a_long_way_without_an_access_ends_a_run() {
        let n = GAP + 3;
        let to: Vec<Vec<u32>> = (0..n)
            .map(|b| if b + 1 < n { vec![b + 1] } else { vec![] })
            .collect();
        let to: Vec<&[u32]> = to.iter().map(|t| t.as_slice()).collect();
        let last = n as usize - 1;
        assert_eq!(run(&to, &[0, last], 0), [0]);
        assert_eq!(run(&to, &[0, 5, last], 0).len(), last + 1);
    }
}

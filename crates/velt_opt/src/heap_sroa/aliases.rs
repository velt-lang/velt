//! The alias analyses of `heap_sroa`'s value-semantics check (`flow`): which web locals hold
//! the same object as another one, forward over the copies between them.
//!
//! - **may**: some path makes them hold the same object (union at joins);
//! - **must**: every path does (intersection at joins). The must-aliases of a local form its
//!   equivalence class: a copy `a = b` puts `a` into `b`'s class, any other assignment takes
//!   `a` out of its class.

use super::flow::Event;
use std::collections::VecDeque;

/// Alias rows: bit `j` of `rows[i]` says local `j` (may or must) hold `i`'s object. The rows are
/// symmetric, and never contain the local itself.
#[derive(Clone, PartialEq)]
pub(super) struct Aliases(pub Vec<u64>);

impl Aliases {
    fn forget(&mut self, i: usize) {
        let row = std::mem::take(&mut self.0[i]);
        for j in bits(row) {
            self.0[j] &= !(1 << i);
        }
    }

    /// The aliases after `ev`.
    pub fn step(&mut self, ev: Event) {
        match ev {
            Event::Kill(i) => self.forget(i),
            Event::Copy { dst, src } if dst != src => {
                self.forget(dst);
                let row = self.0[src];
                for j in bits(row) {
                    self.0[j] |= 1 << dst;
                }
                self.0[src] |= 1 << dst;
                self.0[dst] = row | (1 << src);
            }
            _ => {}
        }
    }

    fn union_with(&mut self, other: &Aliases) -> bool {
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            changed |= *b & !*a != 0;
            *a |= b;
        }
        changed
    }

    fn intersect_with(&mut self, other: &Aliases) -> bool {
        let mut changed = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            changed |= *a & !*b != 0;
            *a &= b;
        }
        changed
    }
}

/// The indices of the set bits.
pub(super) fn bits(mut set: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (set != 0).then(|| {
            let i = set.trailing_zeros() as usize;
            set &= set - 1;
            i
        })
    })
}

/// Whether some event makes two locals hold the same object: without one, no local ever has
/// an alias.
fn any_copy(events: &[Vec<Event>]) -> bool {
    let copies = |ev: &Event| matches!(ev, Event::Copy { dst, src } if dst != src);
    events.iter().flatten().any(copies)
}

/// The blocks to visit: every block once, in order, and again after a change of its rows.
struct Worklist {
    queue: VecDeque<usize>,
    waiting: Vec<bool>,
}

impl Worklist {
    fn all(blocks: usize) -> Worklist {
        Worklist {
            queue: (0..blocks).collect(),
            waiting: vec![true; blocks],
        }
    }

    fn push(&mut self, b: usize) {
        if !std::mem::replace(&mut self.waiting[b], true) {
            self.queue.push_back(b);
        }
    }

    fn pop(&mut self) -> Option<usize> {
        let b = self.queue.pop_front()?;
        self.waiting[b] = false;
        Some(b)
    }
}

/// May-alias rows at the start of every block.
pub(super) fn may(events: &[Vec<Event>], succs: &[Vec<usize>], n: usize) -> Vec<Aliases> {
    let mut alias_in = vec![Aliases(vec![0; n]); events.len()];
    if !any_copy(events) {
        return alias_in;
    }
    let mut rows = Aliases(vec![0; n]);
    let mut work = Worklist::all(events.len());
    while let Some(b) = work.pop() {
        rows.0.copy_from_slice(&alias_in[b].0);
        for &ev in &events[b] {
            rows.step(ev);
        }
        for &s in &succs[b] {
            if alias_in[s].union_with(&rows) {
                work.push(s);
            }
        }
    }
    alias_in
}

/// Must-alias rows at the start of every block (empty in unreachable blocks). The entry block
/// starts with no aliases; every other block starts unknown ("all") until a path reaches it.
pub(super) fn must(events: &[Vec<Event>], succs: &[Vec<usize>], n: usize) -> Vec<Aliases> {
    let mut alias_in = vec![Aliases(vec![0; n]); events.len()];
    if !any_copy(events) {
        return alias_in;
    }
    let mut reached = vec![false; events.len()];
    reached[0] = true;
    let mut rows = Aliases(vec![0; n]);
    let mut work = Worklist::all(events.len());
    while let Some(b) = work.pop() {
        if !reached[b] {
            continue;
        }
        rows.0.copy_from_slice(&alias_in[b].0);
        for &ev in &events[b] {
            rows.step(ev);
        }
        for &s in &succs[b] {
            let changed = if std::mem::replace(&mut reached[s], true) {
                alias_in[s].intersect_with(&rows)
            } else {
                alias_in[s].0.copy_from_slice(&rows.0);
                true
            };
            if changed {
                work.push(s);
            }
        }
    }
    alias_in
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `may`, by sweeps over all blocks until nothing changes.
    fn may_by_sweeps(events: &[Vec<Event>], succs: &[Vec<usize>], n: usize) -> Vec<Aliases> {
        let mut alias_in = vec![Aliases(vec![0; n]); events.len()];
        let mut changed = true;
        while changed {
            changed = false;
            for (b, evs) in events.iter().enumerate() {
                let mut rows = alias_in[b].clone();
                evs.iter().for_each(|&ev| rows.step(ev));
                for &s in &succs[b] {
                    changed |= alias_in[s].union_with(&rows);
                }
            }
        }
        alias_in
    }

    /// `must`, by sweeps over all blocks until nothing changes.
    fn must_by_sweeps(events: &[Vec<Event>], succs: &[Vec<usize>], n: usize) -> Vec<Aliases> {
        let mut alias_in: Vec<Option<Aliases>> = vec![None; events.len()];
        alias_in[0] = Some(Aliases(vec![0; n]));
        let mut changed = true;
        while changed {
            changed = false;
            for (b, evs) in events.iter().enumerate() {
                let Some(mut rows) = alias_in[b].clone() else {
                    continue;
                };
                evs.iter().for_each(|&ev| rows.step(ev));
                for &s in &succs[b] {
                    match &mut alias_in[s] {
                        Some(old) => changed |= old.intersect_with(&rows),
                        slot => {
                            *slot = Some(rows.clone());
                            changed = true;
                        }
                    }
                }
            }
        }
        let none = Aliases(vec![0; n]);
        alias_in
            .into_iter()
            .map(|rows| rows.unwrap_or_else(|| none.clone()))
            .collect()
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            (self.0 >> 33) as usize % n
        }
    }

    /// Up to three events on each of `blocks` blocks, some of them copies, and their successors.
    fn random_flow(random: &mut Random, n: usize) -> (Vec<Vec<Event>>, Vec<Vec<usize>>) {
        let blocks = 1 + random.below(40);
        let copies = random.below(4);
        let event = |random: &mut Random| {
            let (dst, src) = (random.below(n), random.below(n));
            match random.below(6) {
                0 => Event::Read(dst),
                1 => Event::Write(dst),
                k if k < 2 + copies => Event::Copy { dst, src },
                _ => Event::Kill(dst),
            }
        };
        (0..blocks)
            .map(|_| {
                let (evs, outs) = (random.below(4), random.below(3));
                let evs = (0..evs).map(|_| event(random)).collect::<Vec<_>>();
                let outs = (0..outs).map(|_| random.below(blocks)).collect::<Vec<_>>();
                (evs, outs)
            })
            .unzip()
    }

    #[test]
    fn the_worklist_finds_what_sweeps_find() {
        let mut random = Random(4203);
        // Flows where the analyses differ (an alias some path makes and another doesn't), and
        // flows with an alias every path makes.
        let (mut differ, mut musts) = (0, 0);
        for _ in 0..2000 {
            let n = [1, 2, 4, 64][random.below(4)];
            let (events, succs) = random_flow(&mut random, n);
            let (may, must) = (may(&events, &succs, n), must(&events, &succs, n));
            let flow = format!("{events:?} {succs:?}");
            assert!(may == may_by_sweeps(&events, &succs, n), "may: {flow}");
            assert!(must == must_by_sweeps(&events, &succs, n), "must: {flow}");
            differ += usize::from(may != must);
            musts += usize::from(must.iter().any(|rows| rows.0.iter().any(|&row| row != 0)));
        }
        assert!(differ > 100 && musts > 100, "{differ} {musts}");
    }
}

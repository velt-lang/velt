//! Whether code may be run again by what it calls ([`Rings`]): the strongly connected parts of the
//! graph of calls, found once for all who ask. A call through a function value goes by its type, a
//! node of its own: a program has many calls of few types, each of which may run many closures.

use rustc_hash::FxHashMap;

use crate::hir::{DefId, TyId};

/// A function, or the function values a call through a type may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Node {
    Fn(DefId),
    Fit(TyId),
}

/// What a node runs itself: the nodes it calls, and whether anything else, which is not known.
#[derive(Default)]
pub(super) struct Runs {
    pub other: bool,
    pub calls: Vec<Node>,
}

/// Nodes that all run each other, or one alone.
#[derive(Clone, Copy)]
struct Ring {
    /// It runs code that is not known, itself or through what it calls.
    other: bool,
    /// Each of its nodes may be run by what it calls.
    again: bool,
}

/// The rings met so far, and the one of each node.
#[derive(Default)]
pub(super) struct Rings {
    of: FxHashMap<Node, usize>,
    rings: Vec<Ring>,
}

/// A node on the way, with what is known of it.
struct Open {
    node: Node,
    calls: Vec<Node>,
    next: usize,
    /// The first node on the way it leads back to, by its place.
    low: usize,
    ring: Ring,
}

impl Rings {
    /// May `n` run itself again, or code that is not known? What a node runs is given by `runs`.
    pub fn again(&mut self, n: Node, runs: &dyn Fn(Node) -> Runs) -> bool {
        let r = self.ring(n, runs);
        let r = self.rings[r];
        r.other || r.again
    }

    /// May `n`, which `by` runs, run `by` again, or code that is not known?
    pub fn runs_back(&mut self, n: Node, by: Node, runs: &dyn Fn(Node) -> Runs) -> bool {
        let r = self.ring(n, runs);
        self.rings[r].other || r == self.ring(by, runs)
    }

    fn ring(&mut self, n: Node, runs: &dyn Fn(Node) -> Runs) -> usize {
        if !self.of.contains_key(&n) {
            self.walk(n, runs);
        }
        self.of[&n]
    }

    /// Finds the rings of all that `root` leads to (Tarjan's).
    fn walk(&mut self, root: Node, runs: &dyn Fn(Node) -> Runs) {
        let mut place: FxHashMap<Node, usize> = FxHashMap::default();
        // The nodes met whose ring isn't found, and those of them being walked.
        let mut met: Vec<(Node, Ring)> = vec![];
        let mut way: Vec<Open> = vec![];
        let open = |n: Node, met: &mut Vec<(Node, Ring)>, place: &mut FxHashMap<Node, usize>| {
            let Runs { other, calls } = runs(n);
            let ring = Ring {
                other,
                again: calls.contains(&n),
            };
            place.insert(n, met.len());
            met.push((n, ring));
            Open {
                node: n,
                calls,
                next: 0,
                low: met.len() - 1,
                ring,
            }
        };
        way.push(open(root, &mut met, &mut place));
        while let Some(at) = way.last_mut() {
            if let Some(&c) = at.calls.get(at.next) {
                at.next += 1;
                if let Some(&r) = self.of.get(&c) {
                    at.ring.other |= self.rings[r].other;
                } else if let Some(&p) = place.get(&c) {
                    at.low = at.low.min(p);
                } else {
                    let next = open(c, &mut met, &mut place);
                    way.push(next);
                }
                continue;
            }
            let Some(done) = way.pop() else { break };
            let here = place[&done.node];
            met[here].1 = done.ring;
            let mut other = done.ring.other;
            if done.low == here {
                // All met since are in its ring.
                let of: Vec<(Node, Ring)> = met.drain(here..).collect();
                let ring = Ring {
                    other: of.iter().any(|(_, r)| r.other),
                    again: of.len() > 1 || done.ring.again,
                };
                other = ring.other;
                for (n, _) in of {
                    place.remove(&n);
                    self.of.insert(n, self.rings.len());
                }
                self.rings.push(ring);
            }
            if let Some(by) = way.last_mut() {
                by.low = by.low.min(done.low);
                by.ring.other |= other;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Function `i` calls `calls[i]`, and unknown code where `other` has it.
    fn ask(calls: &[&[u32]], other: &[u32]) -> Vec<bool> {
        let runs = |n: Node| match n {
            Node::Fn(d) => Runs {
                other: other.contains(&d.0),
                calls: (calls[d.0 as usize].iter())
                    .map(|&c| Node::Fn(DefId(c)))
                    .collect(),
            },
            Node::Fit(_) => Runs::default(),
        };
        let mut rings = Rings::default();
        (0..calls.len() as u32)
            .map(|i| rings.again(Node::Fn(DefId(i)), &runs))
            .collect()
    }

    #[test]
    fn only_what_is_on_a_way_back_to_itself_runs_again() {
        // 0 calls a ring of 1, 2 and 3, which calls 4; 5 calls itself.
        let calls: [&[u32]; 6] = [&[1], &[2], &[3], &[1, 4], &[], &[4, 5]];
        assert_eq!(ask(&calls, &[]), [false, true, true, true, false, true]);
    }

    #[test]
    fn unknown_code_counts_for_all_that_lead_to_it() {
        let calls: [&[u32]; 5] = [&[1, 3], &[2], &[], &[], &[0]];
        assert_eq!(ask(&calls, &[2]), [true, true, true, false, true]);
        // Two rings joined later, asked from the last one first.
        let calls: [&[u32]; 4] = [&[1], &[0, 2], &[3], &[2]];
        assert_eq!(ask(&calls, &[3]), [true; 4]);
    }

    #[test]
    fn what_is_run_back_is_what_is_in_one_ring() {
        let calls: [&[u32]; 4] = [&[1, 2], &[0], &[3], &[]];
        let runs = |n: Node| match n {
            Node::Fn(d) => Runs {
                other: false,
                calls: (calls[d.0 as usize].iter())
                    .map(|&c| Node::Fn(DefId(c)))
                    .collect(),
            },
            Node::Fit(_) => Runs::default(),
        };
        let mut rings = Rings::default();
        let f = |i| Node::Fn(DefId(i));
        assert!(rings.runs_back(f(1), f(0), &runs));
        assert!(!rings.runs_back(f(2), f(0), &runs));
    }
}

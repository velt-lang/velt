//! The graph's edges forward: where the values of each node flow. The graph itself has them backward
//! ([`Graph::srcs`]). Built once from the whole graph, which is large, and added to: wiring the calls through function
//! values (`super::wire`) goes over the graph in rounds, each of which adds a few.

use rustc_hash::FxHashMap;

use super::Graph;

/// See the module docs.
pub(in crate::ownership::local_async) struct Edges {
    /// Those there were when it was built: of node `n`, at `next[start[n]..start[n + 1]]`.
    start: Vec<u32>,
    next: Vec<u32>,
    /// Those added since.
    more: FxHashMap<u32, Vec<u32>>,
}

impl Edges {
    /// Along [`Graph::srcs`], and from a closure's capture back to the variable it holds, which the closure may
    /// assign through it (a cell, `crate::moves`).
    pub fn of(g: &Graph) -> Edges {
        let n = g.nodes.len();
        let mut start = vec![0u32; n + 1];
        for srcs in &g.srcs {
            for &(s, _) in srcs {
                start[s + 1] += 1;
            }
        }
        for &i in g.captures.values().flatten() {
            start[i + 1] += g.srcs[i].len() as u32;
        }
        for i in 0..n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut next = vec![0u32; start[n] as usize];
        let mut put = |from: usize, to: usize| {
            next[fill[from] as usize] = to as u32;
            fill[from] += 1;
        };
        for (m, srcs) in g.srcs.iter().enumerate() {
            srcs.iter().for_each(|&(s, _)| put(s, m));
        }
        for &i in g.captures.values().flatten() {
            g.srcs[i].iter().for_each(|&(o, _)| put(i, o));
        }
        let more = FxHashMap::default();
        Edges { start, next, more }
    }

    /// `to`, no capture of a closure, gets the values of `from` too.
    pub fn add(&mut self, from: usize, to: usize) {
        self.more.entry(from as u32).or_default().push(to as u32);
    }

    /// Where the values of `n` flow.
    pub fn from(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        // (A node made since has none but those added.)
        let built = match n + 1 < self.start.len() {
            true => self.start[n] as usize..self.start[n + 1] as usize,
            false => 0..0,
        };
        let more = self.more.get(&(n as u32)).into_iter().flatten();
        self.next[built].iter().chain(more).map(|&t| t as usize)
    }

    /// Are they those `g` has now?
    pub fn are_of(&self, g: &Graph) -> bool {
        let now = Edges::of(g);
        let sorted = |e: &Edges, n: usize| {
            let mut all: Vec<usize> = e.from(n).collect();
            all.sort_unstable();
            all
        };
        (0..g.nodes.len()).all(|n| sorted(self, n) == sorted(&now, n))
    }
}

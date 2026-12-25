//! Answers of the form "it holds of a function when it holds of its body and of every function it
//! calls", kept per function (quiet.rs, plain_tuples.rs, track_caller.rs). Functions that call each
//! other in a circle have one answer: it holds of all of them, or, where one body or a call out of
//! the circle says no, of none that reaches it.
//!
//! So the answer doesn't depend on which of them is asked about first. Taking a function met again
//! for a no, as is simpler, gives another answer from each start, and code that depends on the
//! order functions are lowered in.
//!
//! A function met again while it is worked out is taken to hold, and what was found with its help
//! waits ([`Cyclic::waiting`]) until the outermost function it was found with is settled (Tarjan's
//! strongly connected components).

use std::hash::Hash;

use rustc_hash::FxHashMap;

pub(super) struct Cyclic<K> {
    known: FxHashMap<K, bool>,
    /// The functions being worked out, outermost first.
    open: Vec<Open<K>>,
    /// The number of each of them and of each waiting one, in the order they were begun. Not a place in
    /// `open`: another function has it once this one waits.
    number: FxHashMap<K, usize>,
    begun: usize,
    /// Those that hold if the open ones they reached do.
    waiting: Vec<K>,
}

struct Open<K> {
    of: K,
    number: usize,
    /// The lowest number its answer needs so far: its own, or that of one before it, which is open or
    /// waits for one that is.
    needs: usize,
    /// How many waited when it was begun: those after were found for it.
    waited: usize,
}

impl<K> Default for Cyclic<K> {
    fn default() -> Self {
        Cyclic {
            known: FxHashMap::default(),
            open: vec![],
            number: FxHashMap::default(),
            begun: 0,
            waiting: vec![],
        }
    }
}

impl<K: Copy + Eq + Hash> Cyclic<K> {
    /// Whether it holds of `k`, when that is known or `k` is being worked out; `None` begins to
    /// work it out: ask for what it calls, then [`Self::end`].
    pub(super) fn begin(&mut self, k: K) -> Option<bool> {
        if let Some(&holds) = self.known.get(&k) {
            return Some(holds);
        }
        if let Some(&at) = self.number.get(&k) {
            if let Some(o) = self.open.last_mut() {
                o.needs = o.needs.min(at);
            }
            return Some(true);
        }
        let number = self.begun;
        self.begun += 1;
        self.number.insert(k, number);
        self.open.push(Open {
            of: k,
            number,
            needs: number,
            waited: self.waiting.len(),
        });
        None
    }

    /// The one begun last holds as far as its body and what it calls say (`holds`). Its answer:
    /// final, unless one before it is still open that it needs.
    pub(super) fn end(&mut self, holds: bool) -> bool {
        let Some(Open {
            of,
            number,
            needs,
            waited,
        }) = self.open.pop()
        else {
            super::ice("an answer that was not begun");
        };
        if holds && needs < number {
            // As good as the ones before it.
            self.waiting.push(of);
            if let Some(o) = self.open.last_mut() {
                o.needs = o.needs.min(needs);
            }
            return true;
        }
        // Those found with its help reach it, themselves or through one still open that led to it:
        // they hold when it does.
        for k in self.waiting.drain(waited..).chain([of]) {
            self.number.remove(&k);
            self.known.insert(k, holds);
        }
        holds
    }

    /// What is known, each once.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&K, &bool)> {
        self.known.iter()
    }

    /// Forgets the answers of those `keep` doesn't want.
    pub(super) fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.known.retain(|k, _| keep(k));
    }
}

#[cfg(test)]
mod tests {
    use super::Cyclic;

    /// Which functions hold where `calls` has what each calls and `no` those whose body says no,
    /// after its first `late` calls, asked in the order `ask`.
    fn answers(calls: &[Vec<usize>], no: &[usize], late: usize, ask: &[usize]) -> Vec<bool> {
        struct Graph<'a>(&'a [Vec<usize>], &'a [usize], usize);
        fn holds(c: &mut Cyclic<usize>, g: &Graph, f: usize) -> bool {
            if let Some(known) = c.begin(f) {
                return known;
            }
            let no = g.1.contains(&f);
            let asked = if no { g.2 } else { usize::MAX };
            let h = g.0[f].iter().take(asked).all(|&f| holds(c, g, f));
            c.end(h && !no)
        }
        let mut c = Cyclic::default();
        for &f in ask {
            holds(&mut c, &Graph(calls, no, late), f);
        }
        assert!(c.open.is_empty() && c.waiting.is_empty() && c.number.is_empty());
        (0..calls.len()).map(|f| c.known[&f]).collect()
    }

    /// Those that reach no function of `no`.
    fn wanted(calls: &[Vec<usize>], no: &[usize]) -> Vec<bool> {
        let reaches = |f: usize| {
            let (mut seen, mut work) = (vec![false; calls.len()], vec![f]);
            while let Some(f) = work.pop() {
                if !std::mem::replace(&mut seen[f], true) {
                    work.extend(&calls[f]);
                }
            }
            no.iter().any(|&n| seen[n])
        };
        (0..calls.len()).map(|f| !reaches(f)).collect()
    }

    /// 0 calls 2, which waits for it with 3, then 1, which meets 3: 1 waits as well, for 0 refuses.
    #[test]
    fn one_that_meets_a_waiting_one_waits_too() {
        let calls = [vec![2, 1], vec![3], vec![0, 3], vec![2]];
        assert_eq!(answers(&calls, &[0], 2, &[0, 1, 2, 3]), [false; 4]);
        assert_eq!(answers(&calls, &[], 0, &[0, 1, 2, 3]), [true; 4]);
    }

    /// Whatever the order, and whenever a body refuses.
    #[test]
    fn the_order_of_the_questions_changes_no_answer() {
        // Numbers without a crate (xorshift).
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 33) as usize % n
        };
        for _ in 0..60_000 {
            let n = 2 + below(5);
            let calls: Vec<Vec<usize>> = (0..n)
                .map(|_| (0..below(4)).map(|_| below(n)).collect())
                .collect();
            let no: Vec<usize> = (0..below(3)).map(|_| below(n)).collect();
            let late = below(4);
            let mut ask: Vec<usize> = (0..n).collect();
            for i in (1..n).rev() {
                ask.swap(i, below(i + 1));
            }
            assert_eq!(
                answers(&calls, &no, late, &ask),
                wanted(&calls, &no),
                "{calls:?} without {no:?} after {late} calls, asked {ask:?}"
            );
        }
    }
}

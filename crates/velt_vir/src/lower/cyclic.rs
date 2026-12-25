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
    /// The place in `open` of each of them; of each waiting one, the outermost it waits for.
    place: FxHashMap<K, usize>,
    /// Those that hold if the open ones they reached do.
    waiting: Vec<K>,
}

struct Open<K> {
    of: K,
    /// The outermost open function its answer needs so far: itself, or one before it.
    needs: usize,
    /// How many waited when it was begun: those after were found for it.
    waited: usize,
}

impl<K> Default for Cyclic<K> {
    fn default() -> Self {
        Cyclic {
            known: FxHashMap::default(),
            open: vec![],
            place: FxHashMap::default(),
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
        if let Some(&at) = self.place.get(&k) {
            if let Some(o) = self.open.last_mut() {
                o.needs = o.needs.min(at);
            }
            return Some(true);
        }
        let at = self.open.len();
        self.place.insert(k, at);
        self.open.push(Open {
            of: k,
            needs: at,
            waited: self.waiting.len(),
        });
        None
    }

    /// The one begun last holds as far as its body and what it calls say (`holds`). Its answer:
    /// final, unless one before it is still open that it needs.
    pub(super) fn end(&mut self, holds: bool) -> bool {
        let Some(Open { of, needs, waited }) = self.open.pop() else {
            super::ice("an answer that was not begun");
        };
        let at = self.open.len();
        if holds && needs < at {
            // As good as the ones before it: whoever asks for it needs what it needs.
            self.place.insert(of, needs);
            self.waiting.push(of);
            if let Some(o) = self.open.last_mut() {
                o.needs = o.needs.min(needs);
            }
            return true;
        }
        // Those found with its help reach it: they hold when it does.
        for k in self.waiting.drain(waited..).chain([of]) {
            self.place.remove(&k);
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
    /// asked in the order `ask`.
    fn answers(calls: &[&[usize]], no: &[usize], ask: &[usize]) -> Vec<bool> {
        fn holds(c: &mut Cyclic<usize>, calls: &[&[usize]], no: &[usize], f: usize) -> bool {
            if let Some(known) = c.begin(f) {
                return known;
            }
            let h = !no.contains(&f) && calls[f].iter().all(|&g| holds(c, calls, no, g));
            c.end(h)
        }
        let mut c = Cyclic::default();
        for &f in ask {
            holds(&mut c, calls, no, f);
        }
        assert!(c.open.is_empty() && c.waiting.is_empty() && c.place.is_empty());
        (0..calls.len()).map(|f| c.known[&f]).collect()
    }

    /// It holds of those that reach no function of `no`, whatever the order.
    #[test]
    fn the_order_of_the_questions_changes_no_answer() {
        // A generator without a crate: every graph of four functions from its bits.
        for graph in 0..1u32 << 16 {
            // One in seven, with every set of refusals of one or no function.
            if graph % 7 != 3 {
                continue;
            }
            let calls: Vec<Vec<usize>> = (0..4)
                .map(|f| (0..4).filter(|g| graph >> (f * 4 + g) & 1 == 1).collect())
                .collect();
            let calls: Vec<&[usize]> = calls.iter().map(Vec::as_slice).collect();
            for refused in 0..5 {
                let no: Vec<usize> = (0..4).filter(|f| *f == refused).collect();
                let reaches = |f: usize| {
                    let (mut seen, mut work) = ([false; 4], vec![f]);
                    while let Some(f) = work.pop() {
                        if !std::mem::replace(&mut seen[f], true) {
                            work.extend(calls[f]);
                        }
                    }
                    no.iter().any(|&n| seen[n])
                };
                let want: Vec<bool> = (0..4).map(|f| !reaches(f)).collect();
                for ask in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
                    assert_eq!(
                        answers(&calls, &no, &ask),
                        want,
                        "{calls:?} without {no:?}, asked {ask:?}"
                    );
                }
            }
        }
    }
}

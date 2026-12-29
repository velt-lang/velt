//! The answers of a program in which some functions are other, made again for those that reach one alone
//! (`ownership::exclusive::again`).

use rustc_hash::{FxHashMap, FxHashSet};

use super::{captures, is_closure, part_of, Calls, Edge, Param, Part, ValueParams};
use crate::hir::{DefId, FnDef};
use crate::ownership::exclusive::again::{put_back, taken, Were};
use crate::replaced_holders::member;

/// Of [`ValueParams`], what it said of some functions.
pub(crate) struct Taken {
    bits: Were<u64>,
    params: Were<usize>,
    parts: Were<Part>,
}

impl ValueParams {
    /// Makes these the answers of the program in which the functions `fns` are other or reach one that
    /// is (`gone`: the same as a set, and any that is no more), and every other function is what it was and names none
    /// of `fns`; and what they were. `None`, and nothing of these another: where a function outside
    /// `fns` may be answered otherwise too.
    pub(crate) fn solve_again<'a>(
        &mut self,
        fns: &[(DefId, &FnDef)],
        gone: &FxHashSet<DefId>,
        calls: &dyn Calls<'a>,
    ) -> Option<Taken> {
        let was = Taken {
            bits: taken(&mut self.bits, gone),
            params: taken(&mut self.params, gone),
            parts: taken(&mut self.parts, gone),
        };
        let captures = captures(fns);
        let mut callers: FxHashMap<DefId, Vec<&Edge>> = FxHashMap::default();
        let parts: Vec<(DefId, Part)> = (fns.iter())
            .map(|&(d, f)| (d, part_of(d, f, calls, &captures)))
            .collect();
        let is_of: FxHashSet<DefId> = fns.iter().map(|(d, _)| *d).collect();
        self.params
            .extend(fns.iter().map(|(d, f)| (*d, f.params.len())));
        for (d, part) in &parts {
            self.ctors.extend(part.ctors.iter().copied());
            let mut bits = part.direct;
            for (callee, e) in &part.edges {
                match is_of.contains(callee) {
                    true => callers.entry(*callee).or_default().push(e),
                    false if self.passes(*callee, e) => bits |= e.bits,
                    false => {}
                }
            }
            for (name, e) in &part.methods {
                let from_end = self.methods.get(name).copied().unwrap_or(0);
                if matches!(e.param, Param::FromEnd(k) if k < 64 && from_end >> k & 1 == 1) {
                    bits |= e.bits;
                }
            }
            if bits != 0 {
                self.bits.insert(*d, bits);
            }
        }
        let mut work: Vec<DefId> = parts.iter().map(|(d, _)| *d).collect();
        while let Some(d) = work.pop() {
            for e in callers.get(&d).into_iter().flatten() {
                let had = self.bits.get(&e.caller).copied().unwrap_or(0);
                if self.passes(d, e) && had | e.bits != had {
                    self.bits.insert(e.caller, had | e.bits);
                    work.push(e.caller);
                }
            }
        }
        // A method is asked for by its name too, from anywhere: its answers must be what they were,
        // and by its own body alone, so that none of them comes from who asks.
        let names: FxHashMap<DefId, &str> =
            fns.iter().map(|(d, f)| (*d, member(&f.name))).collect();
        let had: FxHashMap<DefId, (Option<u64>, Option<usize>)> = (was.bits.iter())
            .zip(&was.params)
            .map(|((d, bits), (_, n))| (*d, (*bits, *n)))
            .collect();
        let holds = parts.iter().all(|(d, part)| {
            let bits = self.bits.get(d).copied();
            let (had, params) = had.get(d).copied().unwrap_or_default();
            let name = names[d];
            if bits.is_none() && had.is_none() || is_closure(name) {
                return true;
            }
            let chosen = self.chosen.contains(name) || parts.iter().any(|(_, p)| p.chooses(name));
            bits == had
                && self.params.get(d).copied() == params
                && (!chosen || bits == Some(part.direct))
        });
        // One that is no more has no name to go by.
        let holds =
            holds && (gone.iter().filter(|d| !is_of.contains(d))).all(|d| had[d].0.is_none());
        let empty = Part::default();
        self.parts
            .extend(parts.into_iter().filter(|(_, p)| *p != empty));
        match holds {
            true => Some(was),
            false => {
                self.put_back(was);
                None
            }
        }
    }

    /// Does what `e` passes on reach a function value in `callee`?
    fn passes(&self, callee: DefId, e: &Edge) -> bool {
        let count = self.params.get(&callee).copied().unwrap_or(0);
        let i = match e.param {
            Param::At(i) => Some(i),
            Param::FromEnd(k) => count.checked_sub(k + 1),
        };
        let bits = self.bits.get(&callee).copied().unwrap_or(0);
        i.is_some_and(|i| i < 64 && bits >> i & 1 == 1)
    }

    /// Puts `was` back, for what is here now of the functions it is of.
    pub(crate) fn put_back(&mut self, was: Taken) {
        put_back(&mut self.bits, was.bits);
        put_back(&mut self.params, was.params);
        put_back(&mut self.parts, was.parts);
    }

    /// Where these answers aren't those of `whole`, but for constructors nobody calls any more, and by
    /// name for methods alone.
    pub(crate) fn differs(&self, whole: &ValueParams) -> Option<String> {
        fn other<
            K: Clone + Eq + std::hash::Hash + std::fmt::Debug,
            V: PartialEq + std::fmt::Debug,
        >(
            what: &str,
            (is, whole): (&FxHashMap<K, V>, &FxHashMap<K, V>),
            leave: impl Fn(&K) -> bool,
        ) -> Option<String> {
            let k =
                (is.keys().chain(whole.keys())).find(|k| !leave(k) && is.get(k) != whole.get(k))?;
            let (is, whole) = (is.get(k), whole.get(k));
            Some(format!(
                "{k:?} {what} {is:?}, by the whole program {whole:?}"
            ))
        }
        let gone = |class: &DefId| !whole.ctors.contains_key(class);
        other("gives a function value", (&self.bits, &whole.bits), |_| {
            false
        })
        .or_else(|| other("has params", (&self.params, &whole.params), |_| false))
        .or_else(|| {
            let methods = (&self.methods, &whole.methods);
            other("gives a function value", methods, |n| is_closure(n))
        })
        .or_else(|| other("is made by", (&self.ctors, &whole.ctors), gone))
    }
}

impl Part {
    fn chooses(&self, name: &str) -> bool {
        self.methods.iter().any(|(n, _)| n == name)
    }
}

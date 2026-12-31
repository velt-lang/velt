//! [`ValueParams`] of a program in which a few functions are other than in the one they are known of.
//!
//! What a function's params reach is asked of its body and of those it calls, never of its callers. So where the
//! functions given are all that are other, with all that reach one, the rest keep their answers, and these are
//! found among themselves.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::{captures, member, part_of, Calls, Param, Part, ValueParams};
use crate::hir::{DefId, FnDef};

impl ValueParams {
    /// The answers of a program in which `fns`, with the closures of each, are the functions that are other
    /// than in `kept`'s and those that reach one. `None`: over the whole program, as what is known of the
    /// methods of a name, which any function may call, may be another. `method`: is there one of that name?
    pub(crate) fn again<'a>(
        kept: &Rc<ValueParams>,
        fns: &[(DefId, &FnDef)],
        calls: &dyn Calls<'a>,
        method: impl Fn(&str) -> bool,
    ) -> Option<ValueParams> {
        let captures = captures(fns);
        let mut out = ValueParams {
            params: fns.iter().map(|(d, f)| (*d, f.params.len())).collect(),
            ..ValueParams::default()
        };
        let parts: Vec<(DefId, Part)> = (fns.iter())
            .map(|&(d, f)| (d, part_of(d, f, calls, &captures)))
            .collect();
        for (d, part) in &parts {
            out.bits.insert(*d, part.direct);
            out.ctors.extend(part.ctors.iter().copied());
        }
        let bit = |bits: u64, count: usize, param: &Param| {
            let at = match param {
                Param::At(i) => Some(*i),
                Param::FromEnd(k) => count.checked_sub(k + 1),
            };
            at.is_some_and(|i| i < 64 && bits >> i & 1 == 1)
        };
        let mut callers: FxHashMap<DefId, Vec<_>> = FxHashMap::default();
        for (_, part) in &parts {
            for (callee, e) in &part.edges {
                if out.params.contains_key(callee) {
                    callers.entry(*callee).or_default().push(e);
                    continue;
                }
                let bits = kept.bits.get(callee).copied().unwrap_or(0);
                let count = kept.params.get(callee).copied().unwrap_or(0);
                if bit(bits, count, &e.param) {
                    *out.bits.entry(e.caller).or_default() |= e.bits;
                }
            }
            for (name, e) in &part.methods {
                // Counted from the end, whichever of them it is.
                let Param::FromEnd(k) = e.param else {
                    return None;
                };
                let bits = kept.methods.get(name.as_str()).copied().unwrap_or(0);
                if k < 64 && bits >> k & 1 == 1 {
                    *out.bits.entry(e.caller).or_default() |= e.bits;
                }
            }
        }
        let mut work: Vec<DefId> = out.bits.keys().copied().collect();
        while let Some(d) = work.pop() {
            let (bits, count) = (out.bits[&d], out.params.get(&d).copied().unwrap_or(0));
            for e in callers.get(&d).into_iter().flatten() {
                let was = out.bits.entry(e.caller).or_default();
                if bit(bits, count, &e.param) && *was | e.bits != *was {
                    *was |= e.bits;
                    work.push(e.caller);
                }
            }
        }
        // A method's own answer is part of what is known of its name.
        let other = |(d, f): &&(DefId, &FnDef)| {
            let was = kept.bits.get(d).copied().unwrap_or(0);
            let same = out.bits[d] == was && kept.params.get(d) == Some(&f.params.len());
            !same && method(member(&f.name))
        };
        // One that held only through itself would hold still.
        let through_itself = |name: &str| {
            (fns.iter()).any(|(d, f)| {
                out.bits[d] | kept.bits.get(d).copied().unwrap_or(0) != 0 && member(&f.name) == name
            })
        };
        let asked = || parts.iter().flat_map(|(_, p)| &p.methods);
        if fns.iter().any(|x| other(&x)) || asked().any(|(name, _)| through_itself(name)) {
            return None;
        }
        out.kept = Some(kept.clone());
        Some(out)
    }
}

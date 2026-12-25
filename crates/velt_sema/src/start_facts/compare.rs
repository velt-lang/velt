//! What a program's bodies say after an edit against what they said before ([`Said`]): the same, or all
//! of it and more.

use rustc_hash::FxHashMap;

use super::says::{digest, Item, Says};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId};
use crate::units::codec::{Codec, Reader, Writer};

/// What the bodies say of a check that is done: what a check that starts from it compares with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Said {
    /// Of each body, its name and what it says but for calls of `quiet`, in order.
    bodies: Vec<(String, Vec<u64>)>,
    /// The functions called that never throw.
    quiet: Vec<u64>,
}

impl Codec for Said {
    fn enc(&self, w: &mut Writer) {
        self.bodies.enc(w);
        self.quiet.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        Said {
            bodies: Codec::dec(r),
            quiet: Codec::dec(r),
        }
    }
}

/// How what is said now is to what was said.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Now {
    Same,
    /// All that was said is, and more, which takes nothing away ([`Item::adds`]).
    More,
    /// The same, but some of what is new may take away.
    Against,
    Less,
}

impl Says {
    /// With the errors of every function known.
    pub(super) fn done(&self, cx: &Ctx) -> Said {
        let never = |d: &DefId| {
            let throws = cx.try_fn(*d).map(|_| match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => f.throws,
                _ => Some(cx.ty.error),
            });
            throws.is_some_and(|t| t.is_none_or(|t| t == cx.ty.never))
        };
        let quiet = self.callees.iter().filter(|c| c.1.iter().all(never));
        let mut quiet: Vec<u64> = quiet.map(|c| *c.0).collect();
        quiet.sort_unstable();
        let bodies = (self.bodies.iter())
            .map(|(name, items)| {
                let said = items.iter().filter(|i| counts(&quiet, i));
                (name.clone(), said.map(|i| i.digest).collect())
            })
            .collect();
        Said { bodies, quiet }
    }

    /// Against what those of `was` said.
    pub(super) fn now(&self, was: &Said) -> Now {
        if !was.quiet.iter().all(|c| self.callees.contains_key(c)) {
            return Now::Less;
        }
        // In order, body by body.
        let said = |items: &[Item]| -> Vec<u64> {
            let said = items.iter().filter(|i| counts(&was.quiet, i));
            said.map(|i| i.digest).collect()
        };
        let same = self.bodies.len() == was.bodies.len()
            && (self.bodies.iter().zip(&was.bodies)).all(|(n, w)| n.0 == w.0 && said(&n.1) == w.1);
        if same {
            return Now::Same;
        }
        // As often as it was, by a body of that name: closures are told apart by what they say only.
        let mut left: FxHashMap<(u64, u64), u32> = FxHashMap::default();
        for (name, items) in &was.bodies {
            let name = digest(name);
            for i in items {
                *left.entry((name, *i)).or_default() += 1;
            }
        }
        let mut takes = false;
        for (name, items) in &self.bodies {
            let name = digest(name);
            for i in items.iter().filter(|i| counts(&was.quiet, i)) {
                match left.get_mut(&(name, i.digest)).filter(|n| **n > 0) {
                    Some(n) => *n -= 1,
                    None => takes |= !i.adds,
                }
            }
        }
        match left.values().all(|n| *n == 0) {
            true if takes => Now::Against,
            true => Now::More,
            false => Now::Less,
        }
    }
}

/// Is `i` said, where the functions of `quiet` never throw?
fn counts(quiet: &[u64], i: &Item) -> bool {
    i.callee.is_none_or(|c| quiet.binary_search(&c).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bodies `(name, what they say)`; what is said from 100 on may take away.
    fn now(was: &[(&str, &[u64])], now: &[(&str, &[u64])]) -> Now {
        let item = |d: &u64| Item {
            digest: *d,
            callee: None,
            adds: *d < 100,
        };
        let mut says = Says::default();
        for (n, items) in now {
            let items = items.iter().map(item).collect();
            says.bodies.push((n.to_string(), items));
        }
        let bodies = was.iter().map(|(n, i)| (n.to_string(), i.to_vec()));
        says.now(&Said {
            bodies: bodies.collect(),
            quiet: vec![],
        })
    }

    #[test]
    fn what_is_said_besides_is_more_and_what_is_missing_less() {
        let was: &[(&str, &[u64])] = &[("f", &[1, 2, 2]), ("g", &[3])];
        for (is, want) in [
            (was, Now::Same),
            (&[("f", &[1, 4, 2, 2]), ("g", &[3])], Now::More),
            (&[("f", &[1, 2, 2]), ("h", &[5]), ("g", &[3])], Now::More),
            (&[("f", &[1, 2, 2, 100]), ("g", &[3])], Now::Against),
            // Once is not twice, and another function's is not this one's.
            (&[("f", &[1, 2, 5]), ("g", &[3])], Now::Less),
            (&[("f", &[1, 2, 2, 3]), ("g", &[])], Now::Less),
            (&[("f", &[1, 2, 2])], Now::Less),
        ] {
            assert_eq!(now(was, is), want, "{is:?}");
        }
    }
}

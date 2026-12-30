//! What each function says of the generic code it calls and the types it uses, for the checks that carry what a
//! generic definition needs to all that instantiate it (`crate::record_keys`, `crate::struct_tuples`,
//! `crate::undefined_args`).
//!
//! Such a check goes down one graph: a function needs what the generic code it calls needs, at the types it
//! calls it with. Where the program says the same calls and types, though other functions may say them, the
//! graph is the same but for what runs which concrete call, and so is what is found: nothing, in a
//! program without errors.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::{About, Counted, Fact, Known, Names};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};
use crate::inst_sites::{collect_of, ParamCall, Uses};
use crate::interface::Named;

/// What the functions of a kept check say. A list for each would be some 50 numbers a function: of what one
/// says only the number for all of it is kept, and it is asked again of the kept body.
pub(crate) struct Calls {
    said: FxHashMap<DefId, u64>,
    counted: Counted,
    pub(crate) known: Rc<Known>,
}

impl Calls {
    pub(crate) fn of(cx: &Ctx, uses: &[(DefId, Uses)]) -> Calls {
        let mut known = Known::default();
        let mut said = FxHashMap::default();
        let mut counted = Counted::default();
        for (d, u) in uses {
            let facts = facts(cx, *d, u, &mut known);
            said.insert(*d, hash_of(&facts));
            counted.add(&facts);
        }
        Calls {
            said,
            counted,
            known: Rc::new(known),
        }
    }

    /// Why the program says something else of calls and types now that the functions `asked` may be others;
    /// `kept`: a function as the kept check had it.
    pub(crate) fn news(
        &self,
        cx: &mut Ctx,
        asked: &[DefId],
        kept: impl Fn(DefId) -> Option<Def>,
    ) -> Option<&'static str> {
        let units: FxHashSet<DefId> = asked.iter().copied().collect();
        let mut known = Known::over(self.known.clone());
        let mut say = |cx: &mut Ctx| -> FxHashMap<DefId, Vec<Fact>> {
            let uses = collect_of(cx, true, &units);
            let of = uses.iter().map(|(d, u)| (*d, facts(cx, *d, u, &mut known)));
            of.collect()
        };
        let now = say(cx);
        let mut is: Vec<(DefId, Option<Def>)> = vec![];
        for d in &units {
            is.push((*d, std::mem::replace(&mut cx.defs[d.0 as usize], kept(*d))));
        }
        let was = say(cx);
        for (d, def) in is {
            cx.defs[d.0 as usize] = def;
        }
        if was.len() != now.len() || was.keys().any(|d| !now.contains_key(d)) {
            return Some("a function that wasn't there");
        }
        // What was made of the kept body after the modes: seen by the number for all of it.
        let as_said = |(d, facts): (&DefId, &Vec<Fact>)| self.said.get(d) == Some(&hash_of(facts));
        if !was.iter().all(as_said) {
            return Some("a body that was another when it was asked");
        }
        let edited = was.iter().map(|(d, was)| (&**was, &*now[d]));
        self.counted.news(edited, |_| true).map(About::words)
    }
}

fn hash_of(facts: &[Fact]) -> u64 {
    let mut s = DefaultHasher::new();
    facts.hash(&mut s);
    s.finish()
}

/// What `d` says, whose uses are `u`: in order and each once.
///
/// What mentions `d`'s type parameters is about `d`, and which closures it makes is its own.
/// (Not its signature: a reload that changes one is refused before, `crate::kept_reload`.)
fn facts(cx: &Ctx, d: DefId, u: &Uses, known: &mut Known) -> Vec<Fact> {
    let Uses {
        types,
        calls,
        guards,
        closures,
        closure_guards,
        converts,
        dyn_calls: _, // Made of `types`, by the classes of the program.
        param_calls,
    } = u;
    let mut n = Names::new(cx, known);
    let mut out = vec![];
    let mut say = |about: About, what: &dyn Fn(&mut Names, &mut DefaultHasher)| {
        let mut s = DefaultHasher::new();
        what(&mut n, &mut s);
        out.push(about.fact(s.finish()));
    };
    let within = |ts: &[TyId]| (ts.iter().any(|t| cx.ty.mentions_param(*t))).then_some(d);
    let whose = |n: &mut Names, ts: &[TyId]| within(ts).map(|d| n.def(d));
    for (t, _) in types {
        say(About::Typed, &|n, s| {
            (0u8, whose(n, &[*t]), n.ty(*t)).hash(s)
        });
    }
    for (from, to, _) in converts {
        say(About::Typed, &|n, s| {
            (1u8, whose(n, &[*from, *to]), n.ty(*from), n.ty(*to)).hash(s)
        });
    }
    for ((callee, targs, _), guard) in calls.iter().zip(guards) {
        say(About::Called, &|n, s| {
            (0u8, whose(n, targs), n.def(*callee), n.tys(targs), guard).hash(s)
        });
    }
    for (c, guard) in closures.iter().zip(closure_guards) {
        say(About::Made, &|n, s| (n.def(d), n.def(*c), guard).hash(s));
    }
    for (call, _) in param_calls {
        let ParamCall {
            recv,
            iface,
            slot,
            margs,
        } = call;
        say(About::Called, &|n, s| {
            let whose = whose(n, &[*recv]).or(whose(n, margs));
            (1u8, whose, n.ty(*recv), n.def(*iface), slot, n.tys(margs)).hash(s)
        });
    }
    out.sort_unstable();
    out.dedup();
    out
}

//! Whether the graph shows every call that may give a function its type arguments
//! ([`AllCalls::known`]): then what a local of a generic type holds is told by `instances`, and a
//! function without calls holds nothing. Not where the function, or one that calls it with type
//! parameters of its own, is used as a value (also made an `any`), may be reached by a dispatched
//! call, or is a method of an object that may be in a dynamic value: `(o as any).go(f)` names
//! no type arguments.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, TyId};

use super::dynamic_classes::in_dynamic_values;
use super::graph::Graph;
use super::{outermost, types};

/// What the questions have in common, found when one needs it.
#[derive(Default)]
pub(super) struct AllCalls {
    below: Option<FxHashMap<DefId, Vec<DefId>>>,
    /// The classes of which an object may be in a dynamic value; `None` in it: any class.
    dynamic: Option<Option<FxHashSet<DefId>>>,
    known: FxHashMap<DefId, bool>,
}

impl AllCalls {
    /// Does the graph show every call that may say what the type parameters in function `f` are?
    pub(super) fn known(&mut self, cx: &mut Ctx, g: &Graph, f: DefId) -> bool {
        let first = outermost(g, f);
        if let Some(&known) = self.known.get(&first) {
            return known;
        }
        let (mut work, mut seen) = (vec![first], FxHashSet::default());
        let mut known = true;
        while let Some(f) = work.pop() {
            if !seen.insert(f) {
                continue;
            }
            if !self.only_named(cx, g, f) {
                known = false;
                break;
            }
            // Who passes type parameters on, of the function and of its class.
            let of_class = self.makers(cx, g, f);
            let sites = g.insts.get(&f).into_iter().flatten().chain(&of_class);
            let open = sites.filter(|(_, args)| args.iter().any(|&t| types::mentions_param(cx, t)));
            work.extend(open.map(|(caller, _)| outermost(g, *caller)));
        }
        self.known.insert(first, known);
        known
    }

    /// Does `f` run only where a call names it?
    fn only_named(&mut self, cx: &mut Ctx, g: &Graph, f: DefId) -> bool {
        let dispatched = g.dispatched.binary_search_by_key(&f.0, |d| d.0).is_ok();
        if dispatched || g.held.referenced.contains(&f) {
            return false;
        }
        let Some((kind, owner)) = cx.try_fn(f).map(|i| (i.kind, i.owner)) else {
            return false;
        };
        match (kind, owner) {
            (FnKind::Free | FnKind::Static | FnKind::Ctor, _) => true,
            (FnKind::Method, Some(class)) => {
                // What holds a lock is no `any` (`body/expr/dynamic.rs`), nor is an object of a class
                // below, which has the lock too.
                let of = match &cx.defs[f.0 as usize] {
                    Some(Def::Fn(f)) => f.self_ty,
                    _ => None,
                };
                of.is_some_and(|t| cx.holds_visible_lock(t)) || !self.may_be_dynamic(cx, g, class)
            }
            _ => false,
        }
    }

    fn may_be_dynamic(&mut self, cx: &mut Ctx, g: &Graph, class: DefId) -> bool {
        if self.dynamic.is_none() {
            let below = self.below.get_or_insert_with(|| types::subclass_map(cx));
            self.dynamic = Some(in_dynamic_values(cx, g, below).and_then(|h| h.all()));
        }
        let held = self.dynamic.iter().flatten().next();
        // An object of a class below has the method too, and is in the set with its own class.
        let below = self.below.get_or_insert_with(|| types::subclass_map(cx));
        let mut line = below.get(&class).into_iter().flatten().chain([&class]);
        held.is_none_or(|h| line.any(|c| h.contains(c)))
    }

    /// Where the objects of `f`'s class, and of those below it, are made.
    fn makers(&mut self, cx: &mut Ctx, g: &Graph, f: DefId) -> Vec<(DefId, Vec<TyId>)> {
        let Some(class) = cx.try_fn(f).and_then(|i| i.owner) else {
            return vec![];
        };
        let below = self.below.get_or_insert_with(|| types::subclass_map(cx));
        let line = below.get(&class).into_iter().flatten().chain([&class]);
        line.flat_map(|c| g.news.get(c).into_iter().flatten().cloned())
            .collect()
    }
}

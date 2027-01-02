//! A function that a task gets by something else than its name (#7754): in an object, a list or a `Map`, through
//! another function, as an argument of the spawned call, or from one that makes it:
//!
//! ```text
//! const o = { get: () => b.id };
//! const t = spawn(async () => { await sleep(1); return o.get(); });
//! b.id = 5; // `o.get()` reads the old `b.id` in the task
//! ```
//!
//! The task's copy of what has the function has a copy of what that captured. That it is called there isn't
//! always certain, so a change is a warning, where what has it is certain to be called after the task has waited.
//! Followed is only what is written out ([`Body::in_value`]) and stays as it was; of anything else nothing is said.

use super::super::body::InitOf;
use super::super::flow::{member, At};
use super::super::keys::{self, Key};
use super::super::touched::container;
use super::installed::By;
use super::*;

/// A function in something, and where in it.
type Carried = (DefId, At);

impl Body<'_, '_> {
    /// Warns of changes after the `spawn` of `p` at `at` that functions the task gets so miss.
    pub(super) fn carried(&mut self, p: &Expr, at: Span) {
        let mut fns: Vec<DefId> = vec![];
        match &unshared(p).kind {
            E::Closure(k) => {
                for (l, (_, inner)) in self.captured_by(*k) {
                    // What a function in a `const` reads itself is an error (`through`).
                    // (Not in one of type `any`.)
                    let ty = self.f.body.locals[l.0 as usize].ty;
                    let named = matches!(self.cx.ty.kind(ty), TyKind::FnPtr { .. });
                    let own = self.flow.held_closure(l).filter(|_| named);
                    let has = match own {
                        Some(f) => self
                            .made_in(f)
                            .into_iter()
                            .map(|n| (n, At::default()))
                            .collect(),
                        None => self.carried_by(l, at),
                    };
                    for (f, place) in has {
                        if (self.touched).calls(self.cx, ((*k, inner), ty), &place, true) {
                            fns.push(f);
                        }
                    }
                }
            }
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } if !in_library(self.cx, *g) => {
                let Some(Def::Fn(f)) = &self.cx.defs[g.0 as usize] else {
                    return;
                };
                let params: Vec<(LocalId, TyId)> = (f.params.iter())
                    .map(|p| (p.local, f.body.locals[p.local.0 as usize].ty))
                    .collect();
                for (a, (param, ty)) in args.iter().zip(params) {
                    let has = match unshared(a).kind {
                        E::Local(l, _) => match self.flow.held_closure(l) {
                            Some(f) => vec![(f, At::default())],
                            None => self.carried_by(l, at),
                        },
                        _ => self.in_value(a),
                    };
                    for (f, place) in has {
                        let into = ((*g, param), ty);
                        if self.touched.calls(self.cx, into, &place, true) {
                            fns.push(f);
                        }
                    }
                }
            }
            _ => return,
        }
        fns.sort_unstable();
        fns.dedup();
        for f in fns {
            let given = self.reached_by(f);
            self.missed(given, at, By::Carried);
        }
    }

    /// The functions made in this body that local `l` has when the task at `at` is started: in what it is declared
    /// with, or put into it as into a list or a `Map`. None where another may be in their place by then.
    fn carried_by(&self, l: LocalId, at: Span) -> Vec<Carried> {
        let ty = self.f.body.locals[l.0 as usize].ty;
        let mut init = None;
        walk::block(&self.f.body.block, &mut InitOf(l, &mut init));
        let Some(init) = init.filter(|_| !self.flow.reassigned(l)) else {
            return vec![];
        };
        if !container(self.cx, ty) {
            let mut out = self.in_value(&init);
            let any = self.cx.dynamic(ty).is_some();
            let set = |path: &[String]| self.flow.is_changed(Whose::Local(l), path);
            out.retain(|(_, place)| {
                let path = place.path.as_deref().unwrap_or_default();
                // (Of an `any` it isn't told which member is called.)
                !set(path) && !(any && !path.is_empty())
            });
            return out;
        }
        let mut put = Put {
            cx: self.cx,
            into: l,
            found: vec![],
            spans: vec![],
        };
        walk::block(&self.f.body.block, &mut put);
        let Put { found, spans, .. } = put;
        let keyed = found.iter().any(|(_, p, _)| p.key.is_some());
        let own = match &unshared(&init).kind {
            E::ArrayLit(xs) => Some(xs.as_slice()),
            _ => None,
        };
        // A list is followed where it has one function in all, and a `Map` where each has a key of its own.
        let all = own.map_or(0, <[Expr]>::len) + found.len();
        let apart = |k: &Option<Key>| {
            let same = |p: &At| p.key.is_none() || p.key == Some(Key::Unknown) || p.key == *k;
            found.iter().filter(|(_, p, _)| same(p)).count() < 2
        };
        if self.flow.changed_but_by(l, &spans) || !keyed && all != 1 {
            return vec![];
        }
        let mut out: Vec<Carried> = match own {
            Some([x]) if !keyed => self
                .in_value(x)
                .into_iter()
                .map(|(k, _)| (k, At::default()))
                .collect(),
            _ => vec![],
        };
        for (k, place, span) in &found {
            if let Some(k) = k.filter(|_| span.hi <= at.lo && apart(&place.key)) {
                out.push((k, place.clone()));
            }
        }
        out
    }

    /// The functions that value `e` is or has, as far as it is written out: a function, the members of an object
    /// literal, and the arguments of a call that keeps them or gives them back (`new Hold(() => b.id)`). Not one
    /// that only runs as the value is made (`b.xs.filter((x) => x > b.id)`), nor one of two.
    fn in_value(&self, e: &Expr) -> Vec<Carried> {
        let mut out = vec![];
        self.in_literal(e, &[], &mut out);
        let (f, args, skip) = match &unshared(e).kind {
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => (*g, args, 0),
            E::New { def, args, .. } => match self.cx.adt(*def).and_then(|a| a.ctor) {
                Some(c) => (c, args, 1),
                None => return out,
            },
            _ => return out,
        };
        for (i, a) in args.iter().enumerate() {
            if let E::Closure(k) = unshared(a).kind {
                if !in_library(self.cx, f) && keeps(self.cx, f, i + skip) {
                    out.push((k, At::default()));
                }
            }
        }
        out
    }

    /// The functions that `e` is, or that are members of the object literal it is.
    fn in_literal(&self, e: &Expr, path: &[String], out: &mut Vec<Carried>) {
        let e = unshared(e);
        match &e.kind {
            E::Closure(k) => {
                let path = Some(path.to_vec());
                out.push((*k, At { path, key: None }));
            }
            E::AdtLit { fields, .. } => {
                for (i, x) in fields.iter().enumerate() {
                    let to = [path, &[member(self.cx, e.ty, i as u32)]].concat();
                    self.in_literal(x, &to, out);
                }
            }
            _ => {}
        }
    }

    /// The functions that function `k` makes and gives back.
    fn made_in(&self, k: DefId) -> Vec<DefId> {
        let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] else {
            return vec![];
        };
        let given = returned(&f.body.block);
        let made = given.iter().filter_map(|e| match unshared(e).kind {
            E::Closure(k) => Some(k),
            _ => None,
        });
        made.collect()
    }

    /// The variables of this body that function `k`, made in it or in a function made in it, reads as a capture.
    fn reached_by(&self, k: DefId) -> Vec<(LocalId, Into)> {
        let mut out = self.captured_by(k);
        // Of one made in another: what that captured of this body.
        let mut made = Made(vec![]);
        walk::block(&self.f.body.block, &mut made);
        if let Some(outer) = (made.0.into_iter()).find(|o| self.made_in(*o).contains(&k)) {
            let of: Vec<_> = self.captured_by(outer);
            let named = |l: LocalId| of.iter().find(|(_, (_, i))| *i == l).map(|x| x.0);
            out = (out.into_iter())
                .filter_map(|(l, into)| Some((named(l)?, into)))
                .collect();
        }
        out
    }
}

/// Does function `f` keep its parameter `i`, or give it back: store it, put it into something or return it?
fn keeps(cx: &Ctx, f: DefId, i: usize) -> bool {
    struct Keeps(LocalId, bool);
    impl Keeps {
        fn given(&mut self, e: &Expr) {
            self.1 |= matches!(unshared(e).kind, E::Local(l, _) if l == self.0);
        }
    }
    impl Visit for Keeps {
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Assign { value, .. } => self.given(value),
                E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => {
                    xs.iter().for_each(|x| self.given(x));
                }
                _ => {}
            }
        }
    }
    let Some(Def::Fn(g)) = &cx.defs[f.0 as usize] else {
        return false;
    };
    let Some(p) = g.params.get(g.captures.len() + i) else {
        return false;
    };
    let mut keeps = Keeps(p.local, false);
    walk::block(&g.body.block, &mut keeps);
    returned(&g.body.block).iter().for_each(|e| keeps.given(e));
    keeps.1
}

/// The closures made in an expression or a body, not those in them.
struct Made(Vec<DefId>);

impl Visit for Made {
    fn expr(&mut self, e: &Expr) {
        if let E::Closure(k) = e.kind {
            self.0.push(k);
        }
    }
}

/// What is put into local `into` by `push` and `set`: the function, if it is one written there, with its key
/// (`fs.set("a", () => b.id)`), and where; and the spans of those calls.
struct Put<'a, 'c> {
    cx: &'a Ctx<'c>,
    into: LocalId,
    found: Vec<(Option<DefId>, At, Span)>,
    spans: Vec<Span>,
}

impl Visit for Put<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let name = match callee {
            Callee::Intrinsic(Intrinsic::ArrayPush) => "push",
            Callee::Def(d, _) if in_library(self.cx, *d) => match &self.cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => f.name.rsplit('.').next().unwrap_or_default(),
                _ => return,
            },
            _ => return,
        };
        let (of, x, key) = match (name, args.as_slice()) {
            ("push", [of, x]) => (of, x, None),
            ("set", [of, _, x]) => (of, x, Some(keys::named(args))),
            _ => return,
        };
        if matches!(unshared(of).kind, E::Local(l, _) if l == self.into) {
            let k = match unshared(x).kind {
                E::Closure(k) => Some(k),
                _ => None,
            };
            self.found.push((k, At { path: None, key }, e.span));
            self.spans.push(e.span);
        }
    }
}

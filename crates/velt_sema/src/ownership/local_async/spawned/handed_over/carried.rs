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
//! always certain (another may be in its place), so a change is a warning, where what has it is certain to be
//! called after the task has waited.

use super::super::body::InitOf;
use super::super::flow::{member, At};
use super::super::keys;
use super::super::touched::container;
use super::installed::By;
use super::*;

/// How deep functions in functions, and in parts of an object type, are looked for.
const DEPTH: usize = 3;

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
                        None => self.carried_by(l),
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
                            None => self.carried_by(l),
                        },
                        _ => self.in_value(a, a.ty),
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

    /// The functions made in this body that local `l` has: in what it is declared with, or put into it as into a
    /// list or a `Map`.
    fn carried_by(&self, l: LocalId) -> Vec<Carried> {
        let ty = self.f.body.locals[l.0 as usize].ty;
        let mut init = None;
        walk::block(&self.f.body.block, &mut InitOf(l, &mut init));
        let mut out = init.map_or(vec![], |e| self.in_value(&e, ty));
        if container(self.cx, ty) && has_function(self.cx, ty, DEPTH) {
            let mut put = Put(l, vec![]);
            walk::block(&self.f.body.block, &mut put);
            out.extend(put.1);
        }
        out
    }

    /// The functions made in `e`, whose value has type `ty`.
    fn in_value(&self, e: &Expr, ty: TyId) -> Vec<Carried> {
        let mut out = vec![];
        self.in_literal(e, &[], &mut out);
        if out.is_empty() && has_function(self.cx, ty, DEPTH) {
            let mut made = Made(vec![]);
            walk::expr(e, &mut made);
            out.extend(made.0.into_iter().map(|k| (k, At::default())));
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

    /// The functions made in function `k`.
    fn made_in(&self, k: DefId) -> Vec<DefId> {
        let mut made = Made(vec![]);
        if let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] {
            walk::block(&f.body.block, &mut made);
        }
        made.0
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

/// May a value of type `ty` have a function in it?
fn has_function(cx: &Ctx, ty: TyId, depth: usize) -> bool {
    let within = |t: &TyId| depth > 0 && has_function(cx, *t, depth - 1);
    match cx.ty.kind(ty) {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
        TyKind::Option(t, _) | TyKind::Array(t) => within(t),
        TyKind::Tuple(ts) => ts.iter().any(within),
        TyKind::Adt(d, args) => {
            let fields = cx.adt(*d).map(|a| &a.fields[..]).unwrap_or_default();
            args.iter().any(within) || fields.iter().any(|f| within(&f.ty))
        }
        _ => false,
    }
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

/// The closures a method of local `.0` is given (`fs.push(() => b.id)`), with the key beside it (`fs.set("a", …)`).
struct Put(LocalId, Vec<Carried>);

impl Visit for Put {
    fn expr(&mut self, e: &Expr) {
        let E::Call { args, .. } = &e.kind else {
            return;
        };
        let [of, rest @ ..] = args.as_slice() else {
            return;
        };
        if matches!(unshared(of).kind, E::Local(l, _) if l == self.0) {
            let key = (rest.len() > 1).then(|| keys::named(args));
            let given = rest.iter().filter_map(|a| match unshared(a).kind {
                E::Closure(k) => Some(k),
                _ => None,
            });
            self.1.extend(given.map(|k| {
                let key = key.clone();
                (k, At { path: None, key })
            }));
        }
    }
}

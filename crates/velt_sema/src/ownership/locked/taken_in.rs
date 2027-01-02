//! An object of the caller's that goes into an object which the callback made and puts into the locked value:
//! `const u = new User(); v.users.set(1, u); u.tags = tags;`. What the value gets must hold nothing of the caller's,
//! so the store of `u` would put a copy of `u` there, and what the callback changes in `u` later would be lost. Here
//! the copy is made of `tags`, where it goes into `u`, and `u` stays the one object.
//!
//! Only where nothing else can tell when the copy was made: the callback names the variable that holds the caller's
//! object there alone, and nothing else of the caller's that may reach it (a closure, an object that could hold it);
//! and `u` is put into the value before, or right after but for other fields that are given it. In
//! the second case only if `u` is used once more: else a copy of `u` is as good, and nobody is to be told of it.
//!
//! Elsewhere `u` is copied, and a change of it after that is warned about ([`Lost`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use super::flows::call_flows;
use super::given::container;
use super::regions::{Key, Regions, GIVEN, IN, OUT};
use super::stores::unshared;
use super::summary::{outer_mode, Summaries};
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::hir::{
    Block, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

/// A change of an object after it went into the locked value: its variable with the name, where it went in, and where
/// it is changed. Where it holds something of the caller's the value has a copy, without the change.
pub(super) type Lost = (Key, String, Span, Span);

/// The stores to copy at: the variable whose object is given something, and where what it is given is. And the changes
/// that are [`Lost`] where `u` is copied all the same.
pub(super) fn find(
    cx: &mut Ctx,
    r: &Regions,
    s: &Summaries,
    bodies: &[(DefId, FnDef)],
) -> (Vec<(Key, Span)>, Vec<Lost>) {
    let both = |k: &Key| r.get(k.0, k.1) & OUT != 0;
    if r.read.is_some() || !r.own_new.iter().any(both) {
        return (vec![], vec![]);
    }
    let mut named = Named {
        r,
        body: r.callback,
        times: FxHashMap::default(),
        given: FxHashMap::default(),
    };
    for (d, f) in bodies {
        named.body = *d;
        visit_ref::block(&f.body.block, &mut named);
    }
    let (times, given) = (named.times, named.given);
    let (mut out, mut lost) = (vec![], vec![]);
    for (d, f) in bodies {
        let mut blocks = Blocks {
            r,
            body: *d,
            times: &times,
            s,
            lost: vec![],
            found: vec![],
        };
        visit_ref::block(&f.body.block, &mut blocks);
        out.append(&mut blocks.found);
        for mut x in blocks.lost {
            x.1 = f.body.locals[x.0 .1 .0 as usize].name.clone();
            lost.push(x);
        }
    }
    out.retain(|(_, e)| !cx.owns_uncopyable(e.ty) && cx.is_shared_value(e.ty));
    // What else of the caller's the callback names, other than to give it to an object.
    let others: Vec<TyId> = (bodies.iter().filter(|(d, _)| *d == r.callback))
        .flat_map(|(d, f)| f.captures.iter().map(move |k| (*d, k.inner, f)))
        .filter(|(d, l, _)| {
            let k = r.key((*d, *l));
            times.get(&k) > given.get(&k)
        })
        .map(|(_, l, f)| f.body.locals[l.0 as usize].ty)
        .collect();
    out.retain(|(_, e)| {
        let of = bare(e).ty;
        !others
            .iter()
            .any(|t| may_reach(cx, *t, of, &mut FxHashSet::default()))
    });
    let mut out: Vec<_> = out.into_iter().map(|(k, e)| (k, e.span)).collect();
    out.sort_unstable_by_key(|(k, at)| (k.0 .0, k.1 .0, at.lo));
    out.dedup();
    (out, lost)
}

/// May a value of type `t` be an object of type `of`, hold one, or be or hold a function, which may have captured it?
pub(super) fn may_reach(cx: &mut Ctx, t: TyId, of: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if t == of {
        return true;
    }
    if !seen.insert(t) || cx.is_string_value(t) {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..) | TyKind::Param(_) => true,
        // (What the library's own containers keep their entries in is nobody else's.)
        TyKind::Adt(_, args) if container(cx, t) => {
            (args.iter()).any(|p| may_reach(cx, *p, of, seen))
        }
        k => (cx.parts_of(k).into_iter()).any(|p| may_reach(cx, p, of, seen)),
    }
}

/// How often each variable is named, and how often of these to give what it holds to an object (`u.f = tags`).
struct Named<'a> {
    r: &'a Regions,
    body: DefId,
    times: FxHashMap<Key, u32>,
    given: FxHashMap<Key, u32>,
}

impl Visit for Named<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, value } = &e.kind {
            if let (E::Field { .. }, E::Local(l, _)) = (&place.kind, &bare(value).kind) {
                *self.given.entry(self.r.key((self.body, *l))).or_default() += 1;
            }
        }
        if let E::Local(l, _) = e.kind {
            *self.times.entry(self.r.key((self.body, l))).or_default() += 1;
        }
    }
}

struct Blocks<'a> {
    r: &'a Regions,
    body: DefId,
    times: &'a FxHashMap<Key, u32>,
    s: &'a Summaries,
    found: Vec<(Key, Expr)>,
    lost: Vec<Lost>,
}

impl Visit for Blocks<'_> {
    fn block(&mut self, b: &Block) {
        for (i, s) in b.stmts.iter().enumerate() {
            let Some(k) = self.put_in(s) else { continue };
            let change = b.stmts[i + 1..].iter().find_map(|s| self.changes(s, k));
            if let Some(at) = change.filter(|_| k.0 == self.body) {
                self.lost.push((k, String::new(), s.span, at));
            }
            let used = b.stmts[i + 1..].iter().any(|s| self.names(s, k));
            for before in b.stmts[..i].iter().rev().take_while(|_| used) {
                match self.given(before) {
                    Some((of, e)) if of == k => self.found.extend(e.map(|e| (k, e))),
                    _ if self.names(before, k) => break,
                    _ => {}
                }
            }
            let mut after = vec![];
            for s in &b.stmts[i + 1..] {
                visit_ref::stmt(s, &mut Assigns(self, k, &mut after));
            }
            self.found.append(&mut after);
        }
    }
}

impl Blocks<'_> {
    fn local(&self, e: &Expr) -> Option<Key> {
        match bare(e).kind {
            E::Local(l, _) => Some(self.r.key((self.body, l))),
            _ => None,
        }
    }

    /// The object of the callback's own, which is the value's as well, that statement `s` puts into the value.
    fn put_in(&self, s: &Stmt) -> Option<Key> {
        let S::Expr(e) = &s.kind else { return None };
        // (A part of it by another name too: `const list = v.list; list.push(u);`.)
        let inside = |e: &Expr| {
            place_root(unshared(e)).is_some_and(|l| {
                let new = self.r.own_new.contains(&self.r.key((self.body, l)));
                !new && self.r.get(self.body, l) & IN != 0
            })
        };
        let own = |e: &Expr| self.local(e).filter(|k| self.r.own_new.contains(k));
        match &e.kind {
            E::Assign { place, value } if inside(place) => own(value),
            E::Call { args, callee } if args.iter().any(inside) => {
                let flows = call_flows(self.s, callee, e.span, args);
                let mut into = flows.iter().filter_map(|&(a, b)| Some((a, b?)));
                into.find_map(|(a, b)| own(&args[a]).filter(|_| inside(&args[b])))
            }
            _ => None,
        }
    }

    /// Where `s` changes the object that variable `k` is.
    fn changes(&self, s: &Stmt, k: Key) -> Option<Span> {
        let mut at = None;
        let mut look = |e: &Expr| {
            let place = match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => &**place,
                E::Call { args, .. } => match args.first() {
                    Some(x) if outer_mode(x) == Some(UseMode::BorrowMut) => x,
                    _ => return,
                },
                _ => return,
            };
            let call = matches!(e.kind, E::Call { .. });
            let of = place_root(place).map(|l| self.r.key((self.body, l)));
            if at.is_none() && of == Some(k) && (call || !matches!(place.kind, E::Local(..))) {
                at = Some(e.span);
            }
        };
        visit_ref::stmt(s, &mut Each(&mut look));
        at
    }

    /// Statement `s` as `u.f = value`: `u`, and the value if it is an object of the caller's to copy.
    fn given(&self, s: &Stmt) -> Option<(Key, Option<Expr>)> {
        match &s.kind {
            S::Expr(e) => self.assign(e),
            _ => None,
        }
    }

    fn assign(&self, e: &Expr) -> Option<(Key, Option<Expr>)> {
        let E::Assign { place, value } = &e.kind else {
            return None;
        };
        let E::Field { base, .. } = &place.kind else {
            return None;
        };
        let k = self.local(base)?;
        let x = bare(value);
        let outer = place_root(x).filter(|_| is_place(x)).filter(|l| {
            let times = self.times.get(&self.r.key((self.body, *l))).copied();
            self.r.captured_var(self.body, *l).is_some() && times == Some(1)
        });
        Some((k, outer.map(|_| (**value).clone())))
    }

    /// Does `s` name variable `k`?
    fn names(&self, s: &Stmt, k: Key) -> bool {
        struct Names<'a>(&'a Regions, DefId, Key, bool);
        impl Names<'_> {
            fn is(&mut self, l: LocalId) {
                self.3 |= self.0.key((self.1, l)) == self.2;
            }
        }
        impl Visit for Names<'_> {
            fn local(&mut self, l: LocalId) {
                self.is(l);
            }
            fn expr(&mut self, e: &Expr) {
                match e.kind {
                    E::Local(l, _) => self.is(l),
                    // It may have captured it.
                    E::Closure(_) => self.3 = true,
                    _ => {}
                }
            }
        }
        let mut n = Names(self.r, self.body, k, false);
        visit_ref::stmt(s, &mut n);
        n.3
    }
}

/// The `u.f = value` in a statement, of an object of the callback's own that is the value's too.
struct Assigns<'a, 'b>(&'a Blocks<'a>, Key, &'b mut Vec<(Key, Expr)>);

impl Visit for Assigns<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let Some((k, Some(value))) = self.0.assign(e) else {
            return;
        };
        let given = k == self.1 || self.0.r.get(k.0, k.1) & GIVEN != 0;
        if self.0.r.own_new.contains(&k) && given {
            self.2.push((k, value));
        }
    }
}

struct Each<'a>(&'a mut dyn FnMut(&Expr));

impl Visit for Each<'_> {
    fn expr(&mut self, e: &Expr) {
        (self.0)(e);
    }
}

/// Warns of those of `lost` that are.
pub(super) fn report(cx: &mut Ctx, lost: Vec<Lost>, reported: &mut FxHashSet<Span>) {
    for (_, name, stored, at) in lost {
        if !reported.insert(at) {
            continue;
        }
        let msg = format!("this changes `{name}` after the locked value got a copy of it, which doesn't have the change");
        let note = format!("`{name}` holds an object from outside the lock, so it can't go in as itself: change it before it is stored, or change the stored one");
        cx.error(
            Diagnostic::warning(msg, at)
                .with_label(stored, "it is stored here")
                .with_note(note),
        );
    }
}

/// `e` without what makes it a value of a wider type.
fn bare(e: &Expr) -> &Expr {
    let mut x = unshared(e);
    while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
        x = unshared(inner);
    }
    x
}

/// Those of `taken` whose object holds something of the caller's all the same are none; `true` when there were any.
pub(super) fn drop_others(r: &Regions, taken: &mut Vec<(Key, Span)>) -> bool {
    let held: FxHashSet<Key> = (taken.iter().map(|t| t.0))
        .filter(|k| r.get(k.0, k.1) & OUT != 0)
        .collect();
    taken.retain(|(k, _)| !held.contains(k));
    !held.is_empty()
}

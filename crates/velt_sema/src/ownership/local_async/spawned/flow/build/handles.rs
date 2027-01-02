//! What the check of the tasks that a `map` starts follows beyond that: the names their handles are awaited by,
//! and what a closure that is given back reads later.

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::super::body::{awaited_in, locals_of};
use super::super::super::touched::{container, object, ELEMENT};
use super::super::super::{unshared, Whose};
use super::super::{place, Access};
use super::copied::{method, source, written};
use super::Build;

/// The locals awaited in a value, and those it is read from.
pub(in super::super::super) type Made = (Vec<LocalId>, Vec<LocalId>);

impl Build<'_, '_> {
    /// The locals `to` are taken from `e` (`for (const h of hs)`), or made of it, a promise (`const all =
    /// Promise.all(hs)`).
    pub(super) fn takes(&mut self, to: &[LocalId], e: &Expr) {
        let of = locals_of(self.cx, e);
        for l in to {
            self.flow.taken_from.insert(*l, of.clone());
        }
    }

    /// Local `l` is declared as `e`: a handle by another name, or what a task gave.
    pub(super) fn takes_handle(&mut self, l: LocalId, e: &Expr) {
        if is_promise(self.cx, e.ty) {
            self.takes(&[l], e);
        } else {
            self.holds(vec![l], e);
        }
    }

    /// The place `to` is given `value`, or put into it (`rs.push(await h)`).
    pub(super) fn puts(&mut self, to: &Expr, value: &Expr) {
        let Some((Whose::Local(l), _)) = place(self.cx, to) else {
            return;
        };
        // With what it is a part of: `x.j = await x.h` of `for (const x of hs)`.
        let mut all = vec![l];
        let mut i = 0;
        while let Some(l) = all.get(i).copied().filter(|_| i < 8) {
            let of = self.flow.taken_from.get(&l).into_iter().flatten().copied();
            let part = self.flow.parts.get(&l).and_then(|(v, _)| match v {
                Whose::Local(x) => Some(*x),
                Whose::Global(_) => None,
            });
            for x in of.chain(part) {
                if !all.contains(&x) {
                    all.push(x);
                }
            }
            i += 1;
        }
        self.holds(all, value);
    }

    /// Notes what locals `to` hold of `value`: the locals it reads, and those awaited in it.
    fn holds(&mut self, to: Vec<LocalId>, value: &Expr) {
        if !object(self.cx, value.ty) {
            return;
        }
        let (awaited, of) = (awaited_in(self.cx, value), locals_of(self.cx, value));
        for l in to {
            let list = self.flow.holds.entry(l).or_default();
            list.push((awaited.clone(), of.clone()));
        }
    }

    /// `await hs[0]` waits only where there is one: behind the match of `scrutinee`, it did.
    pub(super) fn waited(&mut self, scrutinee: &Expr) {
        if is_promise(self.cx, scrutinee.ty) {
            let (at, of) = (self.step(), locals_of(self.cx, scrutinee));
            self.flow.waited.push((at, of));
        }
    }

    /// `e` is given back here: a closure may be called then, and reads what it captured.
    pub(super) fn gives_back(&mut self, e: &Expr) {
        if let E::Closure(k) = unshared(e).kind {
            let reads = self.captured(k);
            self.flow.given_back.extend(reads);
        }
    }

    /// What closure `k` captured is read here.
    pub(super) fn captures(&mut self, k: DefId) {
        for (v, read) in self.captured(k) {
            self.flow.reads.entry(v).or_default().push(read);
        }
    }

    fn captured(&mut self, k: DefId) -> Vec<(Whose, Access)> {
        let of: Vec<(LocalId, LocalId)> = match &self.cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|c| (c.outer, c.inner)).collect(),
            _ => vec![],
        };
        let read = |(outer, inner)| {
            let read = Access {
                at: self.step(),
                fields: vec![],
                into: Some((k, inner)),
                method: false,
                span: self.span,
            };
            (Whose::Local(outer), read)
        };
        of.into_iter().map(read).collect()
    }
}

/// Is a value of type `ty` a promise, or one or nothing?
fn is_promise(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Option(t, _) => is_promise(cx, *t),
        TyKind::Promise(..) => true,
        _ => false,
    }
}

/// The place whose elements the array or `Map` `e` has, where a program that only changes the elements of a new
/// array of them changes its own: an array in a field, `[...m.values()]`; with [`ELEMENT`].
pub(in super::super::super) fn holder(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    let (v, mut fields) = match written(cx, e).or_else(|| source(cx, e)) {
        // (One by itself is judged as its elements are.)
        Some((_, fields)) if fields.is_empty() => return None,
        Some(of) => of,
        None => {
            let mut found = None;
            walk::expr(
                e,
                &mut Values {
                    cx,
                    found: &mut found,
                },
            );
            found?
        }
    };
    fields.push(ELEMENT.to_string());
    Some((v, fields))
}

/// Finds the `Map` or `Set` whose `values()` an expression goes through.
struct Values<'a, 'c> {
    cx: &'a Ctx<'c>,
    found: &'a mut Option<(Whose, Vec<String>)>,
}

impl Visit for Values<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let of = args.first().filter(|a| container(self.cx, a.ty));
        if let Some(of) = of.filter(|_| method(self.cx, callee) == Some("values")) {
            *self.found = self.found.take().or_else(|| written(self.cx, of));
        }
    }
}

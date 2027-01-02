//! What a body does to the elements of an array through a copy of it (`for (const r of
//! this.rows.slice())`, `const rows = [...this.rows]; rows[0].n = 1;`), or in the callback of a method
//! that runs it for each (`rows.forEach((r) => { r.n = 1; })`): a copy has the same elements, so a change
//! of one is a change of what the array holds.

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalId, Pat, PatKind,
    StmtKind as S, TyKind,
};
use crate::ownership::local_async::changes::in_library;

use super::super::super::touched::{
    any_element, element, element_params, given, is_element, object, Given, ELEMENT,
};
use super::super::super::{unshared, Whose};
use super::super::place;
use super::super::same::by_name;
use super::Build;

/// std's methods of an array that give a new one of the same elements.
const COPIES: [&str; 4] = ["slice", "filter", "toSorted", "toReversed"];
/// Those that run their callback for each element before they return.
const EACH: [&str; 3] = ["forEach", "map", "flatMap"];

/// The name of the library's method that `callee` is.
pub(super) fn method<'c>(cx: &'c Ctx, callee: &Callee) -> Option<&'c str> {
    let Callee::Def(d, _) = callee else {
        return None;
    };
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) if f.self_ty.is_some() && in_library(cx, *d) => f.name.rsplit('.').next(),
        _ => None,
    }
}

/// The array whose elements the new array `e` has: of `xs.slice()`, `xs.filter(…)`, `[...xs]`. Not where
/// they are values of their own (a declared `struct`), or numbers and the like.
/// And whether it has them in the same order.
pub(super) fn source(cx: &Ctx, e: &Expr) -> Option<((Whose, Vec<String>), bool)> {
    let e = unshared(e);
    if !holds_objects(cx, e) {
        return None;
    }
    let (from, ordered) = match &e.kind {
        E::Call { callee, args } => {
            let name = method(cx, callee)?;
            let from = args.first().filter(|_| COPIES.contains(&name))?;
            let start = args
                .get(1)
                .is_none_or(|a| number(a).is_some_and(|n| n == "0"));
            (from, name == "slice" && start)
        }
        E::Block(b) => (spread_alone(b)?, true),
        _ => return None,
    };
    if from.ty != e.ty {
        return None;
    }
    match place(cx, from) {
        Some(of) => Some((of, ordered)),
        None => source(cx, from).map(|(of, x)| (of, x && ordered)),
    }
}
/// `xs`, where block `b` is `[...xs]`: a new array that each element of `xs` is pushed onto, and nothing else
/// is. `xs` may have a name of its own first.
fn spread_alone(b: &Block) -> Option<&Expr> {
    let E::Local(array, _) = b.value.as_ref()?.kind else {
        return None;
    };
    let (mut lets, mut all) = (vec![], None);
    for s in &b.stmts {
        match &s.kind {
            S::Let { local, init } => lets.push((*local, init.as_ref()?)),
            S::ForOf { iter, .. } if all.is_none() => all = Some(iter),
            // (Room made for them.)
            S::Expr(Expr {
                kind:
                    E::Call {
                        callee: Callee::Intrinsic(Intrinsic::ArrayReserve),
                        ..
                    },
                ..
            }) => {}
            _ => return None,
        }
    }
    let from: &Expr = all.filter(|_| lets.iter().any(|(l, _)| *l == array))?;
    match unshared(from).kind {
        E::Local(l, _) => Some(lets.iter().find(|x| x.0 == l).map_or(from, |x| x.1)),
        _ => Some(from),
    }
}

/// The element that `xs.slice()[0]` is of `xs`, where `e` is the copy.
pub(in super::super) fn of_copy(cx: &Ctx, e: &Expr, index: &Expr) -> Option<(Whose, Vec<String>)> {
    let ((v, mut fields), ordered) = source(cx, e)?;
    fields.push(any_element(number(index).filter(|_| ordered)));
    Some((v, fields))
}

/// The element of an array that the call `e` gives: `xs.at(0)`, `xs.find(…)`.
pub(in super::super) fn element_by(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    let E::Call { callee, args } = &unshared(e).kind else {
        return None;
    };
    let of = args.first().filter(|a| holds_objects(cx, a))?;
    let m = method(cx, callee).filter(|m| *m == "at" || FINDS.contains(m))?;
    let ((v, mut fields), ordered) = match place(cx, of) {
        Some(of) => (of, true),
        None => source(cx, of)?,
    };
    let index = args.get(1).filter(|_| m == "at" && ordered);
    fields.push(any_element(index.and_then(number)));
    Some((v, fields))
}

/// The number that index `e` is written as.
fn number(e: &Expr) -> Option<String> {
    match &unshared(e).kind {
        E::Cast(x) => number(x),
        E::Lit(Lit::Int(n)) => Some(n.to_string()),
        E::Lit(Lit::Float(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// The number of the first element on the way to place `e`.
fn first_number(cx: &Ctx, e: &Expr) -> Option<String> {
    match &unshared(e).kind {
        E::Index { base, index, .. } => match place(cx, base) {
            Some((_, fields)) if fields.iter().any(|f| is_element(f)) => first_number(cx, base),
            _ => number(index),
        },
        E::Field { base, .. } => first_number(cx, base),
        E::UnwrapSome(x, _) | E::Downcast(x) => first_number(cx, x),
        E::Match { .. } => first_number(cx, asserted(e)?),
        E::Call { callee, args } if method(cx, callee) == Some("at") => match args.as_slice() {
            [of, index] => first_number(cx, of).or_else(|| number(index)),
            _ => None,
        },
        _ => None,
    }
}

/// What `x!` is of where that is no place: a match that gives `x`, and stops where there is none.
pub(in super::super) fn asserted(e: &Expr) -> Option<&Expr> {
    let E::Match { scrutinee, arms } = &unshared(e).kind else {
        return None;
    };
    let [some, _] = arms.as_slice() else {
        return None;
    };
    let PatKind::Some(x) = &some.pat.kind else {
        return None;
    };
    match (&x.kind, &unshared(&some.body).kind) {
        (PatKind::Binding(l, _), E::Local(b, _)) if l == b && some.guard.is_none() => {
            Some(scrutinee)
        }
        _ => None,
    }
}

/// The methods of an array that give an element, if there is one.
const FINDS: [&str; 2] = ["find", "findLast"];

/// Is `e` an array whose elements are objects, each the one it was given: not values of their own (a declared
/// `struct`), nor numbers and the like?
fn holds_objects(cx: &Ctx, e: &Expr) -> bool {
    let TyKind::Array(of) = cx.ty.kind(unshared(e).ty) else {
        return false;
    };
    match cx.ty.kind(*of) {
        TyKind::Adt(d, _) => {
            !(cx.adt(*d)).is_some_and(|a| a.kind == AdtKind::Struct && a.decl.get().is_some())
        }
        TyKind::Tuple(_) | TyKind::Param(_) => false,
        _ => object(cx, *of),
    }
}

/// `fields` of place `e`, a part that gets a name of its own, as ones of an element that isn't told from others.
pub(super) fn named_element(cx: &Ctx, mut fields: Vec<String>, e: &Expr) -> Vec<String> {
    let mut first = first_number(cx, e);
    for f in fields.iter_mut().filter(|f| *f == ELEMENT) {
        *f = any_element(first.take());
    }
    fields
}

/// Is place `e` in what `find` gives, which may be nothing?
fn finds(cx: &Ctx, e: &Expr) -> bool {
    match &unshared(e).kind {
        E::Field { base, .. } | E::Index { base, .. } => finds(cx, base),
        E::UnwrapSome(x, _) | E::Downcast(x) => finds(cx, x),
        E::Match { .. } => asserted(e).is_some_and(|x| finds(cx, x)),
        E::Call { callee, args } => method(cx, callee)
            .is_some_and(|m| FINDS.contains(&m) || args.first().is_some_and(|x| finds(cx, x))),
        _ => false,
    }
}

impl Build<'_, '_> {
    /// Notes of the place `e` that is read, changed or called on here which element it is in, and whether `find`
    /// gives that.
    pub(super) fn looks_up(&mut self, e: &Expr) {
        if let Some(n) = first_number(self.cx, e) {
            self.flow.numbers.insert(self.span, n);
        }
        if finds(self.cx, e) {
            self.flow.found.insert(self.span);
        }
    }

    /// Notes that local `l` is a name for the part `e`.
    pub(super) fn named_part(&mut self, l: LocalId, e: &Expr) {
        if finds(self.cx, e) {
            self.flow.looped.insert(l);
            self.flow.of_copies.insert(l);
        }
    }

    /// Local `l` is declared as `e`: noted where that is a copy of an array.
    pub(super) fn copied(&mut self, l: LocalId, e: &Expr) {
        if let Some(of) = source(self.cx, e) {
            self.flow.copies(l, of, self.cur);
        }
    }

    /// `for (binding of iter)`: an element is read where its name is.
    pub(super) fn iterated(&mut self, binding: &Pat, iter: &Expr) {
        let named = matches!(binding.kind, PatKind::Binding(..)) || by_name(binding);
        let of = element(self.cx, iter.ty).filter(|t| named && object(self.cx, *t));
        let at = place(self.cx, iter);
        if let PatKind::Binding(l, _) = binding.kind {
            self.flow.looped.insert(l);
        }
        let Some(of) = of.filter(|_| at.is_some()) else {
            self.expr(iter);
            if let (Some((v, mut fields)), PatKind::Binding(l, _)) =
                (source(self.cx, iter).map(|x| x.0), &binding.kind)
            {
                fields.push(ELEMENT.to_string());
                self.flow.names(*l, (v, fields), self.cur);
                self.flow.of_copies.insert(*l);
            }
            return;
        };
        let Some((v, mut fields)) = at else { return };
        self.indexes(iter);
        fields.push(ELEMENT.to_string());
        self.named(v, &fields, binding, of);
        if let PatKind::Binding(l, _) = binding.kind {
            self.flow.names(l, (v, fields), self.cur);
        }
    }

    /// The elements `of` are given to the closures among the arguments of the method `callee` of their
    /// array.
    pub(super) fn elements(&mut self, callee: &Callee, args: &[Expr], of: (Whose, Vec<String>)) {
        let each = method(self.cx, callee).is_some_and(|m| EACH.contains(&m));
        for p in element_params(self.cx, args).into_iter().flatten() {
            self.read(of.0, of.1.clone(), Some(p));
            // (An async one goes on after the method returned.)
            let now = matches!(&self.cx.defs[p.0 .0 as usize], Some(Def::Fn(f)) if !f.is_async);
            self.flow.each.extend(self.cur.filter(|_| each && now));
        }
    }

    /// Argument `i` of `callee` is no place: [`Self::elements`] where it is a copy of an array
    /// (`xs.filter(…).forEach(…)`).
    pub(super) fn each_of_copy(&mut self, callee: &Callee, args: &[Expr], i: usize) {
        if i > 0 || !matches!(given(self.cx, callee, args, i), Given::Elements) {
            return;
        }
        if let Some((v, mut fields)) = args.first().and_then(|a| source(self.cx, a)).map(|x| x.0) {
            fields.push(ELEMENT.to_string());
            self.elements(callee, args, (v, fields));
        }
    }

    /// The install and the task's closure of a call of `Installed.spawnOn`.
    pub(super) fn on_workers(
        &self,
        callee: &Callee,
        args: &[Expr],
    ) -> Option<(LocalId, (DefId, Option<LocalId>))> {
        let Callee::Def(d, _) = callee else {
            return None;
        };
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let own = f.self_ty.is_some() && in_library(self.cx, *d);
        if !own || !f.name.contains("spawnOn") {
            return None;
        }
        let Some((Whose::Local(l), fields)) = place(self.cx, args.first()?) else {
            return None;
        };
        let task = args[1..].iter().find_map(|a| match unshared(a).kind {
            E::Closure(k) => Some((k, None)),
            E::Local(x, _) => self.flow.closures.get(&x).map(|k| (*k, Some(x))),
            _ => None,
        });
        task.filter(|_| fields.is_empty()).map(|k| (l, k))
    }
}

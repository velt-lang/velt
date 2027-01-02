//! What a body does to the elements of an array through a copy of it (`for (const r of
//! this.rows.slice())`, `const rows = [...this.rows]; rows[0].n = 1;`), or in the callback of a method
//! that runs it for each (`rows.forEach((r) => { r.n = 1; })`): a copy has the same elements, so a change
//! of one is a change of what the array holds.

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Block, Callee, Def, Expr, ExprKind as E, Intrinsic, Lit, LocalId, Pat, PatKind,
    StmtKind as S, TyId, TyKind,
};
use crate::ownership::local_async::changes::in_library;

use super::super::super::touched::{
    any_element, changes_it, container, element, element_params, given, is_any, is_method,
    is_unnumbered, object, Given, Into, ELEMENT,
};
use super::super::super::{unshared, Whose};
use super::super::{member, place};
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
pub(super) fn source(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    let e = unshared(e);
    if !holds_objects(cx, e) {
        return None;
    }
    let from = match &e.kind {
        E::Call { callee, args } => {
            let name = method(cx, callee)?;
            args.first().filter(|_| COPIES.contains(&name))?
        }
        E::Block(b) => spread_alone(b)?,
        _ => return None,
    };
    if from.ty != e.ty {
        return None;
    }
    written(cx, from).or_else(|| source(cx, from))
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

/// The element that `xs.slice()[0]` is of `xs`, where `e` is the copy: which one isn't told.
fn of_copy(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    let (v, mut fields) = source(cx, e)?;
    fields.push(any_element(None));
    Some((v, fields))
}

/// The element of an array that the call `e` gives: `xs.at(0)`, `xs.find(…)`.
fn element_by(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    let E::Call { callee, args } = &unshared(e).kind else {
        return None;
    };
    let m = method(cx, callee).filter(|m| *m == "at" || FINDS.contains(m))?;
    let holds = |a: &&Expr| match m {
        "get" => maps_objects(cx, a),
        _ => holds_objects(cx, a),
    };
    let of = args.first().filter(holds)?;
    let itself = written(cx, of);
    let index = args.get(1).filter(|_| m == "at" && itself.is_some());
    let (v, mut fields) = itself.or_else(|| source(cx, of))?;
    fields.push(any_element(index.and_then(number)));
    Some((v, fields))
}

/// The number that index `e` is written as. Not one from the end (`xs.at(-1)`).
fn number(e: &Expr) -> Option<String> {
    let n = match &unshared(e).kind {
        E::Cast(x) => return number(x),
        E::Lit(Lit::Int(n)) => n.to_string(),
        E::Lit(Lit::Float(n)) => n.to_string(),
        _ => return None,
    };
    (!n.starts_with('-')).then_some(n)
}

/// [`place`] of `e`, also where it is in an element of a copy, or in one that a method gives; with the number of
/// each element on the way, where it is written there.
fn written(cx: &Ctx, e: &Expr) -> Option<(Whose, Vec<String>)> {
    match &unshared(e).kind {
        E::Field { base, index, .. } => {
            let (v, mut fields) = written(cx, base)?;
            fields.push(member(cx, base.ty, *index));
            Some((v, fields))
        }
        E::Index { base, index, .. } => {
            let Some((v, mut fields)) = written(cx, base) else {
                return of_copy(cx, base);
            };
            fields.push(any_element(number(index)));
            Some((v, fields))
        }
        E::UnwrapSome(x, _) | E::Downcast(x) => written(cx, x),
        E::Match { .. } => written(cx, asserted(e)?),
        _ => place(cx, e).or_else(|| element_by(cx, e)),
    }
}

/// What `x!` is of where that is no place: a match that gives `x`, and stops where there is none.
fn asserted(e: &Expr) -> Option<&Expr> {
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

/// The methods of an array, and of a `Map`, that give an element, if there is one.
const FINDS: [&str; 3] = ["find", "findLast", "get"];

/// Is `e` a `Map` whose values are objects, each the one it was given?
fn maps_objects(cx: &Ctx, e: &Expr) -> bool {
    let ty = unshared(e).ty;
    let map =
        container(cx, ty) && matches!(cx.ty.kind(ty), TyKind::Adt(_, args) if args.len() == 2);
    map && element(cx, ty).is_some_and(|of| is_one_object(cx, of))
}

/// Is `e` an array whose elements are objects, each the one it was given: not values of their own (a declared
/// `struct`), nor numbers and the like?
fn holds_objects(cx: &Ctx, e: &Expr) -> bool {
    let TyKind::Array(of) = cx.ty.kind(unshared(e).ty) else {
        return false;
    };
    is_one_object(cx, *of)
}

/// Is a value of `ty` an object, not one of its own wherever it is?
fn is_one_object(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Adt(d, _) => {
            !(cx.adt(*d)).is_some_and(|a| a.kind == AdtKind::Struct && a.decl.get().is_some())
        }
        TyKind::Tuple(_) | TyKind::Param(_) => false,
        _ => object(cx, ty),
    }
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
    /// Notes of the place `e` that is read, changed or called on here how it is written, and whether `find` gives
    /// what it is in.
    pub(super) fn looks_up(&mut self, e: &Expr) {
        if let Some((_, fields)) = written(self.cx, e).filter(|x| x.1.iter().any(|f| is_any(f))) {
            self.flow.found.writes_path(self.span, fields);
        }
        if finds(self.cx, e) {
            self.flow.found.finds.insert(self.span);
        }
    }

    /// [`written`] of `e` where that is no [`place`].
    fn no_place(&self, e: &Expr) -> Option<(Whose, Vec<String>)> {
        match place(self.cx, e) {
            Some(_) => None,
            None => written(self.cx, e),
        }
    }

    fn access(
        &mut self,
        fields: Vec<String>,
        into: Option<Into>,
        method: bool,
    ) -> super::super::Access {
        super::super::Access {
            at: self.step(),
            fields,
            into,
            method,
            span: self.span,
        }
    }

    fn found_read(&mut self, (v, fields): (Whose, Vec<String>), into: Option<Into>, method: bool) {
        let a = self.access(fields, into, method);
        self.flow.found.reads.entry(v).or_default().push(a);
    }

    fn found_store(&mut self, (v, fields): (Whose, Vec<String>), adds: bool, method: bool) {
        let a = self.access(fields, None, method);
        self.flow.found.stores.push((v, a, adds));
    }

    /// `e`, which is no [`place`], is read here: what it is a part of is no read of its own.
    pub(super) fn also_read(&mut self, e: &Expr) {
        let of = written(self.cx, e).filter(|_| !self.in_found);
        let outer = self.in_found;
        if let Some(of) = of {
            self.looks_up(e);
            self.found_read(of, None, false);
            self.in_found = true;
        }
        self.operands(e);
        self.in_found = outer;
    }

    /// Local `l` is declared as `e`: a name for a part, or a copy of an array.
    pub(super) fn also_named(&mut self, l: LocalId, e: &Expr) {
        let cx = self.cx;
        if let Some(of) = written(cx, e).filter(|_| object(cx, e.ty)) {
            self.flow.found.parts.insert(l, of);
            self.flow.named_at(l, self.cur);
            if finds(cx, e) {
                self.flow.found.looped.insert(l);
                self.flow.found.of_copies.insert(l);
            }
        } else if let Some(of) = source(cx, e).filter(|_| self.cur.is_some()) {
            self.flow.found.copies.insert(l, of);
        }
    }

    /// `for (binding of iter)`: an element of what `iter` is a copy of.
    pub(super) fn also_iterated(&mut self, binding: &Pat, iter: &Expr) {
        let PatKind::Binding(l, _) = binding.kind else {
            return;
        };
        self.flow.found.looped.insert(l);
        let of = self.no_place(iter).or_else(|| source(self.cx, iter));
        if let Some((v, mut fields)) = of.filter(|_| holds_objects(self.cx, iter)) {
            fields.push(ELEMENT.to_string());
            self.flow.found.parts.insert(l, (v, fields));
            self.flow.found.of_copies.insert(l);
        }
    }

    /// The place `to` is given `value`, or one made of its own (`None`).
    pub(super) fn also_assigned(&mut self, to: &Expr, value: Option<&Expr>, adds: bool) {
        self.looks_up(to);
        let of = written(self.cx, to);
        let told = |x: &(Whose, Vec<String>)| !x.1.iter().any(|f| is_unnumbered(f));
        if value.is_some_and(|x| of.as_ref().is_some_and(told) && of == written(self.cx, x)) {
            self.flow.found.itself.insert(self.span);
        }
        if let Some(of) = self.no_place(to) {
            self.found_store(of, adds, false);
        }
    }

    /// Argument `i` of `callee`, `a`, is no [`place`].
    pub(super) fn also_argument(&mut self, callee: &Callee, args: &[Expr], i: usize, a: &Expr) {
        let of = written(self.cx, a).filter(|_| object(self.cx, a.ty));
        let what = given(self.cx, callee, args, i);
        if let (0, Given::Elements) = (i, &what) {
            if let Some((v, mut fields)) = of.or_else(|| source(self.cx, a)) {
                fields.push(ELEMENT.to_string());
                for p in element_params(self.cx, args).into_iter().flatten() {
                    self.found_read((v, fields.clone()), Some(p), false);
                    self.for_each(callee, p);
                }
            }
            return;
        }
        let Some(of) = of else { return };
        if i == 0 {
            self.looks_up(a);
            if let Some(adds) = changes_it(self.cx, callee) {
                self.found_store(of.clone(), adds, true);
            }
        }
        if let Given::Into(into) = what {
            let own = matches!(callee, Callee::Indirect(_)) || is_method(self.cx, into.0);
            if !matches!(callee, Callee::Def(..)) {
                self.flow.unnamed.insert(self.span);
            }
            self.found_read(of, Some(into), i == 0 && own);
        }
    }

    /// The closure of parameter `p` was given each element of an array by its method `callee`.
    pub(super) fn for_each(&mut self, callee: &Callee, p: Into) {
        let each = method(self.cx, callee).is_some_and(|m| EACH.contains(&m));
        // (An async one goes on after the method returned.)
        let now = matches!(&self.cx.defs[p.0 .0 as usize], Some(Def::Fn(f)) if !f.is_async);
        (self.flow.found.each).extend(self.cur.filter(|_| each && now));
    }
}

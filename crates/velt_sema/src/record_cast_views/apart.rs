//! The casts of what `JSON.parse` gave a variable that nothing else gets to: neither the value nor a part
//! of it is handed to a function, kept by a closure, stored, returned or thrown. A write through an
//! `any` anywhere else goes to another object, so it doesn't make such a cast a view ([`super::held`]),
//! which is read slower than a copy: `for (const d of data) rows.push(d as Row)`.
//!
//! The variables a value goes through are one group: the one it is parsed into, those declared with it or
//! a part of it, and a loop's over it. Each use of one must be known here to hand nothing on: a cast to an
//! object type, a test, a step of the loop, a primitive written into it (which the group's own casts look at). Any
//! other use, and any closure over one, and the whole group counts as handed on.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::held::{Sites, Var};
use super::looks;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self as visit, Visit};

const WALK: &str = velt_common::std_hook!(any_walk);

/// The operators on an `any`: what they give is a primitive, and they keep none of what they are given.
const OPERATORS: [&str; 5] = [
    velt_common::std_hook!(any_add),
    velt_common::std_hook!(any_number_of),
    velt_common::std_hook!(any_operand_number),
    velt_common::std_hook!(any_relational),
    velt_common::std_hook!(any_loose_eq),
];

/// The groups (module docs), by number.
#[derive(Default)]
pub(super) struct Apart {
    /// The group of each variable, and whether it is a loop's walk of one, not a value.
    of: FxHashMap<Var, (usize, bool)>,
    /// Is a value of the group handed on?
    handed: Vec<bool>,
    /// The casts of a value of a group, by the span of the value.
    casts: FxHashMap<Span, usize>,
    /// The hidden variables that hold a primitive as an `any`: what `d.n += 1` stores.
    primitive: FxHashSet<Var>,
    /// The uses that hand nothing on, by the expression.
    known: FxHashSet<*const Expr>,
}

impl Apart {
    /// The variables of the group of the value cast at `cast`, where nothing else gets to it.
    pub(super) fn vars(&self, cast: Span) -> Option<impl Iterator<Item = Var> + '_> {
        let g = *self.casts.get(&cast)?;
        let its = move |(v, of): (&Var, &(usize, bool))| (of.0 == g).then_some(*v);
        (!self.handed[g]).then(|| self.of.iter().filter_map(its))
    }

    fn hand_on(&mut self, v: Var) {
        if let Some(&(g, _)) = self.of.get(&v) {
            self.handed[g] = true;
        }
    }
}

/// The use of the variable that `e`, an `any`, is, or is a member of a member of.
fn root(e: &Expr) -> Option<(&Expr, LocalId)> {
    match &e.kind {
        E::Local(l, _) => Some((e, *l)),
        E::WrapSome(x) | E::UnwrapSome(x, _) => root(x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyGet | Intrinsic::AnyIndex | Intrinsic::Share),
            args,
        } => root(args.first()?),
        _ => None,
    }
}

impl Sites<'_, '_> {
    /// The group of the variable that `e` is a value of.
    fn group(&self, e: &Expr) -> Option<(usize, *const Expr)> {
        let (at, l) = root(e)?;
        let (g, walk) = *self.apart.of.get(&(self.f, l))?;
        (!walk).then_some((g, at as *const Expr))
    }

    /// `e` hands nothing of a group on by itself.
    fn know(&mut self, e: &Expr) {
        if let Some((_, at)) = self.group(e) {
            self.apart.known.insert(at);
        }
    }

    fn is_operator(&self, callee: &Callee) -> bool {
        let one = |d: &DefId| {
            let is =
                |h: &str| matches!(self.cx.std_def(h), Some(crate::ctx::Item::Def(o)) if o == *d);
            OPERATORS.iter().any(|h| is(h))
        };
        matches!(callee, Callee::Def(d, _) if one(d))
    }

    /// Is the value of `e`, an `any` maybe, a primitive whatever it is made of?
    fn is_primitive(&self, e: &Expr) -> bool {
        match &e.kind {
            _ if super::plain(self.cx, e.ty) => true,
            E::ToDyn { expr, .. } => self.is_primitive(expr),
            E::Local(l, _) => self.apart.primitive.contains(&(self.f, *l)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.first().is_some_and(|x| self.is_primitive(x)),
            E::Call { callee, .. } => self.is_operator(callee),
            _ => false,
        }
    }

    /// Is `l` a variable the compiler made, which is given one value?
    fn is_hidden(&self, l: LocalId) -> bool {
        match self.cx.defs.get(self.f.0 as usize) {
            Some(Some(Def::Fn(f))) => {
                (f.body.locals.get(l.0 as usize)).is_some_and(|l| l.name.starts_with('<'))
            }
            _ => false,
        }
    }

    /// The group whose walk `e` steps.
    fn stepped(&self, e: &Expr) -> Option<usize> {
        struct Walks<'s, 'a, 'm>(&'s Sites<'a, 'm>, Option<usize>);
        impl Visit for Walks<'_, '_, '_> {
            fn expr(&mut self, e: &Expr) {
                if let E::Local(l, _) = e.kind {
                    let of = self.0.apart.of.get(&(self.0.f, l)).filter(|of| of.1);
                    self.1 = self.1.or(of.map(|of| of.0));
                }
            }
        }
        let mut found = Walks(self, None);
        visit::expr(e, &mut found);
        found.1
    }

    /// An object type, whose values made from an `any` hold nothing of it as an `any`: only primitives,
    /// and arrays and objects of such a type in turn. `seen`: the types on the way.
    fn is_closed(&self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let t = self.cx.present(t);
        if super::plain(self.cx, t) || seen.contains(&t) {
            return true;
        }
        seen.push(t);
        match self.cx.ty.kind(t) {
            TyKind::Array(e) => self.is_closed(*e, seen),
            TyKind::Adt(d, _) if self.cx.view_object(t) => (self.cx.adt(*d))
                .is_some_and(|a| a.fields.iter().all(|f| self.is_closed(f.ty, seen))),
            _ => false,
        }
    }

    /// Does a cast to `t` hand nothing on? An array's elements are cast as they are read.
    fn is_copied(&self, t: TyId) -> bool {
        !matches!(self.cx.ty.kind(self.cx.present(t)), TyKind::Array(_))
            && self.is_closed(t, &mut vec![])
    }

    /// Notes the groups at the statement `s`, before what is in it.
    pub(super) fn group_stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => {
                let v = (self.f, *local);
                if self.is_hidden(*local) && self.is_primitive(init) {
                    self.apart.primitive.insert(v);
                } else if self.is_parse(init) {
                    self.apart.of.insert(v, (self.apart.handed.len(), false));
                    self.apart.handed.push(false);
                } else if let Some((g, at)) = self.group(init) {
                    self.apart.of.insert(v, (g, false));
                    self.apart.known.insert(at);
                } else if let Some((g, at)) = self.walked(init) {
                    self.apart.of.insert(v, (g, true));
                    self.apart.known.insert(at);
                } else if let Some(g) = self.stepped(init) {
                    match self.cx.dynamic(init.ty) {
                        Some(_) => _ = self.apart.of.insert(v, (g, false)),
                        None => self.apart.handed[g] = true,
                    }
                }
            }
            S::LetPat { init, .. } => {
                let g = self.stepped(init).or(self.group(init).map(|g| g.0));
                if let Some(g) = g {
                    self.apart.handed[g] = true;
                }
            }
            _ => {}
        }
    }

    /// The group of the value that the loop's walk `e` is of.
    fn walked(&self, e: &Expr) -> Option<(usize, *const Expr)> {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return None;
        };
        let walk = matches!(self.cx.std_def(WALK), Some(crate::ctx::Item::Def(w)) if w == *d);
        self.group(args.first().filter(|_| walk)?)
    }

    /// Notes the groups at the expression `e`, before what is in it.
    pub(super) fn group_expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) => {
                let v = (self.f, *l);
                let walk = self.apart.of.get(&v).is_some_and(|of| of.1);
                if !walk && !self.apart.known.contains(&(e as *const Expr)) {
                    self.apart.hand_on(v);
                }
            }
            E::Closure(c) => {
                if let Some(Some(Def::Fn(f))) = self.cx.defs.get(c.0 as usize) {
                    for k in &f.captures {
                        self.apart.hand_on((self.f, k.outer));
                    }
                }
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => match (i, args.as_slice()) {
                (Intrinsic::AnyTo, [x]) if self.is_copied(e.ty) => {
                    if let Some((g, _)) = self.group(x) {
                        self.apart.casts.insert(x.span, g);
                    }
                    self.know(x);
                }
                // What is written is a use of its own. An object put into a value is one others may have.
                (Intrinsic::AnySet, [x, rest @ ..]) => {
                    if rest.last().is_some_and(|v| self.is_primitive(v)) {
                        self.know(x);
                    }
                }
                _ if looks::tests(*i) => args.iter().for_each(|x| self.know(x)),
                _ => {}
            },
            E::Call { callee, args } if self.is_operator(callee) => {
                args.iter().for_each(|x| self.know(x));
            }
            _ => {}
        }
    }
}

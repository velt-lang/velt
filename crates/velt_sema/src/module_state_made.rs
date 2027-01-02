//! Which values of a body are made from literals of the program (#8059), for the closer look at what a
//! lock's callback may run (module_state_finer.rs `literals`). An object of a type that an `any` is converted to
//! anywhere may be of any class (module_state_any.rs). One that the body makes itself, or gets from a
//! function that returns only such objects, is the plain object it was written as, whatever the program
//! converts elsewhere: a library's small object under its lock doesn't depend on who uses the library.
//!
//! Told by the body alone and the functions it calls by name. A parameter, a field's or an element's
//! value, a captured variable, what a virtual call, a function value or an async function gives: each may
//! be any object, and so may every value of its type in that body.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    self, Arm, Callee, Conversion, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId,
    Pat, PatKind, StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

/// The object types an `any` is converted to that a body has values of.
#[derive(Default)]
pub(super) struct Values {
    /// Those whose every value there is made from a literal.
    pub(super) made: FxHashSet<TyId>,
    /// Those that something else gives too, also as a member of a union.
    pub(super) other: FxHashSet<TyId>,
}

/// By body; one whose code isn't at hand, or whose types aren't all known, is left out.
pub(super) type Made = FxHashMap<DefId, Values>;

/// [`Made`] of `bodies`, for the object types `views`.
pub(super) fn made(cx: &Ctx, bodies: &[DefId], views: &dyn Fn(TyId) -> bool) -> Made {
    let mut known = Returning::new(cx);
    let mut out = Made::default();
    for &d in bodies {
        let Some(f) = body_of(cx, d) else {
            continue;
        };
        let good = good_locals(cx, f, &mut |d| known.plain(d));
        let mut types = Types {
            cx,
            generic: false,
            views,
            good: &good,
            plain: &mut |d| known.plain(d),
            all: FxHashSet::default(),
            other: FxHashSet::default(),
            unions: FxHashSet::default(),
        };
        for (i, l) in f.body.locals.iter().enumerate() {
            types.note(l.ty, good.contains(&LocalId(i as u32)));
        }
        visit_ref::block(&f.body.block, &mut types);
        let Types {
            mut all,
            other,
            generic,
            ..
        } = types;
        // In a generic function a type parameter may be one of them.
        if generic {
            continue;
        }
        all.retain(|t| !other.contains(t));
        out.insert(d, Values { made: all, other });
    }
    out
}

fn body_of<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a FnDef> {
    match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => Some(f),
        _ => None,
    }
}

/// The functions that return only what literals make.
struct Returning<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// What is known; while a function is looked at, that it doesn't: one that calls itself is not followed.
    known: FxHashMap<DefId, bool>,
}

impl<'a, 'm> Returning<'a, 'm> {
    fn new(cx: &'a Ctx<'m>) -> Self {
        Returning {
            cx,
            known: FxHashMap::default(),
        }
    }

    fn plain(&mut self, d: DefId) -> bool {
        if let Some(&known) = self.known.get(&d) {
            return known;
        }
        self.known.insert(d, false);
        let Some(f) = body_of(self.cx, d) else {
            return false;
        };
        let simple = f.generics == 0 && f.captures.is_empty() && !f.is_async && !f.is_generator;
        // A chain of calls this long is no literal's way.
        if !simple || self.known.len() > 10_000 {
            return false;
        }
        let good = good_locals(self.cx, f, &mut |d| self.plain(d));
        let mut returns = Returns {
            good: &good,
            plain: &mut |d| self.plain(d),
            all: true,
            any: false,
        };
        visit_ref::block(&f.body.block, &mut returns);
        if let Some(e) = f.body.block.value.as_deref() {
            returns.note(e);
        }
        let plain = returns.any && returns.all;
        self.known.insert(d, plain);
        plain
    }
}

/// Does a function return only what literals make?
struct Returns<'v> {
    good: &'v FxHashSet<LocalId>,
    plain: &'v mut dyn FnMut(DefId) -> bool,
    all: bool,
    any: bool,
}

impl Returns<'_> {
    fn note(&mut self, e: &Expr) {
        self.any = true;
        self.all = self.all && literal(e, self.good, self.plain);
    }
}

impl Visit for Returns<'_> {
    fn stmt(&mut self, s: &hir::Stmt) {
        if let S::Return(Some(e)) = &s.kind {
            self.note(e);
        }
    }
}

/// Is `e` a number, a text or the like, or an object made from a literal, in every branch? `good`: the
/// variables that hold only such; `plain`: the functions that return only such.
fn literal(e: &Expr, good: &FxHashSet<LocalId>, plain: &mut dyn FnMut(DefId) -> bool) -> bool {
    match &e.kind {
        E::Lit(_) => true,
        E::AdtLit {
            converted: Conversion::No,
            spread: None,
            ..
        } => true,
        E::Variant { args, .. } => args.iter().all(|x| literal(x, good, plain)),
        E::Local(l, _) => good.contains(l),
        E::If { then, els, .. } => literal(then, good, plain) && literal(els, good, plain),
        E::Match { arms, .. } => arms.iter().all(|a| literal(&a.body, good, plain)),
        E::Block(b) => b.value.as_deref().is_some_and(|x| literal(x, good, plain)),
        E::WrapSome(x) | E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } => {
            literal(x, good, plain)
        }
        E::Call { callee, args } => match callee {
            Callee::Def(d, _) => plain(*d),
            Callee::Intrinsic(I::Share) => args.iter().all(|x| literal(x, good, plain)),
            _ => false,
        },
        _ => false,
    }
}

/// The variables of `f` that hold only what literals make: none that is a parameter or that a closure
/// captures, and each only ever given such a value.
fn good_locals(cx: &Ctx, f: &FnDef, plain: &mut dyn FnMut(DefId) -> bool) -> FxHashSet<LocalId> {
    let mut good: FxHashSet<LocalId> = (0..f.body.locals.len() as u32).map(LocalId).collect();
    for l in (f.params.iter().map(|p| p.local)).chain(f.captures.iter().map(|c| c.inner)) {
        good.remove(&l);
    }
    // Until nothing more falls out: a variable may be given another's value.
    loop {
        let before = good.len();
        let mut gives = Gives {
            cx,
            good: &good,
            plain: &mut *plain,
            out: vec![],
            assigned: vec![],
        };
        visit_ref::block(&f.body.block, &mut gives);
        let out = gives.out;
        out.iter().for_each(|l| {
            good.remove(l);
        });
        if good.len() == before {
            return good;
        }
    }
}

/// Collects the variables that are given something else.
struct Gives<'v, 'm> {
    cx: &'v Ctx<'m>,
    good: &'v FxHashSet<LocalId>,
    plain: &'v mut dyn FnMut(DefId) -> bool,
    out: Vec<LocalId>,
    /// Where variables are assigned to whole.
    assigned: Vec<Span>,
}

impl Gives<'_, '_> {
    fn is(&mut self, e: &Expr) -> bool {
        literal(e, self.good, self.plain)
    }

    /// What pattern `p` binds of a value, one that literals make if `of`. A part that it takes of an
    /// object, an array or a tuple is not followed.
    fn bound(&mut self, p: &Pat, of: bool) {
        match &p.kind {
            PatKind::Binding(l, _) if !of => self.out.push(*l),
            PatKind::Variant { args, .. } | PatKind::Or(args) => {
                args.iter().for_each(|p| self.bound(p, of));
            }
            PatKind::Some(p) => self.bound(p, of),
            PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| self.bound(p, false)),
            PatKind::Tuple(ps) => ps.iter().for_each(|p| self.bound(p, false)),
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.bound(p, false));
                self.out.extend(*rest);
            }
            _ => {}
        }
    }
}

impl Visit for Gives<'_, '_> {
    fn stmt(&mut self, s: &hir::Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => {
                if !self.is(e) {
                    self.out.push(*local);
                }
            }
            S::LetPat { pat, init } => {
                let of = self.is(init);
                self.bound(pat, of);
            }
            S::ForOf { binding, .. } => self.bound(binding, false),
            S::Try {
                catch: Some((l, _)),
                ..
            } => self.out.extend(*l),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } => {
                if let E::Local(l, _) = place.kind {
                    self.assigned.push(place.span);
                    if !self.is(value) {
                        self.out.push(l);
                    }
                }
            }
            E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.out.push(l);
                }
            }
            E::Match { scrutinee, arms } => {
                let of = self.is(scrutinee);
                for Arm { pat, .. } in arms {
                    self.bound(pat, of);
                }
            }
            // The closure may give it another value.
            E::Closure(d) => {
                let captures = body_of(self.cx, *d).map(|f| &f.captures);
                let outer = captures.into_iter().flatten().map(|c| c.outer);
                self.out.extend(outer);
            }
            // A variable lent to be written is given what the callee has.
            E::Local(l, hir::UseMode::BorrowMut) if !self.assigned.contains(&e.span) => {
                self.out.push(*l);
            }
            _ => {}
        }
    }
}

/// The types of `views` that a body has values of, and those of them that something else gives too.
struct Types<'v, 'm> {
    cx: &'v Ctx<'m>,
    generic: bool,
    views: &'v dyn Fn(TyId) -> bool,
    good: &'v FxHashSet<LocalId>,
    plain: &'v mut dyn FnMut(DefId) -> bool,
    all: FxHashSet<TyId>,
    other: FxHashSet<TyId>,
    /// The types whose unions were looked into.
    unions: FxHashSet<TyId>,
}

impl Types<'_, '_> {
    /// A value of type `t`, `made` from a literal or not.
    fn note(&mut self, t: TyId, made: bool) {
        self.generic |= self.cx.has_type_params(t);
        if (self.views)(t) {
            self.all.insert(t);
            if !made {
                self.other.insert(t);
            }
        }
        if !made && self.unions.insert(t) {
            self.members(t);
        }
    }

    /// The members of the unions in `t`, a type of something not made here: each may be one it holds.
    fn members(&mut self, t: TyId) {
        let mut of = vec![];
        self.cx.ty.visit(t, &mut |k| {
            if let TyKind::Adt(d, args) = k {
                of.push((*d, !args.is_empty()));
            }
        });
        for (d, generic) in of {
            let DefInfo::Enum(e) = &self.cx.info[d.0 as usize] else {
                continue;
            };
            self.generic |= generic;
            let payloads = e.variants.iter().flat_map(|v| v.payload.iter().copied());
            payloads.for_each(|p| self.note(p, false));
        }
    }
}

impl Visit for Types<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        // (Most are numbers, texts and the like.)
        if matches!(
            self.cx.ty.kind(e.ty),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit
        ) {
            return;
        }
        let made = literal(e, self.good, self.plain);
        self.note(e.ty, made);
    }
}

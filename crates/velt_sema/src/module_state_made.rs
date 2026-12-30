//! Which bodies have only objects that literals made, for the check of what a lock's callback reaches
//! (module_state_any.rs, #8059). A value of an object type the program converts an `any` to may be an object
//! of any class; one that a literal made is of none.
//!
//! Where a value goes needs no following: every function a body calls is looked at in the same way, and is
//! refused by itself where it has one that isn't known. So a body's are known when none comes into it: as a
//! parameter or a captured variable, by an expression that isn't made of others of its own ([`passes_on`]),
//! or in a variable that no such expression gives its value ([`Own`]).

use rustc_hash::FxHashSet;

use super::any_uses::{held_in, is_list};
use super::locked_props::has_body;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, LocalId, Pat, Stmt, StmtKind as S,
    TyId,
};
use crate::spread_sources;
use crate::visit_ref::{self, Visit};

/// Is every value of function `d` that may be, or hold, one of a type that `counts` (an `any`, or a type an
/// `any` is converted to) made from literals, in it or in the functions it calls?
pub(super) fn all_made(cx: &Ctx, counts: &dyn Fn(TyId) -> bool, d: DefId) -> bool {
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return false;
    };
    let may_be_other = |t: TyId| holds(cx, counts, t, &mut FxHashSet::default());
    let mut own = Own {
        cx,
        may_be_other: &may_be_other,
        all: true,
        locals: FxHashSet::default(),
        of_proxies: FxHashSet::default(),
    };
    visit_ref::block(&f.body.block, &mut own);
    // (Its parameters, with what a closure captured, are among the others.)
    own.all
        && (f.body.locals.iter().enumerate())
            .all(|(i, l)| own.locals.contains(&LocalId(i as u32)) || !may_be_other(l.ty))
}

/// What a body gives itself.
struct Own<'a, 'm> {
    cx: &'a Ctx<'m>,
    may_be_other: &'a dyn Fn(TyId) -> bool,
    /// Every expression so far that may be another object is known.
    all: bool,
    /// The variables that have what an expression of the body gives. Not what a `catch` binds, nor an element
    /// of what doesn't say by its type that it has such.
    locals: FxHashSet<LocalId>,
    /// The expressions, by address, that run only where the object of a spread is a proxy (`crate::spread_sources`).
    /// One that a literal made is none, and the object is asked about itself.
    of_proxies: FxHashSet<*const Expr>,
}

impl Own<'_, '_> {
    /// `p` takes `x` apart.
    fn take(&mut self, p: &Pat, x: &Expr) {
        if (self.may_be_other)(x.ty) {
            visit_ref::pat(p, &mut Names(&mut self.locals));
        }
    }
}

impl Visit for Own<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if self.of_proxies.contains(&std::ptr::from_ref(e)) {
            return;
        }
        if let (Some(s), E::If { then, .. }) = (spread_sources::source(e), &e.kind) {
            if is_list(self.cx, s.fields.ty) {
                visit_ref::exprs_in(then, &mut |x| _ = self.of_proxies.insert(x));
            }
        }
        let other = self.may_be_other;
        self.all = self.all && (!other(e.ty) || passes_on(self.cx, e, other));
        if let E::Match { scrutinee, arms } = &e.kind {
            arms.iter().for_each(|a| self.take(&a.pat, scrutinee));
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, .. } => _ = self.locals.insert(*local),
            S::LetPat { pat, init: x }
            | S::ForOf {
                binding: pat,
                iter: x,
                ..
            } => self.take(pat, x),
            _ => {}
        }
    }
}

/// The names a pattern binds.
struct Names<'a>(&'a mut FxHashSet<LocalId>);

impl Visit for Names<'_> {
    fn local(&mut self, l: LocalId) {
        self.0.insert(l);
    }
}

/// Is a value of type `t` one of a type that `counts`, or may it hold one?
fn holds(cx: &Ctx, counts: &dyn Fn(TyId) -> bool, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    counts(t)
        || seen.insert(t)
            && held_in(cx, t)
                .into_iter()
                .any(|t| holds(cx, counts, t, seen))
}

/// Does `e` give a new object, or one that is of the body already: another expression's, a variable's, or what
/// one of the program's functions gives, which is looked at too? What isn't listed may give any.
fn passes_on(cx: &Ctx, e: &Expr, may_be_other: &dyn Fn(TyId) -> bool) -> bool {
    match &e.kind {
        E::Lit(_)
        | E::AdtLit { .. }
        | E::Variant { .. }
        | E::Local(..)
        | E::WrapSome(_)
        | E::UnwrapSome(..)
        | E::UnwrapVariant { .. }
        | E::If { .. }
        | E::Match { .. }
        | E::Block(_)
        | E::Assign { .. } => true,
        // An interface doesn't say what the objects behind it hold.
        E::Field { base, .. } => may_be_other(base.ty),
        E::Call { callee, .. } => match callee {
            // (A declaration of C's has no body that could be looked at.)
            Callee::Def(d, _) => {
                has_body(cx, *d) && (cx.try_fn(*d)).is_some_and(|f| !cx.modules[f.module].is_std)
            }
            Callee::Intrinsic(I::Share) => true,
            _ => false,
        },
        _ => false,
    }
}

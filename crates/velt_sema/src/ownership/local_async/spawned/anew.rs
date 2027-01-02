//! Whether what a body changes by a name is only ever a new value of its own (`o = new C(); o.n++` of a
//! parameter `o`), for the question what a closure that goes to another task changes
//! (`super::super::record`): what the name was given before is as it was.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::reach::bindings;
use super::flow::{holds_nothing, member, place, Flow};
use super::{unshared, Whose};

/// The new values of body `f`: its graph is made once something is asked of it.
pub(in super::super) struct NewValues<'f> {
    f: &'f FnDef,
    flow: Option<Flow>,
}

impl<'f> NewValues<'f> {
    pub(in super::super) fn of(f: &'f FnDef) -> Self {
        NewValues { f, flow: None }
    }

    /// Is what the body changes at `span`, place `e` or (`deep`) something in it, in a new value of its own on
    /// every way there?
    pub(in super::super) fn changed(
        &mut self,
        cx: &Ctx,
        (e, span): (&Expr, Span),
        deep: bool,
    ) -> bool {
        let Some((Whose::Local(l), fields)) = place(cx, e) else {
            return false;
        };
        let f = self.f;
        let flow = (self.flow).get_or_insert_with(|| Flow::new(cx, &f.body.block));
        let Some(all) = flow.changed_new(l, span, &fields) else {
            return false;
        };
        (all.iter()).all(|(l, fields, whole)| {
            let own = !deep && fields.len() < 2;
            own || *whole && holds_new(cx, f, *l, fields.first().map(String::as_str))
        })
    }
}

/// Does `field` of a value made of nothing that was there before (`None`: all of it) hold only such values
/// for as long as local `l` of `f` has it? Only where each use of `l` is one that puts nothing else into it,
/// and gives no other name to it or to a part of it: a number or a text read of it, a change to such or to a
/// new value, a method called with such arguments and with such a result, what the function returns, a name
/// for a part of it whose uses are such, and any use of another field.
fn holds_new(cx: &Ctx, f: &FnDef, l: LocalId, field: Option<&str>) -> bool {
    let mut of = vec![(l, field)];
    let mut at = 0;
    while let Some(&(l, field)) = of.get(at) {
        let mut uses = Uses {
            cx,
            l,
            field,
            all: 0,
            fit: 0,
            named: vec![],
        };
        walk::block(&f.body.block, &mut uses);
        if uses.all != uses.fit || of.len() > MAX_NAMES {
            return false;
        }
        for x in uses.named {
            if !of.contains(&(x, None)) {
                of.push((x, None));
            }
        }
        at += 1;
    }
    true
}

/// How many names of parts of one value are looked at.
const MAX_NAMES: usize = 16;

/// The uses of local `l`, and how many of them fit ([`holds_new`]).
struct Uses<'a, 'c> {
    cx: &'a Ctx<'c>,
    l: LocalId,
    field: Option<&'a str>,
    all: usize,
    fit: usize,
    /// The names given to parts of it.
    named: Vec<LocalId>,
}

impl Uses<'_, '_> {
    /// Is a value of type `t` a number, a text or the like, which holds nothing?
    fn flat(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Option(t, _) => self.flat(*t),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit => true,
            TyKind::Literal(_) => true,
            _ => false,
        }
    }

    fn adds_nothing(&self, e: &Expr) -> bool {
        self.flat(e.ty) || holds_nothing(e)
    }

    /// Is `e` another field of what the local has than the one asked about?
    fn elsewhere(&self, e: &Expr) -> bool {
        match (&e.kind, self.field) {
            (E::Field { base, index, .. }, Some(f)) => {
                matches!(unshared(base).kind, E::Local(l, _) if l == self.l)
                    && member(self.cx, base.ty, *index) != f
            }
            _ => false,
        }
    }

    /// Is `e` in such a field, which counts where it is read ([`Self::elsewhere`])?
    fn beside(&self, e: &Expr) -> bool {
        self.elsewhere(unshared(e)) || base(e).is_some_and(|b| self.beside(b))
    }

    /// Is `e` what is asked about, or a part of it that may hold something?
    fn held(&self, e: &Expr) -> bool {
        !self.flat(e.ty) && self.part(e) && !self.beside(e)
    }

    /// Is `e` the local, or a part of what it has?
    fn part(&self, e: &Expr) -> bool {
        match &unshared(e).kind {
            E::Local(l, _) => *l == self.l,
            _ => base(e).is_some_and(|b| self.part(b)),
        }
    }
}

/// What place `e` is a part of.
fn base(e: &Expr) -> Option<&Expr> {
    match &unshared(e).kind {
        E::Field { base, .. } | E::Index { base, .. } => Some(base),
        E::UnwrapSome(x, _) | E::Downcast(x) | E::UnwrapVariant { expr: x, .. } => Some(x),
        _ => None,
    }
}

impl Visit for Uses<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if self.elsewhere(e) {
            self.fit += 1;
            return;
        }
        let fits = match &e.kind {
            E::Local(l, _) => {
                self.all += usize::from(*l == self.l);
                false
            }
            E::Field { base: of, .. }
            | E::Index { base: of, .. }
            | E::UnwrapSome(of, _)
            | E::Downcast(of)
            | E::UnwrapVariant { expr: of, .. } => {
                !self.beside(of) && self.flat(e.ty) && !self.flat(of.ty) && self.part(of)
            }
            E::Assign { place, value }
                if !self.flat(place.ty) && self.part(place) && !self.beside(place) =>
            {
                matches!(place.kind, E::Local(..)) || self.adds_nothing(value)
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                ..
            } => false,
            // `if (v.next !== null)`, and what is in it by a name of its own.
            E::Match { scrutinee, arms } if self.held(scrutinee) => {
                let pats = arms.iter().flat_map(|a| bindings(&a.pat));
                self.named.extend(pats);
                true
            }
            E::Binary { lhs, rhs, .. } => {
                let sides = [lhs, rhs].map(|x| usize::from(self.held(x)));
                self.fit += sides.iter().sum::<usize>();
                false
            }
            E::Call { args, .. } => match args.split_first() {
                Some((of, rest)) if !self.flat(of.ty) && self.part(of) && !self.beside(of) => {
                    self.flat(e.ty) && rest.iter().all(|a| self.adds_nothing(a))
                }
                _ => false,
            },
            _ => false,
        };
        self.fit += usize::from(fits);
    }

    fn stmt(&mut self, s: &Stmt) {
        let (e, names) = match &s.kind {
            S::Return(Some(e)) => (e, vec![]),
            S::Let {
                local,
                init: Some(e),
            } => (e, vec![*local]),
            S::LetPat { pat, init } => (&**init, bindings(pat)),
            S::ForOf { binding, iter, .. } => (&**iter, bindings(binding)),
            _ => return,
        };
        if self.held(e) {
            self.fit += 1;
            self.named.extend(names);
        }
    }
}

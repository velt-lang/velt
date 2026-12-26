//! Whether a closure argument modifies or takes over what it captured (`modifies_capture`): when
//! it doesn't, a conflict between it and another argument is resolved by sharing the captured
//! value (`super::share_capture`).

use rustc_hash::FxHashSet;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, PatKind,
    Stmt, StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit::{self, VisitMut};

/// Does closure `c` modify or take over what it captured of enclosing variable `outer`? Through
/// the captured name or any name for (a part of) it: a binding initialized from it (`const a =
/// cap`, `const row = cap[0]`, destructuring), the elements of a loop or the bindings of a
/// `match` over it (unless each is an object of its own: a class instance, an interface or
/// `any` value), a share of it passed anywhere, or a closure it creates. Unknown cases count as
/// modifying.
///
/// With `inside`, changing the inside of a class instance, an interface value or an array the name
/// holds (calling a method that changes it, writing a field or an element) is not modifying it:
/// the closures given to the call are its only users of the object
/// ([`super::share_object_captures`]), so, as an argument that changes the inside of an object
/// another argument passes by reference (the module's rules), the closure shares the object, which
/// JS shares too (#4967). Assigning the name or taking the object over is modifying it still.
pub(super) fn modifies_capture(
    cx: &Ctx,
    c: DefId,
    outer: LocalId,
    depth: u32,
    inside: bool,
) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return true;
    };
    let Some(cap) = f.captures.iter().find(|k| k.outer == outer) else {
        return false;
    };
    if depth > 8 {
        return true;
    }
    let mut block = f.body.block.clone();
    // The names for the capture, until no binding adds one.
    let mut aliases = Aliasing {
        cx,
        f,
        inside,
        names: FxHashSet::from_iter([cap.inner]),
        inits: FxHashSet::default(),
        grew: false,
    };
    loop {
        aliases.grew = false;
        visit::block(&mut block, &mut aliases);
        if !aliases.grew {
            break;
        }
    }
    // A name `mutable` is assigned, or (a param, which a capture is) has its contents changed:
    // for a class instance or an array that is the change inside the object, allowed; an
    // assignment to it is found by the scan.
    if (aliases.names.iter())
        .any(|l| f.body.locals[l.0 as usize].mutable && !(inside && by_reference(cx, f, *l)))
    {
        return true;
    }
    let mut scan = Changes {
        cx,
        f,
        inside,
        names: &aliases.names,
        inits: &aliases.inits,
        depth,
        hit: false,
    };
    visit::block(&mut block, &mut scan);
    scan.hit
}

/// The local at the root of place `e`, through shares and conversions (`None` for a value that
/// is not a place, or a copy: `clone()`).
pub(super) fn alias_root(e: &Expr) -> Option<LocalId> {
    let mut x = e;
    loop {
        match &x.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => x = &args[0],
            E::Upcast(inner) | E::Downcast(inner) | E::WrapSome(inner) | E::Cast(inner) => {
                x = inner
            }
            E::Field { base, .. }
            | E::Index { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. } => x = base,
            E::Local(l, _) => return Some(*l),
            _ => return None,
        }
    }
}

/// Collects the names for a capture (`modifies_capture`).
struct Aliasing<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: &'a FnDef,
    /// As `modifies_capture`'s.
    inside: bool,
    names: FxHashSet<LocalId>,
    /// Spans of the initializers that bind a name (a share there is that name's).
    inits: FxHashSet<Span>,
    grew: bool,
}

impl Aliasing<'_, '_> {
    fn from(&mut self, init: &Expr) -> bool {
        alias_root(init).is_some_and(|l| self.names.contains(&l))
    }

    fn bind(&mut self, l: LocalId) {
        let ty = self.f.body.locals[l.0 as usize].ty;
        // A string read out of the capture is a value of its own: nothing done to it changes
        // the capture (#5049). So is a function (`[...this.subs]`, #5850), and with `inside` an
        // object, whose own inside may change.
        let own = self.cx.class_of(ty).is_some()
            || matches!(self.cx.ty.kind(ty), TyKind::Dyn(..) | TyKind::FnPtr { .. })
            || self.cx.is_string_value(ty)
            || self.inside && self.is_object(ty);
        if !own && self.names.insert(l) {
            self.grew = true;
        }
    }

    /// Is `ty` an object literal's type?
    fn is_object(&self, ty: TyId) -> bool {
        matches!(self.cx.ty.kind(ty), TyKind::Adt(d, _)
            if self.cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Anon))
    }

    fn bind_pat(&mut self, p: &Pat) {
        let mut ls = vec![];
        pat_locals(p, &mut ls);
        for l in ls {
            self.bind(l);
        }
    }
}

impl VisitMut for Aliasing<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } if self.from(init) => {
                self.inits.insert(init.span);
                self.bind(*local);
            }
            S::LetPat { pat, init } if self.from(init) => {
                self.inits.insert(init.span);
                self.bind_pat(pat);
            }
            S::ForOf { binding, iter, .. } if self.from(iter) => self.bind_pat(binding),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Match { scrutinee, arms } = &e.kind {
            if self.from(scrutinee) {
                for a in arms {
                    self.bind_pat(&a.pat);
                }
            }
        }
    }
}

/// Finds a change through one of the names (`modifies_capture`).
struct Changes<'a, 'm> {
    cx: &'a Ctx<'m>,
    f: &'a FnDef,
    /// A change inside a class instance or an array is allowed (`modifies_capture`).
    inside: bool,
    names: &'a FxHashSet<LocalId>,
    inits: &'a FxHashSet<Span>,
    depth: u32,
    hit: bool,
}

/// Does name `l` of closure `f` hold a class instance or an array, whose inside a change goes
/// to, while the name itself keeps the same object?
fn by_reference(cx: &Ctx, f: &FnDef, l: LocalId) -> bool {
    let ty = f.body.locals[l.0 as usize].ty;
    cx.class_of(ty).is_some() || matches!(cx.ty.kind(ty), TyKind::Array(_) | TyKind::Dyn(..))
}

impl Changes<'_, '_> {
    fn by_reference(&self, l: LocalId) -> bool {
        self.inside && by_reference(self.cx, self.f, l)
    }

    /// Is share `e` of a string part of a name (`strs[0][0]`), not of the name itself?
    fn string_part(&self, e: &Expr) -> bool {
        let E::Call { args, .. } = &e.kind else {
            return false;
        };
        self.cx.is_string_value(e.ty)
            && !matches!(args.first().map(|a| &a.kind), Some(E::Local(..)))
    }
}

impl VisitMut for Changes<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        let named = |x: &Expr| alias_root(x).is_some_and(|l| self.names.contains(&l));
        // A change inside the object a name holds by reference (#4967).
        let inside = |x: &Expr| alias_root(x).is_some_and(|l| self.by_reference(l));
        match &e.kind {
            // The name itself assigned (`cap = new Bag()`).
            E::Assign { place, .. } | E::CompoundAssign { place, .. } if matches!(place.kind, E::Local(l, _) if self.names.contains(&l)) => {
                self.hit = true
            }
            E::Local(l, UseMode::Move) if self.names.contains(l) => self.hit = true,
            E::Local(l, UseMode::BorrowMut) if self.names.contains(l) && !self.by_reference(*l) => {
                self.hit = true
            }
            E::Field {
                mode: UseMode::Move,
                ..
            }
            | E::Index {
                mode: UseMode::Move,
                ..
            }
            | E::UnwrapSome(_, UseMode::Move)
            | E::UnwrapVariant {
                mode: UseMode::Move,
                ..
            } if named(e) => self.hit = true,
            E::Field {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut)
            | E::UnwrapVariant {
                mode: UseMode::BorrowMut,
                ..
            } if named(e) && !inside(e) => self.hit = true,
            // Another reference to it, kept anywhere but a name the scan follows.
            // (Another holder of a class instance or an array the closures share is one more owner of
            // the counted object, as in JS: `() => <Counter count={count} />` keeps it in props.)
            // A string part is immutable: another holder of it changes nothing (#5049).
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                ..
            } if named(e)
                && !self.inits.contains(&e.span)
                && !inside(e)
                && !self.string_part(e) =>
            {
                self.hit = true
            }
            E::Closure(nc) => {
                for &l in self.names.iter() {
                    if modifies_capture(self.cx, *nc, l, self.depth + 1, self.inside) {
                        self.hit = true;
                    }
                }
            }
            _ => {}
        }
    }
}

/// The variables pattern `p` binds.
fn pat_locals(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|p| pat_locals(p, out))
        }
        PatKind::Array { elems, .. } => elems.iter().for_each(|p| pat_locals(p, out)),
        PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| pat_locals(p, out)),
        PatKind::Some(p) => pat_locals(p, out),
        _ => {}
    }
}

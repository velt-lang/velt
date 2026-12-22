//! May a closure make another reference to an object it captured, or to one on the way from it to
//! a part (`kept = b`, `list.push(b)`, a function that stores its param, a getter that returns
//! the field)? While a call borrows that object, its elements are held only when something else
//! refers to it as the call begins (velt_vir `stabilize.rs`, `unique_array_elem`): a reference
//! made meanwhile, and a change through it, would free what the call still reads. So
//! `overlap::share_written` shares such an argument for the call (#5472).
//!
//! What a use of the object does is known for a part read out of it, a comparison, an assignment
//! to it, a variable holding it, and a known function given it, whose body is followed: what it
//! returns is a use of the caller's. Any other use may keep it.

use rustc_hash::{FxHashMap, FxHashSet};

use super::intrinsic_code::{runs_program_code, Code};
use super::runs_code::hook_names;
use super::stores::{primitive, runs_methods, Stores};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Pat, Stmt,
    StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

/// How many functions one question follows; past that the object counts as kept.
const MAX_BODIES: usize = 128;

/// Whether code keeps an object it is given, or a part of it of one of the types `on_way`: those
/// of the objects from it to the borrowed one (`None`: not all known, so any object is).
pub(super) struct Walk<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    pub stores: &'a Stores,
    pub on_way: Option<Vec<TyId>>,
    /// The bodies followed, each for one of its locals. What each does.
    pub seen: FxHashMap<(DefId, LocalId), Found>,
}

/// What a body does with an object.
#[derive(Clone, Copy, Default)]
pub(super) struct Found {
    /// It may keep it.
    pub keeps: bool,
    /// It returns it, or one on the way.
    returns: bool,
}

impl std::ops::BitOrAssign for Found {
    fn bitor_assign(&mut self, o: Self) {
        self.keeps |= o.keeps;
        self.returns |= o.returns;
    }
}

const KEPT: Found = Found {
    keeps: true,
    returns: false,
};

impl Walk<'_, '_> {
    /// Does closure `c`, or a function it calls, keep its capture of `outer`? One that returns
    /// it gives it to code not known here.
    pub fn closure_keeps(&mut self, c: DefId, outer: LocalId) -> bool {
        let cx = self.cx;
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            return true;
        };
        f.captures.iter().filter(|k| k.outer == outer).any(|k| {
            k.mode == PassMode::Owned || {
                let found = self.body(c, f, k.inner);
                found.keeps || found.returns
            }
        })
    }

    /// What the body of `f` (function `d`) does with its local `l`.
    fn body(&mut self, d: DefId, f: &FnDef, l: LocalId) -> Found {
        if let Some(found) = self.seen.get(&(d, l)) {
            return *found;
        }
        if self.seen.len() >= MAX_BODIES {
            return KEPT;
        }
        // Until it is known: it keeps what the rest of this walk finds, and may return it.
        let open = Found {
            keeps: false,
            returns: true,
        };
        self.seen.insert((d, l), open);
        let mut v = Uses {
            walk: self,
            local: l,
            of: (d, f),
            known: FxHashSet::default(),
            skipped: FxHashSet::default(),
            found: Found::default(),
        };
        if let Some(e) = &f.body.block.value {
            v.returned(e);
        }
        visit_ref::block(&f.body.block, &mut v);
        let found = v.found;
        self.seen.insert((d, l), found);
        found
    }

    /// What `callees` do with their param `i` (`this` first).
    pub fn callees(&mut self, callees: &[DefId], i: usize) -> Found {
        let cx = self.cx;
        let mut found = Found::default();
        for d in callees {
            found |= match &cx.defs[d.0 as usize] {
                Some(Def::Fn(g)) => match g.params.get(g.captures.len() + i) {
                    Some(p) if p.mode != PassMode::Owned => self.body(*d, g, p.local),
                    _ => KEPT,
                },
                _ => KEPT,
            };
        }
        found
    }

    /// May a conversion hook of the program (`toString`, `valueOf`, …) keep the object it
    /// converts, or one on the way? Not std's, whose objects are its own.
    fn hooks_keep(&mut self) -> bool {
        let cx = self.cx;
        let of_program = |d: &DefId| !cx.modules[cx.fn_info(*d).module].is_std;
        let mut hooks: Vec<DefId> = (cx.hooked_classes.iter())
            .filter_map(|d| cx.adt(*d))
            .flat_map(|a| hook_names().filter_map(|m| a.methods.get(m)))
            .map(|m| m.def)
            .filter(of_program)
            .collect();
        hooks.sort_unstable();
        self.callees(&hooks, 0).keeps
    }

    /// Is a part of type `t` one of the objects on the way? One whose type is not known may be.
    fn is_on_way(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Option(x, _) => self.is_on_way(*x),
            _ => match &self.on_way {
                Some(ts) => ts.contains(&t) || self.open(t),
                None => !primitive(self.cx, t),
            },
        }
    }

    /// Does type `t` of a generic body stand for more than one type?
    fn open(&self, t: TyId) -> bool {
        let mut params = vec![];
        crate::types::collect_params(&self.cx.ty, t, &mut params);
        !params.is_empty()
    }
}

struct Uses<'w, 'a, 'm> {
    walk: &'w mut Walk<'a, 'm>,
    local: LocalId,
    /// The body walked: `local`'s.
    of: (DefId, &'w FnDef),
    /// Uses whose parent says what they do: they keep nothing.
    known: FxHashSet<*const Expr>,
    /// Code that does not run for an object of a known type ([`Self::expr`], `HoldsDynamic`).
    skipped: FxHashSet<*const Expr>,
    found: Found,
}

/// Collects every expression.
struct All<'s>(&'s mut FxHashSet<*const Expr>);

impl Visit for All<'_> {
    fn expr(&mut self, e: &Expr) {
        self.0.insert(e as *const Expr);
    }
}

/// The value `e` converts or makes another reference to.
fn source(e: &Expr) -> &Expr {
    match &e.kind {
        E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::Upcast(x) | E::Cast(x) => source(x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => source(&args[0]),
        _ => e,
    }
}

/// What the place `e` is a part of, or the same object under another type.
fn base(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::Field { base, .. }
        | E::Index { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Downcast(base)
        | E::Upcast(base) => Some(base),
        _ => None,
    }
}

/// Is `e` the test whether a type parameter stands for `any`?
fn is_dynamic_test(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::HoldsDynamic),
            ..
        }
    )
}

/// Is `e` a place used where it is, not a new reference to it or a value moved out of it?
fn lent(e: &Expr) -> bool {
    match &e.kind {
        E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::Upcast(x) | E::Cast(x) => lent(x),
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => matches!(m, UseMode::Borrow | UseMode::BorrowMut),
        E::Call { callee, .. } => !matches!(callee, Callee::Intrinsic(Intrinsic::Share)),
        _ => false,
    }
}

impl Uses<'_, '_, '_> {
    /// Is `e` the local, a place in it or what a call given it returns, and the object itself or
    /// one on the way?
    fn tracked(&mut self, e: &Expr) -> bool {
        let (mut x, mut whole) = (source(e), true);
        while let Some(b) = base(x) {
            whole &= !matches!(x.kind, E::Field { .. } | E::Index { .. });
            x = source(b);
        }
        let ours = match &x.kind {
            E::Local(l, _) => *l == self.local,
            // A number or text is no object.
            E::Call { callee, args }
                if !matches!(callee, Callee::Intrinsic(_)) && !primitive(self.walk.cx, x.ty) =>
            {
                self.call(callee, args).returns
            }
            _ => false,
        };
        ours && (whole || self.walk.is_on_way(source(e).ty))
    }

    /// The use `e`, and the references it is made through, keep nothing.
    fn know(&mut self, e: &Expr) {
        let mut x = e;
        loop {
            self.known.insert(x as *const Expr);
            x = match &x.kind {
                E::ToDyn { expr, .. } | E::WrapSome(expr) | E::Upcast(expr) | E::Cast(expr) => expr,
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } if args.len() == 1 => &args[0],
                _ => return,
            };
        }
    }

    /// The body returns `e`.
    fn returned(&mut self, e: &Expr) {
        if self.tracked(e) {
            self.found.returns = true;
            self.know(e);
        }
    }

    /// Does `p` bind an object on the way, which may be kept under the new name?
    fn binds_on_way(&self, p: &Pat) -> bool {
        (crate::ownership::derived::pat_locals(p).iter())
            .any(|l| (self.walk).is_on_way(self.of.1.body.locals[l.0 as usize].ty))
    }

    /// What a call does with the arguments that are the object.
    fn call(&mut self, callee: &Callee, args: &[Expr]) -> Found {
        let callees = self.walk.stores.callees(self.walk.cx, callee, args);
        self.given(callees.as_deref(), args, 0)
    }

    /// The arguments of a call of `callees` (`None`: code not known), the first one param `first`.
    fn given(&mut self, callees: Option<&[DefId]>, args: &[Expr], first: usize) -> Found {
        let mut found = Found::default();
        for (i, a) in args.iter().enumerate() {
            if !self.tracked(a) {
                continue;
            }
            let f = match callees {
                Some(ds) => self.walk.callees(ds, i + first),
                None => KEPT,
            };
            if !f.keeps {
                self.know(a);
            }
            found |= f;
        }
        found
    }
}

impl Visit for Uses<'_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            // Another name for it, followed as this one is.
            S::Let {
                local,
                init: Some(init),
            } if !self.skipped.contains(&(init as *const Expr)) && self.tracked(init) => {
                let (d, f) = self.of;
                self.found |= self.walk.body(d, f, *local);
                self.know(init);
            }
            S::ForOf { iter, .. } => self.know(iter),
            S::LetPat { pat, init } if !self.binds_on_way(pat) => self.know(init),
            S::Expr(e) => self.know(e),
            S::Return(Some(e)) => self.returned(e),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.found.keeps || self.skipped.contains(&(e as *const Expr)) {
            return;
        }
        let cx = self.walk.cx;
        let known = self.known.contains(&(e as *const Expr));
        if base(e).is_some() || matches!(e.kind, E::Local(..)) {
            if !known && self.tracked(e) {
                self.found.keeps = true;
            } else if let Some(b) = base(e) {
                self.know(b);
            }
            return;
        }
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => self.know(place),
            E::Binary { lhs, rhs, .. } if primitive(cx, e.ty) => {
                self.know(lhs);
                self.know(rhs);
            }
            E::Unary { expr, .. } | E::Cast(expr) if primitive(cx, e.ty) => self.know(expr),
            E::Match { scrutinee, arms } => {
                if !arms.iter().any(|a| self.binds_on_way(&a.pat)) {
                    self.know(scrutinee);
                }
            }
            // `${q}` of a `q: T`, where `T` may be `any`: the text of an `any`, which takes a
            // reference of its own. An object's is made in the other branch, by the same hooks.
            E::If { cond, then, .. } if is_dynamic_test(cond) => {
                visit_ref::expr(then, &mut All(&mut self.skipped));
            }
            E::Closure(d) => self.found.keeps |= self.walk.closure_keeps(*d, self.local),
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                // One it takes for itself (`list.push(q)`) is a new reference, or the one moved.
                for a in args {
                    if !lent(a) || !primitive(cx, e.ty) || !self.tracked(a) {
                        continue;
                    }
                    let converts = runs_program_code(*i) == Code::Hooks
                        && !matches!(cx.ty.kind(a.ty), TyKind::Dyn(..));
                    if !runs_methods(cx, *i, a) || converts && !self.walk.hooks_keep() {
                        self.know(a);
                    }
                }
            }
            E::Call { callee, args } => {
                let f = self.call(callee, args);
                self.found.keeps |= f.keeps || f.returns && !known && !primitive(cx, e.ty);
            }
            E::New { def, args, .. } => {
                let ctor = cx.adt(*def).and_then(|a| a.ctor);
                let f = self.given(ctor.as_ref().map(std::slice::from_ref), args, 1);
                self.found.keeps |= f.keeps;
            }
            _ => {}
        }
    }
}

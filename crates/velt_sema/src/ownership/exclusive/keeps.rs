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
use super::keeps_types::Args;
use super::runs_code::hook_names;
use super::stores::{primitive, runs_methods, Stores};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Pat, Stmt,
    StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

/// How many functions one question follows; past that the object counts as kept.
const MAX_BODIES: usize = 128;
/// How many rounds ([`Walk::settled`]); past that too.
const MAX_ROUNDS: usize = 8;

/// Whether code keeps an object it is given, or a part of it of one of the types `on_way`: those
/// of the objects from it to the borrowed one (`None`: not all known, so any object is).
pub(super) struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    stores: &'a Stores,
    on_way: Option<Vec<TyId>>,
    /// What each body followed does, so far.
    seen: FxHashMap<Followed, Found>,
    /// What the last round found ([`Walk::settled`]).
    last: FxHashMap<Followed, Found>,
    /// The bodies being followed, and those asked for meanwhile.
    following: FxHashSet<Followed>,
    asked: FxHashSet<Followed>,
}

/// A body followed for one of its locals, and what its type parameters stand for.
type Followed = (DefId, LocalId, Args);

/// What a body does with an object.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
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

impl<'a, 'm> Walk<'a, 'm> {
    pub fn new(cx: &'a Ctx<'m>, stores: &'a Stores, on_way: Option<Vec<TyId>>) -> Self {
        Walk {
            cx,
            stores,
            on_way,
            seen: FxHashMap::default(),
            last: FxHashMap::default(),
            following: FxHashSet::default(),
            asked: FxHashSet::default(),
        }
    }

    /// The answer of `ask`. Functions that call each other in a circle are asked for while they
    /// are followed: they do nothing in the first round, and what the round before found in each
    /// after it, until nothing changes.
    pub fn settled(&mut self, ask: impl Fn(&mut Self) -> bool) -> bool {
        for _ in 0..MAX_ROUNDS {
            let keeps = ask(self);
            let of = |m: &FxHashMap<Followed, Found>, k| m.get(k).copied().unwrap_or_default();
            if keeps || (self.asked.iter()).all(|k| of(&self.seen, k) == of(&self.last, k)) {
                return keeps;
            }
            self.last = std::mem::take(&mut self.seen);
            self.asked.clear();
        }
        true
    }

    /// Does closure `c`, or a function it calls, keep its capture of `outer`? One that returns
    /// it gives it to code not known here.
    pub fn closure_keeps(&mut self, c: DefId, outer: LocalId, tys: &Args) -> bool {
        let cx = self.cx;
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            return true;
        };
        f.captures.iter().filter(|k| k.outer == outer).any(|k| {
            k.mode == PassMode::Owned || {
                let found = self.body(c, f, k.inner, tys);
                found.keeps || found.returns
            }
        })
    }

    /// What the body of `f` (function `d`) does with its local `l`.
    fn body(&mut self, d: DefId, f: &FnDef, l: LocalId, tys: &Args) -> Found {
        let key = (d, l, tys.clone());
        if let Some(found) = self.seen.get(&key).copied() {
            if self.following.contains(&key) {
                self.asked.insert(key);
            }
            return found;
        }
        if self.seen.len() >= MAX_BODIES {
            return KEPT;
        }
        let before = self.last.get(&key).copied().unwrap_or_default();
        self.seen.insert(key.clone(), before);
        self.following.insert(key.clone());
        let mut v = Uses {
            walk: self,
            local: l,
            of: (d, f),
            tys,
            known: FxHashSet::default(),
            skipped: FxHashSet::default(),
            found: Found::default(),
        };
        if let Some(e) = &f.body.block.value {
            v.returned(e);
        }
        visit_ref::block(&f.body.block, &mut v);
        let found = v.found;
        self.following.remove(&key);
        self.seen.insert(key, found);
        found
    }

    /// What `callees` do with their param `i` (`this` first); `tys`: their type parameters.
    pub fn callees(&mut self, callees: &[DefId], i: usize, tys: &Args) -> Found {
        let cx = self.cx;
        let mut found = Found::default();
        for d in callees {
            found |= match &cx.defs[d.0 as usize] {
                Some(Def::Fn(g)) => match g.params.get(g.captures.len() + i) {
                    Some(p) if p.mode != PassMode::Owned => self.body(*d, g, p.local, tys),
                    _ => KEPT,
                },
                // C gets an address, no reference.
                _ if cx.fn_info(*d).kind == FnKind::Extern => Found::default(),
                _ => KEPT,
            };
        }
        found
    }

    /// What the function value a call runs, one of the program's, does with argument `i`: those
    /// whose param may be one of the objects on the way, and that give what the call does, a
    /// value of type `ret`, are asked. `stored`: it is read from where it was kept, so it is no
    /// closure that is only passed to a call (`Stores::passed`).
    pub fn values(&mut self, i: usize, ret: TyId, stored: bool) -> Found {
        let cx = self.cx;
        let stores = self.stores;
        let mut found = Found::default();
        // std checked before the program is known (`crate::units`): the value may be any of its.
        if cx.makes_unit() {
            return KEPT;
        }
        stores.looked_around.set(true);
        for d in &stores.values {
            let info = cx.fn_info(*d);
            if stored && stores.passed.contains(d) {
                continue;
            }
            found |= match info.params.get(i) {
                _ if info.rest && i + 1 >= info.params.len() => KEPT,
                Some(p) if self.may_give(info.ret, ret) && self.may_take(p.ty) => {
                    let this = usize::from(info.this.is_some());
                    self.callees(&[*d], i + this, &Args::unknown())
                }
                // It takes no such argument, or drops it.
                _ => Found::default(),
            };
            if found.keeps {
                break;
            }
        }
        found
    }

    /// May a function value with result `t` be called for a `ret`? One of nothing is not called
    /// for a number, nor one of a number for text.
    fn may_give(&self, t: TyId, ret: TyId) -> bool {
        use TyKind::{Bool, Float, Int, Str, Unit};
        let (t, ret) = (self.cx.ty.kind(t), self.cx.ty.kind(ret));
        !(matches!(ret, Int(_) | Float(_) | Bool | Str)
            && matches!(t, Int(_) | Float(_) | Bool | Str | Unit))
            || t == ret
    }

    /// May a param of type `p`, of a function value, be given one of the objects on the way? One
    /// of a class or interface may be of another it is given as.
    fn may_take(&self, p: TyId) -> bool {
        let strip = |t: TyId| match self.cx.ty.kind(t) {
            TyKind::Option(x, _) => *x,
            _ => t,
        };
        let p = strip(p);
        let one = |w: TyId| match (self.cx.ty.kind(p), self.cx.ty.kind(strip(w))) {
            (TyKind::Adt(..), TyKind::Adt(..)) => true,
            (TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Map(..) | TyKind::Adt(..), _) => {
                Args::unknown().may_be(self.cx, p, strip(w))
            }
            _ => !primitive(self.cx, p),
        };
        !primitive(self.cx, p) && (self.on_way.as_ref()).is_none_or(|ws| ws.iter().any(|w| one(*w)))
    }

    /// May a conversion hook of the program (`toString`, `valueOf`, …) keep the object it
    /// converts, or one on the way? Not std's, whose objects are its own.
    fn hooks_keep(&mut self) -> bool {
        let cx = self.cx;
        // std checked before the program is known, as in [`Self::values`].
        if cx.makes_unit() {
            return true;
        }
        self.stores.looked_around.set(true);
        let of_program = |d: &DefId| !cx.modules[cx.fn_info(*d).module].is_std;
        let mut hooks: Vec<DefId> = (cx.hooked_classes.iter())
            .filter_map(|d| cx.adt(*d))
            .flat_map(|a| hook_names().filter_map(|m| a.methods.get(m)))
            .map(|m| m.def)
            .filter(of_program)
            .collect();
        hooks.sort_unstable();
        self.callees(&hooks, 0, &Args::unknown()).keeps
    }

    /// Is a part of type `t`, of a body with the type parameters `tys`, one of the objects on the
    /// way? One whose type is not known may be.
    fn is_on_way(&self, t: TyId, tys: &Args) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Option(x, _) => self.is_on_way(*x, tys),
            _ => match &self.on_way {
                Some(ws) => ws.iter().any(|w| match self.cx.ty.kind(*w) {
                    TyKind::Option(w, _) => tys.may_be(self.cx, t, *w),
                    _ => tys.may_be(self.cx, t, *w),
                }),
                None => !primitive(self.cx, t),
            },
        }
    }
}

/// What a call runs.
enum Ran<'a> {
    /// One of these functions.
    These(&'a [DefId]),
    /// A function value not known where it is called, which gives this; and whether it is read
    /// from a field, an element or a module variable.
    AValue(TyId, bool),
    /// Code nothing says anything about.
    Unknown,
}

struct Uses<'w, 'a, 'm> {
    walk: &'w mut Walk<'a, 'm>,
    local: LocalId,
    /// The body walked: `local`'s.
    of: (DefId, &'w FnDef),
    /// What its type parameters stand for.
    tys: &'w Args,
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

/// Is the function value `e` read from a field, an element or a module variable?
fn stored(e: &Expr) -> bool {
    match &e.kind {
        E::Field { .. } | E::Index { .. } | E::Global(_) => true,
        _ => base(e).is_some_and(stored),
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
        ours && (whole || self.walk.is_on_way(source(e).ty, self.tys))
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
            .any(|l| (self.walk).is_on_way(self.of.1.body.locals[l.0 as usize].ty, self.tys))
    }

    /// What a call does with the arguments that are the object.
    fn call(&mut self, callee: &Callee, args: &[Expr]) -> Found {
        let callees = self.walk.stores.callees(self.walk.cx, callee, args);
        let tys = callee_types(self.walk.cx, self.tys, callee);
        let ran = match (callees.as_deref(), callee) {
            (Some(ds), _) => Ran::These(ds),
            (None, Callee::Indirect(c)) => match self.walk.cx.ty.kind(c.ty) {
                TyKind::FnPtr { ret, .. } => Ran::AValue(*ret, stored(c)),
                _ => Ran::Unknown,
            },
            (None, _) => Ran::Unknown,
        };
        self.given(ran, args, 0, &tys)
    }

    /// The arguments of a call that runs `ran`, the first one param `first`.
    fn given(&mut self, ran: Ran<'_>, args: &[Expr], first: usize, tys: &Args) -> Found {
        let mut found = Found::default();
        for (i, a) in args.iter().enumerate() {
            if !self.tracked(a) {
                continue;
            }
            let f = match &ran {
                Ran::These(ds) => self.walk.callees(ds, i + first, tys),
                Ran::AValue(ret, stored) => self.walk.values(i, *ret, *stored),
                Ran::Unknown => KEPT,
            };
            if !f.keeps {
                self.know(a);
            }
            found |= f;
        }
        found
    }
}

/// What the type parameters of `callee`, called from a body with `tys`, stand for.
pub(super) fn callee_types(cx: &Ctx, tys: &Args, callee: &Callee) -> Args {
    match callee {
        Callee::Def(_, args) => tys.of_call(cx, args),
        Callee::Indirect(c) => match &c.kind {
            E::FnRef(_, args) => tys.of_call(cx, args),
            // A closure of this body has its parameters.
            E::Closure(_) => tys.clone(),
            _ => Args::unknown(),
        },
        _ => Args::unknown(),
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
                self.found |= self.walk.body(d, f, *local, self.tys);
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
            E::Closure(d) => self.found.keeps |= self.walk.closure_keeps(*d, self.local, self.tys),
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
            E::New {
                def,
                type_args,
                args,
            } => {
                let ctor = cx.adt(*def).and_then(|a| a.ctor);
                let tys = self.tys.of_call(cx, type_args);
                let ran = match &ctor {
                    Some(c) => Ran::These(std::slice::from_ref(c)),
                    None => Ran::Unknown,
                };
                let f = self.given(ran, args, 1, &tys);
                self.found.keeps |= f.keeps;
            }
            _ => {}
        }
    }
}

//! What the values of a `with` callback may reach: every local of the callback, and of the
//! closures it creates, gets a set of *regions* — `IN` (the locked value: the callback's
//! parameter), `OUT` (the callback's captured state). A local bound to an expression reaches
//! what the expression mentions; a fresh local (`const tmp = new T()`) reaches nothing until
//! something is stored into it, and then what was stored (a fixpoint over the bodies,
//! `super::stores`; flow-insensitive). A closure's captures reach what the captured variables
//! reach; the parameters of one passed to a call reach what the call's other arguments reach
//! (`v.items.forEach((x) => out.push(x))`), and those of any other closure reach both regions.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::facts::Facts;
use super::gives::{held, Sums};
use super::later::Stored;
use super::links::{Link, Links};
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, FnDef, LocalId, Pat, PatKind, TyId, TyKind};
use crate::visit;

/// May reach the locked value.
pub(super) const IN: u8 = 1;
/// May reach the callback's captured state.
pub(super) const OUT: u8 = 2;
/// May reach a variable the callback took along into the lock (`super::moves`): released under
/// the lock, so a part of it may go into the value as it is, but not into the outside state.
pub(super) const MOVED: u8 = 4;
/// Went through a container of the callback's own that holds objects of both sides (`super::given`): of a part
/// of it isn't told which side it is of.
pub(super) const MIXED: u8 = 8;
/// Made in the callback, and it, or a part of it, went into the locked value: into the outside state it goes as a
/// copy, as a part of the value does.
pub(super) const GIVEN: u8 = 16;
/// Made in the callback, and a call that gets it as it is put it, or a part of it, outside: into the locked value it
/// goes as a copy from there on.
pub(super) const LEFT: u8 = 32;

pub(super) type Key = (DefId, LocalId);

/// See [`Regions::both`].
pub(super) type BothSides = (Span, Option<String>, Span, bool);

/// The regions of the locals of a callback and its closures.
pub(super) struct Regions {
    pub(super) bits: FxHashMap<Key, u8>,
    /// A closure's capture local → the captured variable (in the creating body).
    pub(super) alias: FxHashMap<Key, Key>,
    /// The callback's parameter and captures: storing into them is a store across the boundary
    /// (assigning any other local only rebinds it).
    pub(super) homes: FxHashSet<Key>,
    /// Captured variables of each closure (in the creating body).
    captured: FxHashMap<DefId, Vec<LocalId>>,
    /// Parameters of each closure (after its captures).
    pub(super) params: FxHashMap<DefId, Vec<LocalId>>,
    /// Function values called or passed in the bodies that are resolved to closures among the
    /// bodies (their spans): their bodies are checked, so calls need not copy anything.
    pub(super) resolved: FxHashSet<Span>,
    /// The closures among what each resolved function value may be, and what the bodies return
    /// (`super::given`).
    pub(super) closures: FxHashMap<Span, Vec<DefId>>,
    pub(super) results: FxHashMap<DefId, Rc<Vec<Expr>>>,
    pub(super) calls_followed: std::cell::Cell<u32>,
    /// The callback's captures: its capture local → the captured variable (in the function
    /// making the callback).
    callback_captures: FxHashMap<LocalId, LocalId>,
    /// The callback.
    pub(super) callback: DefId,
    /// The named functions among what each resolved function value may be.
    pub(super) named: FxHashMap<Span, Vec<DefId>>,
    /// Where something of the outside goes into the value: the body, and the call or the value stored.
    pub(super) entered: FxHashSet<(DefId, Span)>,
    /// Set when [`Regions::add`] grew a set (the fixpoint goes on).
    pub(super) changed: bool,
    /// The callback is an `RwLock`'s `read` callback (`Some(true)`: one nested in another's).
    pub(super) read: Option<bool>,
    /// The types the value a `read` callback reads may hold (`lock_types`).
    pub(super) lock_tys: FxHashSet<TyId>,
    /// One of `lock_tys` may hide a value of any type (`lock_types`), or a `catch` binding of
    /// such a type may hold what the value throws (`Regions::caught`).
    pub(super) lock_opaque: bool,
    /// The types of each body's locals.
    local_tys: FxHashMap<DefId, Vec<TyId>>,
    /// Variables of a `read` callback's bodies holding a closure it made, stored into the
    /// caller's containers while still used (body, variable, store; `super::made_copied`).
    pub(super) made_stored: Vec<(DefId, LocalId, Span)>,
    /// Closure literals a `read` callback's bodies store into the caller's containers (body,
    /// closure, store; `super::wrapped_changers`).
    pub(super) stored_literals: Vec<(DefId, DefId, Span)>,
    /// Variables of the bodies declared with a closure literal → that closure.
    pub(super) made_fns: FxHashMap<Key, DefId>,
    /// Variables declared with a new object (`const h = new Holder()`, an object literal).
    pub(super) made_locals: FxHashSet<Key>,
    /// Variables bound to a place rooted in another variable of the bodies (`const d = c`,
    /// `const r = c.rows`) → those roots: what is stored into the first reaches the root too.
    pub(super) roots: FxHashMap<Key, Vec<Key>>,
    /// What the variables may be a part of, or hold (`super::links`).
    pub(super) links: Links<Key>,
    /// What the program's functions do with their arguments (`super::summary`).
    pub(super) sums: Rc<Sums>,
    /// The sets hold what the variables reach by themselves: stores are followed through
    /// `links` from now on. Before, a store into what belongs to the outside is not told yet from
    /// one into an object made here.
    pub(super) follow: bool,
    /// Variables of the bodies bound to a call's result (`const g = first(mine)`).
    pub(super) call_locals: FxHashSet<Key>,
    /// Variables of the bodies that hold a new container or object literal, and never another (`super::given`).
    pub(super) own_new: FxHashSet<Key>,
    /// The closures that are only called, each call of which is known (`super::given`).
    pub(super) only_called: FxHashSet<DefId>,
    /// Calls that put one object into the locked value and outside it (`super::both`): where, the function's name, the
    /// argument outside, and whether that is sure.
    pub(super) both: Vec<BothSides>,
    /// Values stored as copies, each into an object that goes into the locked value (`super::taken_in`).
    pub(super) taken: FxHashSet<Span>,
    /// Something is [`GIVEN`].
    pub(super) some_given: bool,
    /// Of each closure among the bodies: may its call make a promise from what it captured (`super::kept`)?
    pub(super) promise_makers: FxHashMap<DefId, bool>,
    /// Where calls put a part of an object of the callback's own, which the variable may reach, outside as itself
    /// ([`LEFT`]), and the loops of the bodies.
    pub(super) left_at: FxHashMap<Key, Vec<(DefId, Span)>>,
    pub(super) loops: Vec<Span>,
    /// The variables declared as an object that a call made and stored into the locked value (`super::made`).
    pub(super) given_back: FxHashSet<Key>,
    /// Captured variables stored into what may be of the locked value or a part of what the callback made
    /// ([`MIXED`]), or through a call that hands them back (`super::handed_back`), with where.
    pub(super) mixed: Vec<(LocalId, Span, Stored)>,
    /// Stores of a variable of the bodies into the caller's containers (body, variable, where).
    pub(super) outed: Vec<(DefId, LocalId, Span)>,
    /// Stores of what may be the caller's objects into a variable of the bodies (body, variable,
    /// where): after the variable was stored into the caller's containers, an error.
    pub(super) inbound: Vec<(DefId, LocalId, Span)>,
}

impl Regions {
    /// The starting regions of callback `c` and the closures in `bodies` (`c`'s included).
    /// `moved`: the callback's captures that moved into the lock (`super::moves`).
    pub(super) fn new(c: DefId, bodies: &mut [(DefId, FnDef)], moved: &FxHashSet<LocalId>) -> Self {
        let mut r = Regions {
            bits: FxHashMap::default(),
            alias: FxHashMap::default(),
            homes: FxHashSet::default(),
            captured: FxHashMap::default(),
            params: FxHashMap::default(),
            resolved: FxHashSet::default(),
            named: FxHashMap::default(),
            closures: FxHashMap::default(),
            results: FxHashMap::default(),
            calls_followed: Default::default(),
            callback_captures: FxHashMap::default(),
            callback: c,
            entered: FxHashSet::default(),
            changed: false,
            read: None,
            lock_tys: FxHashSet::default(),
            lock_opaque: false,
            local_tys: FxHashMap::default(),
            made_stored: vec![],
            stored_literals: vec![],
            made_fns: FxHashMap::default(),
            made_locals: FxHashSet::default(),
            roots: FxHashMap::default(),
            links: Links::default(),
            sums: Rc::default(),
            follow: false,
            call_locals: FxHashSet::default(),
            own_new: FxHashSet::default(),
            only_called: FxHashSet::default(),
            both: vec![],
            taken: FxHashSet::default(),
            some_given: false,
            promise_makers: FxHashMap::default(),
            left_at: FxHashMap::default(),
            loops: vec![],
            given_back: FxHashSet::default(),
            mixed: vec![],
            outed: vec![],
            inbound: vec![],
        };
        let Sites { parent, passed, .. } = closure_sites(bodies);
        for (d, f) in bodies.iter() {
            let n = f.captures.len();
            let params: Vec<LocalId> = f.params[n..].iter().map(|p| p.local).collect();
            for k in &f.captures {
                match parent.get(d) {
                    Some(&p) if *d != c => {
                        r.alias.insert((*d, k.inner), (p, k.outer));
                    }
                    // The callback's, or those of a closure made outside it that it calls
                    // (`super::values`): outside state.
                    _ => {
                        let region = match *d == c && moved.contains(&k.inner) {
                            true => MOVED,
                            false => OUT,
                        };
                        r.bits.insert((*d, k.inner), region);
                        r.homes.insert((*d, k.inner));
                    }
                }
            }
            if *d == c {
                for &p in &params {
                    r.bits.insert((c, p), IN);
                    r.homes.insert((c, p));
                }
            } else if !passed.contains(d) {
                // Parameters of a closure not passed to a call may be given anything.
                for &p in &params {
                    r.bits.insert((*d, p), IN | OUT);
                }
            }
            if *d == c {
                r.callback_captures = f.captures.iter().map(|k| (k.inner, k.outer)).collect();
            }
            r.captured
                .insert(*d, f.captures.iter().map(|k| k.outer).collect());
            r.params.insert(*d, params);
            r.local_tys
                .insert(*d, f.body.locals.iter().map(|l| l.ty).collect());
        }
        r
    }

    /// Capture `l` of callback `c` is taken for a variable of its own that holds nothing yet.
    pub(super) fn forget(&mut self, c: DefId, l: LocalId) {
        self.bits.remove(&(c, l));
        self.homes.remove(&(c, l));
    }

    /// A store in body `d`, at `at`, of what reaches `b` into what reaches `dest`.
    pub(super) fn enter(&mut self, d: DefId, at: Span, (dest, b): (u8, u8)) {
        if dest & IN != 0 && b & OUT != 0 {
            self.entered.insert((d, at));
        }
    }

    pub(super) fn key(&self, mut k: Key) -> Key {
        while let Some(&a) = self.alias.get(&k) {
            k = a;
        }
        k
    }

    /// The regions local `l` of body `d` may reach.
    pub(super) fn get(&self, d: DefId, l: LocalId) -> u8 {
        self.bits.get(&self.key((d, l))).copied().unwrap_or(0)
    }

    /// Local `l` of body `d` may reach `b` too.
    pub(super) fn add(&mut self, d: DefId, l: LocalId, b: u8) {
        let mut todo = vec![self.key((d, l))];
        let mut seen = FxHashSet::default();
        while let Some(k) = todo.pop() {
            if !seen.insert(k) {
                continue;
            }
            let e = self.bits.entry(k).or_insert(0);
            if *e | b != *e {
                *e |= b;
                self.changed = true;
            }
            // What a variable naming a part of another's holds, that one holds too.
            if let Some(rs) = self.roots.get(&k) {
                let rs = rs
                    .iter()
                    .map(|r| self.key(*r))
                    .filter(|r| !self.homes.contains(r));
                todo.extend(rs.collect::<Vec<Key>>());
            }
        }
    }

    /// Local `l` of body `d` and the variables it may name the object (or a part) of, through
    /// `link`s either way (`const d = c`): a store into one is a store into the others.
    pub(super) fn same_object(&self, d: DefId, l: LocalId) -> Vec<Key> {
        let mut out = vec![self.key((d, l))];
        let mut i = 0;
        while i < out.len() && out.len() < 64 {
            let k = out[i];
            let mut next: Vec<Key> = vec![];
            if let Some(rs) = self.roots.get(&k) {
                next.extend(rs.iter().map(|r| self.key(*r)));
            }
            for (from, rs) in &self.roots {
                if rs.iter().any(|r| self.key(*r) == k) {
                    next.push(self.key(*from));
                }
            }
            for n in next {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
            i += 1;
        }
        out
    }

    /// Local `l` of body `d` names a part of local `root` (of body `of`).
    pub(super) fn link(&mut self, d: DefId, l: LocalId, (of, root): Key) {
        let (k, r) = (self.key((d, l)), (of, root));
        let rs = self.roots.entry(k).or_default();
        if !rs.contains(&r) {
            rs.push(r);
            self.changed = true;
        }
    }

    /// Local `l` of body `d` is `link` of the locals `to` of body `of`.
    pub(super) fn relate(&mut self, d: DefId, l: LocalId, link: Link, of: DefId, to: &[LocalId]) {
        let k = self.key((d, l));
        for &t in to {
            let t = self.key((of, t));
            self.changed |= self.links.add(k, link, t);
        }
    }

    /// What reaches `b` is stored into local `l` of body `d`, or (`part`) into a part of what it
    /// holds: the variables it may be a part of reach `b` too.
    pub(super) fn stored(&mut self, d: DefId, l: LocalId, b: u8, part: bool) {
        for (d, l) in self.links.stored(self.key((d, l)), part) {
            if !self.homes.contains(&(d, l)) {
                self.add(d, l, b);
            }
        }
    }

    /// The variables closure `n` captures (in the body that makes it).
    pub(super) fn captures(&self, n: DefId) -> Vec<LocalId> {
        self.captured.get(&n).cloned().unwrap_or_default()
    }

    /// Closure `n` captures `copy`, a variable of its own, as its `inner`, in place of `old`.
    pub(super) fn captures_copy(
        &mut self,
        n: DefId,
        inner: LocalId,
        (old, copy): (LocalId, LocalId),
    ) {
        self.alias.remove(&(n, inner));
        let of = self.captured.get_mut(&n).into_iter().flatten();
        of.filter(|l| **l == old).for_each(|l| *l = copy);
    }

    /// Variable `k`, which is or holds the closures `of` alone, reaches what they capture, and nothing else.
    pub(super) fn reaches_closures(&mut self, k: Key, of: &[DefId]) {
        let all = of.iter().flat_map(|n| self.captures(*n));
        let bits = all.fold(0, |b, l| b | self.get(k.0, l));
        self.bits.insert(k, bits);
    }

    /// The variable of the function making the callback that local `l` of body `d` is (a
    /// capture of the callback, or of a closure made in it), if any.
    pub(super) fn captured_var(&self, d: DefId, l: LocalId) -> Option<LocalId> {
        let (b, inner) = self.key((d, l));
        (b == self.callback)
            .then(|| self.callback_captures.get(&inner).copied())
            .flatten()
    }

    /// Is local `l` of body `d` the locked value or a captured variable?
    pub(super) fn is_home(&self, d: DefId, l: LocalId) -> bool {
        self.homes.contains(&self.key((d, l)))
    }

    /// A `catch` binding `l` of body `d` in a `read` callback, whose `try` block is `body`: it
    /// may hold whatever the block mentions (a value it throws, or one a function it calls on
    /// that value throws). When the binding's type may hide a value of any type (`unknown`, a
    /// function's thrown type not known here), any type may be a part of the value read
    /// (`lock_opaque`); otherwise it is the union of what the block can throw.
    pub(super) fn caught(&mut self, cx: &mut Ctx, d: DefId, l: LocalId, body: &crate::hir::Block) {
        struct Mentioned(Vec<LocalId>, Vec<DefId>);
        impl visit::VisitMut for Mentioned {
            fn expr(&mut self, e: &mut Expr) {
                if let E::Closure(n) = e.kind {
                    self.1.push(n);
                }
            }
            fn local(&mut self, l: &mut LocalId) {
                self.0.push(*l);
            }
        }
        let mut m = Mentioned(vec![], vec![]);
        visit::block(&mut body.clone(), &mut m);
        let mut b = m.0.iter().fold(0, |b, &x| b | self.get(d, x));
        for n in m.1 {
            let cs = self.captured.get(&n).cloned().unwrap_or_default();
            b = cs.iter().fold(b, |b, &x| b | self.get(d, x));
        }
        let ty = self
            .local_tys
            .get(&d)
            .and_then(|ts| ts.get(l.0 as usize).copied());
        if b & IN != 0 && !self.lock_opaque {
            let hides = ty.is_none_or(|t| lock_types(cx, t, &mut FxHashSet::default()));
            if hides {
                self.lock_opaque = true;
                self.changed = true;
            }
        }
        self.add(d, l, b);
    }
}

/// What a value of `e` may reach: the union of `local(l)` over the locals it mentions (through
/// the captured variables of a closure it makes, `captured(n)`). Copy values and strings
/// (immutable, with atomic counts) reach nothing.
pub(super) fn reach<F: Facts + ?Sized>(
    cx: &mut F,
    sums: &Sums,
    e: &Expr,
    local: &dyn Fn(LocalId) -> u64,
    captured: &dyn Fn(DefId) -> Vec<LocalId>,
) -> u64 {
    reach_by(cx, sums, e, local, captured, &mut |_, _, _| None)
}

/// What the call of a function value with these arguments gives, where that is known.
type Call<'a, F> = dyn FnMut(&mut F, &Expr, &[Expr]) -> Option<u64> + 'a;

/// [`reach`], where `call` may know better what the call of a function value with these arguments gives than
/// that it is a part of one of them or of what the function captured.
pub(super) fn reach_by<F: Facts + ?Sized>(
    cx: &mut F,
    sums: &Sums,
    e: &Expr,
    local: &dyn Fn(LocalId) -> u64,
    captured: &dyn Fn(DefId) -> Vec<LocalId>,
    call: &mut Call<F>,
) -> u64 {
    if cx.inert(e.ty) {
        return 0;
    }
    match &e.kind {
        E::Local(l, _) => local(*l),
        E::Closure(n) => captured(*n).iter().fold(0, |b, l| b | local(*l)),
        E::Lit(_) | E::Global(_) | E::FnRef(..) | E::Assign { .. } => 0,
        E::Block(b) => b
            .value
            .as_ref()
            .map_or(0, |v| reach_by(cx, sums, v, local, captured, call)),
        E::If { then, els, .. } => {
            reach_by(cx, sums, then, local, captured, call)
                | reach_by(cx, sums, els, local, captured, call)
        }
        E::Match { arms, .. } => arms.iter().fold(0, |b, a| {
            b | reach_by(cx, sums, &a.body, local, captured, call)
        }),
        // A copy of anything (`x.clone()`, `structuredClone(x)`) is a new value holding nothing
        // of either side.
        E::Call {
            callee: Callee::Intrinsic(crate::hir::Intrinsic::Clone),
            ..
        } => 0,
        E::Call {
            callee: Callee::Def(g, _),
            ..
        } if Some(*g) == cx.structured_clone() => 0,
        E::Call {
            callee: Callee::Def(g, _),
            args,
        } => match held(cx, sums, *g, args, captured) {
            Some((of, vars)) => {
                let b = vars.iter().fold(0, |b, l| b | local(*l));
                of.iter()
                    .fold(b, |b, a| b | reach_by(cx, sums, a, local, captured, call))
            }
            None => (args.iter()).fold(0, |b, a| b | reach_by(cx, sums, a, local, captured, call)),
        },
        _ => {
            let mut kids = vec![];
            children(e, &mut kids);
            let all =
                (kids.iter()).fold(0, |b, k| b | reach_by(cx, sums, k, local, captured, call));
            match &e.kind {
                E::Call {
                    callee: Callee::Indirect(f),
                    args,
                } if all != 0 => call(cx, f, args).map_or(all, |given| all & given),
                _ => all,
            }
        }
    }
}

/// The types a value of `t` may hold at any depth, `t` included: a union's members, and a
/// class's subclasses with the fields they add, and the types in a function type's signature,
/// count too. Returns whether one of them may hide a value of any type (an interface or `any`,
/// a type parameter, a closure's own type, a `shared` value, a generic subclass): then any type
/// may be a part of the value (`read_parts::read_part`).
pub(super) fn lock_types(cx: &mut Ctx, t: TyId, out: &mut FxHashSet<TyId>) -> bool {
    if out.contains(&t) {
        return false;
    }
    let opaque = matches!(
        cx.ty.kind(t),
        TyKind::Dyn(..)
            | TyKind::Param(_)
            | TyKind::Closure(_)
            | TyKind::Shared(_)
            | TyKind::Op(..)
    );
    if opaque {
        out.insert(t);
        return true;
    }
    if cx.is_copy(t) || cx.is_string_value(t) {
        return false;
    }
    if out.len() > 512 {
        return true;
    }
    out.insert(t);
    let mut opaque = false;
    let parts: Vec<TyId> = if let Some(ms) = cx.union_members(t) {
        ms
    } else if let Some(base) = cx.brand_base(t) {
        vec![base]
    } else {
        match cx.ty.kind(t).clone() {
            TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
            TyKind::Tuple(ts) => ts,
            TyKind::Map(k, v) | TyKind::Promise(k, v) | TyKind::Result(k, v) => vec![k, v],
            // What a function value gives its caller has the types of its signature: what it
            // returns or throws, and what it passes to the functions it is given.
            TyKind::FnPtr {
                mut params,
                ret,
                throws,
                ..
            } => {
                params.extend([ret, throws]);
                params
            }
            TyKind::Adt(d, _) if crate::names_cause::holds_no_cause(cx, d) => vec![],
            TyKind::Adt(d, args) => {
                let mut parts: Vec<TyId> = if let Some(a) = cx.adt(d) {
                    crate::names_errors::field_types(cx, &a.fields)
                } else if let Some(en) = cx.enum_info(d) {
                    en.variants.iter().flat_map(|v| v.payload.clone()).collect()
                } else {
                    return true;
                };
                parts = parts.into_iter().map(|f| cx.subst(f, &args)).collect();
                parts.extend(args.iter().copied());
                // A value of a class may be one of its subclasses, holding the fields they add.
                if cx.class_of(t).is_some() {
                    for s in subclasses(cx, d) {
                        match cx.adt(s) {
                            Some(sa) if sa.generics.names.is_empty() => {
                                parts.push(cx.ty.intern(TyKind::Adt(s, vec![])));
                            }
                            _ => opaque = true,
                        }
                    }
                }
                parts
            }
            _ => vec![],
        }
    };
    for p in parts {
        opaque |= lock_types(cx, p, out);
    }
    opaque
}

/// Can a value of `t` hold a shared (non-Copy, non-string) value somewhere inside it? Only a
/// store into such a place can make a part of one side reachable from the other.
pub(super) fn holds_shared(cx: &mut Ctx, t: TyId) -> bool {
    holds_shared_by(cx, t, &mut subclasses)
}

/// [`holds_shared`], with the classes `below` gives as those extending a class.
pub(super) fn holds_shared_by<'m>(cx: &mut Ctx<'m>, t: TyId, below: &mut Below<'_, 'm>) -> bool {
    holds_shared_in(cx, t, 0, below)
}

type Below<'a, 'm> = dyn FnMut(&mut Ctx<'m>, DefId) -> Vec<DefId> + 'a;

fn holds_shared_in<'m>(cx: &mut Ctx<'m>, t: TyId, depth: u32, below: &mut Below<'_, 'm>) -> bool {
    // A record with named members is a brand of its record.
    let t = cx.brand_base(t).unwrap_or(t);
    if depth > 8 || cx.is_copy(t) || cx.is_string_value(t) {
        return false;
    }
    let (parts, class): (Vec<TyId>, Option<DefId>) = match cx.ty.kind(t).clone() {
        TyKind::Array(e) | TyKind::Option(e, _) => (vec![e], None),
        TyKind::Tuple(ts) => (ts, None),
        TyKind::Adt(d, args) => {
            // A union (or another enum) may hold any of its members.
            let Some(a) = cx.adt(d) else {
                return true;
            };
            let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
            (
                fields.into_iter().map(|f| cx.subst(f, &args)).collect(),
                Some(d),
            )
        }
        TyKind::Promise(..) => return false,
        // Type parameters, interface and function values may hold anything.
        _ => return true,
    };
    let held = parts
        .into_iter()
        .any(|p| part_holds_shared(cx, p, depth, below));
    // A value of a class may be one of its subclasses: the fields they add count too.
    held || class.is_some_and(|d| {
        below(cx, d).into_iter().any(|s| {
            let own: Vec<TyId> = cx.adt(s).map_or(vec![], |a| {
                a.fields[a.own_fields_start..]
                    .iter()
                    .map(|f| f.ty)
                    .collect()
            });
            own.into_iter()
                .any(|p| part_holds_shared(cx, p, depth, below))
        })
    })
}

fn part_holds_shared<'m>(cx: &mut Ctx<'m>, p: TyId, depth: u32, below: &mut Below<'_, 'm>) -> bool {
    (cx.is_shared_value(p) && !cx.is_string_value(p)) || holds_shared_in(cx, p, depth + 1, below)
}

/// The classes extending class `d`, directly or not.
pub(super) fn subclasses(cx: &mut Ctx, d: DefId) -> Vec<DefId> {
    if cx.subclasses.is_none() && cx.units_stage == crate::units::Stage::App {
        crate::body::lazy_std::prepare_walk(cx);
        cx.subclasses = Some(crate::ownership::local_async::subclass_map(cx));
    }
    if cx.subclasses.is_none() {
        let mut map: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        let base_of = |cx: &Ctx, c: DefId| {
            cx.adt(c)
                .and_then(|a| a.base)
                .and_then(|b| cx.class_of(b))
                .map(|(b, _)| b)
        };
        for s in (0..cx.info.len() as u32).map(DefId) {
            let mut base = base_of(cx, s);
            // Bounded like `Ctx::class_extends`.
            for _ in 0..64 {
                let Some(b) = base else { break };
                map.entry(b).or_default().push(s);
                base = base_of(cx, b);
            }
        }
        cx.subclasses = Some(map);
    }
    cx.subclasses
        .as_ref()
        .and_then(|m| m.get(&d))
        .cloned()
        .unwrap_or_default()
}

/// A store of a value reaching `b` into a place reaching `dest` crosses the boundary. A moved
/// variable is released under the lock, so it shares with the value freely; with the outside
/// state it shares nothing, either way: a part of it stored outside could also be in the value.
pub(super) fn crosses(dest: u8, b: u8) -> bool {
    (dest & (IN | MOVED) != 0 && b & OUT != 0) || (dest & OUT != 0 && b & (IN | MOVED) != 0)
}

/// Where the closures of the bodies are made: the creating body, and whether one is passed
/// to a call.
struct Sites {
    /// The body being visited.
    body: DefId,
    parent: FxHashMap<DefId, DefId>,
    passed: FxHashSet<DefId>,
}

impl visit::VisitMut for Sites {
    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Closure(n) => {
                self.parent.entry(*n).or_insert(self.body);
            }
            E::Call { args, .. } => {
                for a in args {
                    if let E::Closure(n) = a.kind {
                        self.passed.insert(n);
                    }
                }
            }
            _ => {}
        }
    }
}

fn closure_sites(bodies: &mut [(DefId, FnDef)]) -> Sites {
    let mut sites = Sites {
        body: DefId(0),
        parent: FxHashMap::default(),
        passed: FxHashSet::default(),
    };
    for (d, f) in bodies.iter_mut() {
        sites.body = *d;
        visit::block(&mut f.body.block, &mut sites);
    }
    sites
}

/// The direct subexpressions of `e` whose values may become part of `e`'s value.
pub(super) fn children<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        E::Unary { expr: x, .. }
        | E::Cast(x)
        | E::Await(x)
        | E::WrapSome(x)
        | E::UnwrapSome(x, _)
        | E::UnwrapVariant { expr: x, .. }
        | E::Upcast(x)
        | E::Downcast(x)
        | E::ToDyn { expr: x, .. }
        | E::Field { base: x, .. }
        | E::Index { base: x, .. } => out.push(x),
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        E::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                out.push(c);
            }
            out.extend(args.iter());
        }
        E::AdtLit { fields: xs, .. }
        | E::Variant { args: xs, .. }
        | E::ArrayLit(xs)
        | E::Tuple(xs)
        | E::New { args: xs, .. } => out.extend(xs.iter()),
        _ => {}
    }
}

/// The locals a pattern binds.
pub(super) fn pat_locals(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().for_each(|x| pat_locals(x, out))
        }
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|x| pat_locals(x, out));
            out.extend(rest.iter().copied());
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| pat_locals(x, out)),
        PatKind::Some(x) => pat_locals(x, out),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
    }
}

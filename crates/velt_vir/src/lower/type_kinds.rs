//! What kind of type a monomorphic type is, for lowering's choices: the definitions behind it
//! (struct, class, enum, function), whether it is a class, a C-like enum, a union or a C pointer,
//! and whether `T | null` of it is one word with null for none (the null niche, types.rs).

use velt_sema::hir::{self, AdtKind, DefId, Mentions, TyId, TyKind};
use velt_sema::Walked;

use super::whole::Whole;
use super::{ice, Cx};
use crate::lower::record::Overview;

impl<'h> Cx<'h> {
    pub(super) fn adt_def(&self, d: DefId) -> &'h hir::AdtDef {
        match self.hir.def(d) {
            hir::Def::Adt(a) => a,
            _ => ice(format_args!(
                "expected a struct/class, not definition {}",
                d.0
            )),
        }
    }

    pub(super) fn enum_def(&self, d: DefId) -> &'h hir::EnumDef {
        match self.hir.def(d) {
            hir::Def::Enum(e) => e,
            _ => ice(format_args!("expected an enum, not definition {}", d.0)),
        }
    }

    pub(super) fn fn_def(&self, d: DefId) -> &'h hir::FnDef {
        match self.hir.def(d) {
            hir::Def::Fn(f) if f.is_name_only() => ice(format_args!(
                "`{}` was left unchecked, and its signature is asked for",
                f.name
            )),
            hir::Def::Fn(f) => f,
            _ => ice(format_args!(
                "expected a function definition, not definition {}",
                d.0
            )),
        }
    }

    /// The `[Symbol.dispose]()` drop hook of a struct/class definition.
    pub(super) fn dispose_of(&self, d: DefId) -> Option<DefId> {
        match self.hir.def(d) {
            hir::Def::Adt(a) => a.dispose,
            _ => None,
        }
    }

    /// May class `d`'s `[Symbol.dispose]()` hook keep the object it disposes of
    /// (`pool.push(this)`), or another hook of its hierarchy ([`keeping_roots`])? Such a class
    /// is counted and has a vtable, and its drop runs the hook on a reference of its own, once
    /// (glue/dispose_keeps.rs).
    pub(super) fn keeps_this(&self, d: DefId) -> bool {
        crate::lower::record::answer("keeps_this", d, |o| self.find_keeps_this(d, o))
    }

    fn find_keeps_this(&self, d: DefId, o: Overview<'_>) -> bool {
        let roots = self.keeps_roots.get_or_init(|| keeping_roots(self.hir, o));
        has_class_dispose(self.hir, d)
            && roots.contains(&super::boxing::hir_class_root(self.hir, d))
    }

    /// The slot of class `d`'s tables that holds its `VtableKey::Disposed` table (in that
    /// table, itself), when `d` keeps `this` ([`Self::keeps_this`]) and no class of its
    /// hierarchy is generic: one past the longest method table of the hierarchy, so every
    /// class of it has the slot at the same place. A kept object takes its new table from it
    /// (glue/dispose_keeps.rs) without asking which class it is.
    pub(super) fn disposed_link_slot(&self, d: DefId) -> Option<i128> {
        crate::lower::record::answer("disposed_link_slot", d, |o| {
            self.find_disposed_link_slot(d, o)
        })
    }

    fn find_disposed_link_slot(&self, d: DefId, o: Overview<'_>) -> Option<i128> {
        if !self.keeps_this(d) {
            return None;
        }
        let root = super::boxing::hir_class_root(self.hir, d);
        let slots = self.link_slots.get_or_init(|| {
            let mut out: rustc_hash::FxHashMap<DefId, Option<i128>> = Default::default();
            for (root, classes) in classes_by_root(self.hir, o) {
                let mut n = Some(0);
                for c in classes {
                    let a = self.adt_def(c);
                    n = n
                        .filter(|_| a.generics == 0)
                        .map(|n| n.max(a.vtable.len() as i128));
                }
                out.insert(root, n);
            }
            out
        });
        slots.get(&root).copied().flatten()
    }

    /// Is `t` a class instance type?
    pub(super) fn is_class(&self, t: TyId) -> bool {
        match self.types.kind(self.ph_rep(t)) {
            TyKind::Adt(d, _) => {
                matches!(self.hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Class)
            }
            _ => false,
        }
    }

    /// Enum whose variants carry no payload: represented by its `i64` discriminant.
    pub(super) fn is_c_like_enum(&self, d: DefId) -> bool {
        self.enum_def(d)
            .variants
            .iter()
            .all(|v| v.payload.is_empty())
    }

    /// Is `t` a union type (a compiler-generated enum, `EnumDef::is_union`)?
    pub(super) fn is_union(&self, t: TyId) -> bool {
        match self.types.kind(self.ph_rep(t)) {
            TyKind::Adt(d, _) => matches!(self.hir.def(*d), hir::Def::Enum(e) if e.is_union),
            _ => false,
        }
    }

    /// Is `t` a C pointer, velt/ffi's `Ptr<T>` (#3094)?
    pub(super) fn c_pointer(&self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        matches!(self.types.kind(t), TyKind::Ptr(_))
    }

    /// `Option<t>` uses the null pointer for none.
    pub(super) fn has_null_niche(&self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        self.is_class(t)
            || self.boxed(t)
            || matches!(
                self.types.kind(t),
                TyKind::Shared(_) | TyKind::Symbol | TyKind::Ptr(_)
            )
    }
}

/// Does class `d` have a `[Symbol.dispose]()` hook (its own or inherited)?
pub(super) fn has_class_dispose(hir: Whole<'_>, d: DefId) -> bool {
    matches!(hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Class && a.dispose.is_some())
}

/// The classes of each class hierarchy of the program, by its root.
fn classes_by_root(hir: Whole<'_>, o: Overview<'_>) -> rustc_hash::FxHashMap<DefId, Vec<DefId>> {
    let mut out: rustc_hash::FxHashMap<DefId, Vec<DefId>> = Default::default();
    for i in 0..hir.all_defs(o).len() {
        let c = DefId(i as u32);
        if matches!(hir.def(c), hir::Def::Adt(a) if a.kind == AdtKind::Class) {
            out.entry(super::boxing::hir_class_root(hir, c))
                .or_default()
                .push(c);
        }
    }
    out
}

/// The answers of [`Keeps::query`] to `queries` (function, parameter), asked in order of one
/// `Keeps`, as `keeping_roots` asks its hooks' (tests/keeps_walk.rs).
#[cfg(test)]
pub(crate) fn keeps_queries(hir: &hir::Program, queries: &[(DefId, usize)]) -> Vec<bool> {
    let mut k = Keeps {
        hir: Whole::new(hir),
        all: super::record::between(),
        memo: rustc_hash::FxHashMap::default(),
        visited: rustc_hash::FxHashSet::default(),
        cut: false,
        classes: None,
        slots: rustc_hash::FxHashMap::default(),
    };
    queries.iter().map(|&(f, i)| k.query(f, i)).collect()
}

/// The roots of the class hierarchies in which a `[Symbol.dispose]()` hook may keep `this`
/// ([`Cx::keeps_this`] of each class of one with a hook), in one pass over the classes: a hook
/// that takes `this` by value, or uses it other than through a field (`this.n`, `this.items`):
/// passes it to a call (`kept.push(this)`, `this.enroll()`, `keeper(this)`), aliases it
/// (`const me = this`) or gives it to a closure. What the hook's `this` is passed as (sema
/// borrows it for an overridden or an interface's method) does not decide it. The hierarchies
/// of the classes the program disposes of explicitly (`Program::disposed_explicitly`) are
/// handled the same way.
pub(super) fn keeping_roots(hir: Whole<'_>, o: Overview<'_>) -> rustc_hash::FxHashSet<DefId> {
    let mut out = rustc_hash::FxHashSet::default();
    let mut keeps = Keeps {
        hir,
        all: o,
        memo: rustc_hash::FxHashMap::default(),
        visited: rustc_hash::FxHashSet::default(),
        cut: false,
        classes: None,
        slots: rustc_hash::FxHashMap::default(),
    };
    for i in 0..hir.all_defs(o).len() {
        let d = DefId(i as u32);
        let hir::Def::Adt(a) = hir.def(d) else {
            continue;
        };
        let Some(m) = a.dispose.filter(|_| a.kind == AdtKind::Class) else {
            continue;
        };
        // A generator object's first field is its own `[resume, close, free]` table
        // (async_fn/gen_object.rs), where a marked class gets its vtable pointer (layout.rs): the
        // generator classes stay out (their hooks hand `this` to an intrinsic that keeps nothing,
        // and no class can extend them).
        let generator = [
            velt_common::std_item!(prelude_iter, "Generator"),
            velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
        ];
        if generator.contains(&a.name.as_str()) {
            continue;
        }
        // Code the program doesn't have never runs: a hook left unchecked, or one of a std module
        // the program doesn't load (a build by units with std's unit from disk has no body of it,
        // and one that checked std has a stub, so either would answer otherwise).
        if hir.unchecked().contains(&m) || matches!(hir.def(m), hir::Def::Absent) {
            continue;
        }
        // A hierarchy found to keep `this` already needs no other hook walked. A class the
        // program disposes of explicitly runs its hook at the call, and an object another
        // reference holds lives on with the table whose drop runs no hook
        // (`Program::disposed_explicitly`, glue/dispose_keeps.rs).
        let root = super::boxing::hir_class_root(hir, d);
        if out.contains(&root) {
            continue;
        }
        if hir.disposed_explicitly().contains(&d) || hook_keeps(&mut keeps, m) {
            out.insert(root);
        }
    }
    out
}

/// Does hook `m` take `this` by value, or use it other than through a field ([`keeping_roots`])?
fn hook_keeps(k: &mut Keeps<'_, '_>, m: DefId) -> bool {
    k.query(m, 0)
}

/// What [`hook_keeps`] found of the functions hooks pass `this` to, by function and parameter:
/// whether that parameter may be kept. "May keep" is reachability over the calls the walk
/// follows, so each query walks each parameter once.
struct Keeps<'h, 'o> {
    hir: Whole<'h>,
    all: Overview<'o>,
    memo: rustc_hash::FxHashMap<(DefId, usize), bool>,
    /// Parameters this query has walked or is walking: met again (recursion, or another path
    /// to one), it adds nothing, since a keeping use under it reaches the query's root anyway.
    visited: rustc_hash::FxHashSet<(DefId, usize)>,
    /// A walk met a visited parameter, so a `false` found under it isn't final.
    cut: bool,
    /// The classes of each hierarchy, by root (a virtual call's overrides), found on first use.
    classes: Option<rustc_hash::FxHashMap<DefId, Vec<DefId>>>,
    /// [`Keeps::slot_methods`], by root and slot.
    slots: rustc_hash::FxHashMap<(DefId, u32), Vec<DefId>>,
}

impl Keeps<'_, '_> {
    /// May function `f` keep its parameter `i`, as a query of its own: when it can't, nothing
    /// the walk visited can either, and each is remembered as such.
    fn query(&mut self, f: DefId, i: usize) -> bool {
        self.visited.clear();
        self.cut = false;
        let keeps = self.param_keeps(f, i);
        if !keeps {
            for &v in &self.visited {
                self.memo.insert(v, false);
            }
        }
        keeps
    }

    /// May function `f` keep its parameter `i`: take it by value, or use it other than through
    /// a field, or pass it to a call that may keep it? A function without a body (an extern)
    /// may.
    fn param_keeps(&mut self, f: DefId, i: usize) -> bool {
        if let Some(&k) = self.memo.get(&(f, i)) {
            return k;
        }
        if !self.visited.insert((f, i)) {
            self.cut = true;
            return false;
        }
        let outer_cut = std::mem::replace(&mut self.cut, false);
        let keeps = match self.hir.def(f) {
            hir::Def::Fn(fd) => match fd.params.get(i) {
                Some(p) if p.mode == hir::PassMode::Owned => true,
                Some(p) => {
                    let mut w = ThisUses {
                        keeps: self,
                        this: p.local,
                        found: false,
                    };
                    w.block(&fd.body.block);
                    w.found
                }
                None => true,
            },
            _ => true,
        };
        if keeps || !self.cut {
            self.memo.insert((f, i), keeps);
        }
        self.cut |= outer_cut;
        keeps
    }

    /// The distinct methods in `slot` of the tables of hierarchy `root`'s classes (an
    /// override's, and the one the others inherit), found once per slot.
    fn slot_methods(&mut self, root: DefId, slot: u32) -> Vec<DefId> {
        if let Some(ms) = self.slots.get(&(root, slot)) {
            return ms.clone();
        }
        let (hir, o) = (self.hir, self.all);
        let classes = self.classes.get_or_insert_with(|| classes_by_root(hir, o));
        let mut ms: Vec<DefId> = (classes.get(&root).into_iter().flatten())
            .filter_map(|&d| match hir.def(d) {
                hir::Def::Adt(a) => a.vtable.get(slot as usize).copied(),
                _ => None,
            })
            .collect();
        ms.sort_unstable_by_key(|d| d.0);
        ms.dedup();
        self.slots.insert((root, slot), ms.clone());
        ms
    }

    /// May a call through `callee` keep its argument `i`? Only a direct call and a class's
    /// virtual method (each override in the receiver's hierarchy) are followed.
    fn call_keeps(&mut self, callee: &hir::Callee, args: &[hir::Expr], i: usize) -> bool {
        match callee {
            hir::Callee::Def(f, _) => self.param_keeps(*f, i),
            hir::Callee::Virtual { slot } => {
                let Some(TyKind::Adt(c, _)) = args.first().map(|r| self.hir.types().kind(r.ty))
                else {
                    return true;
                };
                let root = super::boxing::hir_class_root(self.hir, *c);
                self.slot_methods(root, *slot)
                    .into_iter()
                    .any(|m| self.param_keeps(m, i))
            }
            _ => true,
        }
    }
}

/// The walk of [`Keeps::param_keeps`] over a function's body, for its parameter `this`.
struct ThisUses<'a, 'h, 'o> {
    keeps: &'a mut Keeps<'h, 'o>,
    this: hir::LocalId,
    found: bool,
}

impl ThisUses<'_, '_, '_> {
    fn block(&mut self, b: &hir::Block) {
        use hir::StmtKind as S;
        for st in &b.stmts {
            match &st.kind {
                S::Let { init: Some(e), .. } | S::LetPat { init: e, .. } | S::Expr(e) => {
                    self.expr(e)
                }
                S::Return(Some(e)) => self.expr(e),
                S::Let { init: None, .. } | S::Return(None) | S::Break(_) | S::Continue(_) => {}
                S::If { cond, then, els } => {
                    self.expr(cond);
                    self.block(then);
                    if let Some(e) = els {
                        self.block(e);
                    }
                }
                S::While {
                    cond, body, step, ..
                } => {
                    self.expr(cond);
                    self.block(body);
                    if let Some(e) = step {
                        self.expr(e);
                    }
                }
                S::ForOf { iter, body, .. } => {
                    self.expr(iter);
                    self.block(body);
                }
                S::Try {
                    body,
                    catch,
                    finally,
                } => {
                    self.block(body);
                    if let Some((_, c)) = catch {
                        self.block(c);
                    }
                    if let Some(f) = finally {
                        self.block(f);
                    }
                }
                S::Block(b) => self.block(b),
            }
        }
        if let Some(v) = &b.value {
            self.expr(v);
        }
    }

    fn expr(&mut self, e: &hir::Expr) {
        use hir::ExprKind as E;
        match &e.kind {
            // `this.f`, read or written: the field, not `this`.
            E::Field { base, .. } if matches!(base.kind, E::Local(l, _) if l == self.this) => {
                return;
            }
            E::Local(l, _) if *l == self.this => self.found = true,
            // `this` passed to a call the walk can follow (`this.close()`): kept only when the
            // callee may keep it.
            E::Call { callee, args }
                if args
                    .iter()
                    .any(|a| matches!(a.kind, E::Local(l, _) if l == self.this)) =>
            {
                for (i, a) in args.iter().enumerate() {
                    match a.kind {
                        E::Local(l, _) if l == self.this => {
                            self.found |= self.keeps.call_keeps(callee, args, i);
                        }
                        _ => self.expr(a),
                    }
                }
                if let hir::Callee::Indirect(f) = callee {
                    self.expr(f);
                }
                return;
            }
            E::Closure(c) => {
                if let hir::Def::Fn(cf) = self.keeps.hir.def(*c) {
                    self.found |= cf.captures.iter().any(|k| k.outer == self.this);
                }
            }
            E::Block(b) => self.block(b),
            _ => {}
        }
        super::frame_envs::children(e, &mut |x| self.expr(x));
    }
}

impl Cx<'_> {
    /// Does `t` mention a type parameter?
    pub(super) fn mentions_params(&self, t: TyId) -> bool {
        self.mentions_params_in(t, &mut Walked::default())
    }

    fn mentions_params_in(&self, t: TyId, walked: &mut Walked<()>) -> bool {
        // A type walked before mentions none: the first one found ends the walk.
        if walked.known(t).is_some() {
            return false;
        }
        let mut any = |ts: &[TyId]| ts.iter().any(|x| self.mentions_params_in(*x, walked));
        let found = match self.types.kind(t) {
            TyKind::Param(_) => true,
            TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) | TyKind::Tuple(ts) | TyKind::Op(_, ts) => {
                any(ts)
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => any(&[*e]),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => any(&[*a, *b]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => any(params) || any(&[*ret, *throws]),
            _ => false,
        };
        walked.done(t, ());
        found
    }

    /// [`subst`](Self::subst) without canonicalizing.
    pub(super) fn subst_raw(&mut self, t: TyId, targs: &[TyId]) -> TyId {
        if targs.is_empty() {
            return t;
        }
        // Most types asked about are the program's own fields', with nothing to replace.
        let may = |what| self.types.may_mention(t, what);
        if !may(Mentions::PARAM) && !may(Mentions::OP) {
            debug_assert_eq!(self.subst_in(t, targs, &mut Walked::default()), t);
            return t;
        }
        self.subst_in(t, targs, &mut Walked::default())
    }

    fn subst_in(&mut self, t: TyId, targs: &[TyId], walked: &mut Walked<TyId>) -> TyId {
        if let Some(r) = walked.known(t) {
            return r;
        }
        let r = self.subst_of(t, targs, walked);
        walked.done(t, r);
        r
    }

    fn subst_of(&mut self, t: TyId, targs: &[TyId], walked: &mut Walked<TyId>) -> TyId {
        // A placeholder (shape/) is a type argument, not a parameter: it stays.
        if self.is_ph(t) {
            return t;
        }
        let mut s = |cx: &mut Self, x: TyId| cx.subst_in(x, targs, walked);
        let k = match self.kind(t) {
            TyKind::Param(n) => {
                return *targs
                    .get(n as usize)
                    .unwrap_or_else(|| ice(format_args!("type parameter #{n} has no argument")))
            }
            TyKind::Adt(d, args) => TyKind::Adt(d, args.iter().map(|&a| s(self, a)).collect()),
            TyKind::Dyn(d, args) => TyKind::Dyn(d, args.iter().map(|&a| s(self, a)).collect()),
            TyKind::Op(o, args) => {
                let op = TyKind::Op(o, args.iter().map(|&a| s(self, a)).collect());
                let op = self.intern(op);
                if self.mentions_params(op) {
                    return op;
                }
                return self.reduce_op(op);
            }
            TyKind::Array(e) => TyKind::Array(s(self, e)),
            TyKind::Map(k, v) => TyKind::Map(s(self, k), s(self, v)),
            TyKind::Tuple(es) => TyKind::Tuple(es.iter().map(|&a| s(self, a)).collect()),
            TyKind::Option(e, n) => TyKind::Option(s(self, e), n),
            TyKind::Result(a, b) => TyKind::Result(s(self, a), s(self, b)),
            TyKind::Promise(v, e) => TyKind::Promise(s(self, v), s(self, e)),
            TyKind::Shared(e) => TyKind::Shared(s(self, e)),
            TyKind::Ptr(e) => TyKind::Ptr(s(self, e)),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => TyKind::FnPtr {
                params: params.iter().map(|&a| s(self, a)).collect(),
                ret: s(self, ret),
                throws: s(self, throws),
                rest,
            },
            _ => return t,
        };
        self.intern(k)
    }
}

//! Module constants that the whole program only uses in place (`const MENU = [["/", "Home"], …]`, read by
//! `for (const [to, text] of MENU)`), read without the module lock.
//!
//! The lock guards a slot that may change and counts that are not atomic. A list, a tuple or an object
//! that a literal makes is held by nothing but its slot. If then no code of the program hands it on,
//! nothing can write it, and nothing can hold it later. What is left is its count, which a loop over it
//! or a call given it would take for a while: it is a *frozen root* (frozen.rs), as the value in a
//! `shared<T>` is, which lowering reads where it lies and never counts, also in the functions and the
//! callback literals it is given to. So nothing of it is ever written once its slot is filled, and tasks
//! read it beside each other.
//!
//! **In place** is, for the constant and for each part of it with a count of its own (a row that is a
//! counted object, a pair):
//! - a field or an element of it is read, its length, or whether it is the same as another;
//! - a loop walks it, or a pattern takes it apart, whose bindings are used in place in turn;
//! - it is given to a param borrowed by a function called directly, which uses the param in place, or to
//!   a callback literal that such a function calls.
//!
//! A part without a count, or with an atomic one (a number, a text, an object that lies where it is
//! held) is copied out of it at will. Everything else keeps the constant behind the lock: a counted part
//! kept in a variable or a field, returned, captured by a function that may outlive the use, or given to
//! code chosen at run time. That it would be copied there (frozen.rs) is why: a copy is another object to
//! `===`.
//!
//! A regular expression literal without `g` and `y` is one of these: its `test` and `exec` read it in
//! place. With `g` or `y` they move its `lastIndex`, which a task expects nobody else to do before its
//! next `await`.
//!
//! Not under `velt dev`, where a save may replace the constant, nor in a worker's isolate, which has a
//! copy of its own.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{
    self, BinOp, Callee, DefId, ExprKind as E, Intrinsic as I, LocalId, PassMode, Pat, PatKind,
    StmtKind as S, TyId, TyKind, UnOp, UseMode,
};

use super::super::frame_envs::children;
use super::fixed::unshared;
use super::{walk_block_all, walk_expr_all, Cx, FnLower};
use crate::lower::record;

/// The constants only used in place.
pub(in crate::lower) type UsedInPlace = FxHashSet<DefId>;

impl FnLower<'_, '_> {
    /// Is global `d` a constant that is only used in place (module docs)?
    pub(in crate::lower) fn used_in_place(&mut self, d: DefId) -> bool {
        if self.cx.jit || self.slot_of(d).is_none() {
            return false;
        }
        record::answer("used_in_place", d, |_| self.cx.find_used_in_place(d))
    }

    /// [`Self::used_in_place`] of the constant in slot `slot`.
    pub(super) fn slot_used_in_place(&mut self, slot: u32) -> bool {
        let state = self.cx.hir.module_state();
        let d = state.and_then(|m| m.slots.get(slot as usize).copied());
        d.is_some_and(|d| self.used_in_place(d))
    }
}

impl Cx<'_> {
    pub(super) fn find_used_in_place(&mut self, d: DefId) -> bool {
        if self.used_in_place.is_none() {
            // Set first: what is asked below asks nothing of it.
            self.used_in_place = Some(UsedInPlace::default());
            if !self.has_isolates() && self.executor_loaded() {
                let found = self.constants_used_in_place();
                self.used_in_place = Some(found);
            }
        }
        self.used_in_place.as_ref().is_some_and(|s| s.contains(&d))
    }

    fn constants_used_in_place(&mut self) -> UsedInPlace {
        let hir = self.hir;
        let assigned = self.reassigned().clone();
        let state = hir.module_state();
        let slots = state.iter().flat_map(|m| &m.slots);
        let mut open: FxHashMap<DefId, Vec<DefId>> = slots
            .filter(|d| match hir.def(**d) {
                hir::Def::Global(g) => {
                    let made = made_here(hir, &g.init) || self.built_by_std(&g.init);
                    !g.weak && !assigned.contains(d) && made
                }
                _ => false,
            })
            .map(|d| (*d, vec![]))
            .collect();
        if open.is_empty() {
            return UsedInPlace::default();
        }
        // The definitions whose code names each.
        record::table(|o| {
            for d in (0..hir.all_defs(o).len() as u32).map(DefId) {
                let mut names = |e: &hir::Expr| {
                    if let E::Global(g) = e.kind {
                        if let Some(by) = open.get_mut(&g).filter(|by| by.last() != Some(&d)) {
                            by.push(d);
                        }
                    }
                };
                match hir.def(d) {
                    hir::Def::Fn(f) => walk_block_all(&f.body.block, &mut names),
                    hir::Def::Global(g) => walk_expr_all(&g.init, &mut names),
                    hir::Def::Adt(a) => (a.fields.iter())
                        .filter_map(|f| f.default.as_ref())
                        .for_each(|e| walk_expr_all(e, &mut names)),
                    _ => {}
                }
            }
        });
        let mut found = UsedInPlace::default();
        for (d, by) in open {
            let hir::Def::Global(g) = hir.def(d) else {
                continue;
            };
            let ty = self.canon(g.ty);
            // One without a count, or with atomic ones, needs no more than its slot (fixed.rs).
            if self.counts_atomically(ty, 0) {
                continue;
            }
            let mut uses = Uses {
                constant: (d, ty),
                seen: FxHashSet::default(),
                todo: vec![],
                out: None,
                cx: self,
            };
            by.iter().for_each(|f| uses.code_of(*f));
            while let (Some(next), None) = (uses.todo.pop(), uses.out) {
                uses.function(&next);
            }
            if uses.out.is_none() {
                found.insert(d);
            }
        }
        found
    }
}

/// std's functions that return a new list and keep nothing of it, by their names in the HIR.
const BUILDERS: [&str; 13] = [
    "std/lang/hooks/array::arrayFromLength",
    "std/lang/hooks/array::arrayFilled",
    "std/lang/hooks/range_array::arrayFilledOrThrow",
    "std/prelude/array::T[].map",
    "std/prelude/array::T[].filter",
    "std/prelude/array::T[].slice",
    "std/prelude/array::T[].concat",
    "std/prelude/array_nested::T[].flatMap",
    "std/prelude/sort::T[].toSorted",
    "std/prelude/array_edit::T[].toReversed",
    "std/prelude/array_edit::T[].toSpliced",
    "std/prelude/array_edit::T[].with",
    "std/prelude/string::string.split",
];

/// Is `f` one of them?
pub(in crate::lower) fn makes_new_list(hir: crate::lower::whole::Whole<'_>, f: DefId) -> bool {
    matches!(hir.def(f), hir::Def::Fn(f) if BUILDERS.contains(&f.name.as_str()))
}

impl Cx<'_> {
    /// Is `e` a list that one of std's [`BUILDERS`] makes, of elements without a count of their own?
    /// Those the callback gives may be held elsewhere too; the list is not.
    fn built_by_std(&mut self, e: &hir::Expr) -> bool {
        let e = unshared(e);
        let E::Call {
            callee: Callee::Def(f, _),
            ..
        } = &e.kind
        else {
            return false;
        };
        let builder = makes_new_list(self.hir, *f);
        let t = self.canon(e.ty);
        match self.kind(t) {
            TyKind::Array(x) if builder => {
                let x = self.canon(x);
                self.counts_atomically(x, 0) || !self.holds_counted(x)
            }
            _ => false,
        }
    }
}

/// Does `e` make a new value that nothing else holds, all its counted parts new as well?
fn made_here(hir: crate::lower::whole::Whole<'_>, e: &hir::Expr) -> bool {
    match &unshared(e).kind {
        E::Lit(_) | E::ConstArray(_) => true,
        E::Unary { expr, .. } | E::WrapSome(expr) | E::Cast(expr) => made_here(hir, expr),
        E::ArrayLit(es) | E::Tuple(es) => es.iter().all(|e| made_here(hir, e)),
        E::AdtLit {
            fields,
            spread: None,
            ..
        } => fields.iter().all(|e| made_here(hir, e)),
        E::New { def, args, .. } => is_regexp(hir, *def) && plain_regexp(args),
        E::Call {
            callee: Callee::Def(f, _),
            args,
        } => {
            matches!(hir.def(*f), hir::Def::Fn(f) if f.name.ends_with("regexp::RegExp.new"))
                && plain_regexp(args)
        }
        _ => false,
    }
}

fn is_regexp(hir: crate::lower::whole::Whole<'_>, d: DefId) -> bool {
    matches!(hir.def(d), hir::Def::Adt(a) if a.name == "std/text/regex/regexp::RegExp")
}

/// Does function `f` set the `lastIndex` of a regular expression? It is one atomic word, but a task that sets
/// and reads it in one turn would see what another task set in between, which JavaScript never shows.
fn sets_last_index(hir: crate::lower::whole::Whole<'_>, f: DefId) -> bool {
    let hir::Def::Fn(f) = hir.def(f) else {
        return false;
    };
    let method = f.name.strip_prefix("std/text/regex/regexp::RegExp.");
    method.is_some_and(|m| m == "set lastIndex" || m == velt_common::std_key!(set_last_index))
}

/// Are `args` of a regular expression a pattern and flags written there, without `g` and `y`?
fn plain_regexp(args: &[hir::Expr]) -> bool {
    fn text(e: &hir::Expr) -> Option<&str> {
        match &unshared(e).kind {
            E::Lit(hir::Lit::Str(s)) => Some(s),
            E::Lit(hir::Lit::Null) => Some(""),
            E::WrapSome(x) | E::Cast(x) | E::Upcast(x) => text(x),
            E::Variant { args, .. } if args.len() == 1 => text(&args[0]),
            _ => None,
        }
    }
    let mut args = args.iter().map(text);
    let pattern = args.next().flatten().is_some();
    pattern && args.all(|flags| flags.is_some_and(|f| !f.contains(['g', 'y'])))
}

/// Function `def` given a part of the constant.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Given {
    def: DefId,
    /// The locals that hold a part, with their types as they are there.
    parts: Vec<(LocalId, TyId)>,
    /// The function params given a callback literal, and the code of each.
    callbacks: Vec<(LocalId, DefId)>,
}

/// The walk over every use of one constant.
struct Uses<'a, 'h> {
    cx: &'a mut Cx<'h>,
    constant: (DefId, TyId),
    seen: FxHashSet<Given>,
    todo: Vec<Given>,
    /// The first use that is not in place.
    out: Option<&'static str>,
}

/// One function body: what its locals hold.
#[derive(Default)]
struct Body {
    parts: FxHashMap<LocalId, TyId>,
    callbacks: FxHashMap<LocalId, DefId>,
}

impl Uses<'_, '_> {
    fn no(&mut self, why: &'static str) {
        self.out.get_or_insert(why);
    }

    /// The code of `d`, which names the constant.
    fn code_of(&mut self, d: DefId) {
        match self.cx.hir.def(d) {
            hir::Def::Fn(_) => self.function(&Given {
                def: d,
                parts: vec![],
                callbacks: vec![],
            }),
            hir::Def::Global(g) => self.expr(&mut Body::default(), &g.init),
            _ => self.no("named elsewhere"),
        }
    }

    fn function(&mut self, given: &Given) {
        let hir::Def::Fn(f) = self.cx.hir.def(given.def) else {
            return self.no("given to what is no function");
        };
        let mut body = Body {
            parts: given.parts.iter().copied().collect(),
            callbacks: given.callbacks.iter().copied().collect(),
        };
        self.block(&mut body, &f.body.block);
    }

    /// The type of the place `e` when it is the constant or a part of it.
    fn place(&mut self, body: &Body, e: &hir::Expr) -> Option<TyId> {
        match &e.kind {
            E::Global(d) if *d == self.constant.0 => Some(self.constant.1),
            E::Local(l, _) => body.parts.get(l).copied(),
            E::Field { base, index, .. } => {
                let t = self.place(body, base)?;
                let t = self.cx.member_ty(t, *index);
                Some(self.cx.canon(t))
            }
            E::Index { base, .. } => {
                let t = self.place(body, base)?;
                match self.cx.kind(t) {
                    TyKind::Array(e) => Some(self.cx.canon(e)),
                    _ => {
                        self.no("an index of no array");
                        None
                    }
                }
            }
            E::UnwrapSome(base, _) => {
                let t = self.place(body, base)?;
                match self.cx.kind(t) {
                    TyKind::Option(e, _) => Some(self.cx.canon(e)),
                    _ => Some(t),
                }
            }
            E::UnwrapVariant { expr: x, .. } | E::Upcast(x) | E::Downcast(x) => {
                if self.place(body, x).is_some() {
                    self.no("seen as another type");
                }
                None
            }
            _ => None,
        }
    }

    /// [`Self::place`], of a part that [`Self::stays`]: the others are copied out.
    fn held(&mut self, body: &Body, e: &hir::Expr) -> Option<TyId> {
        let t = self.place(body, e)?;
        self.stays(t).then_some(t)
    }

    /// Is a `t` one that must stay where it is: a list, a pair, an object, which code it is handed to
    /// could change or count? Anything else is a value of its own wherever it is copied to.
    fn stays(&mut self, t: TyId) -> bool {
        !self.cx.counts_atomically(t, 0)
    }

    /// The code in the place `e` (an index), not the place itself.
    fn inside(&mut self, body: &mut Body, e: &hir::Expr) {
        match &e.kind {
            E::Field { base, .. } | E::UnwrapSome(base, _) => self.inside(body, base),
            E::Index { base, index, .. } => {
                self.inside(body, base);
                self.expr(body, index);
            }
            E::Global(_) | E::Local(..) => {}
            _ => self.expr(body, e),
        }
    }

    /// `e` read for a moment where it lies, if it is a part: its code is looked through.
    fn read(&mut self, body: &mut Body, e: &hir::Expr) {
        match self.place(body, e) {
            Some(_) => self.inside(body, e),
            None => self.expr(body, e),
        }
    }

    fn block(&mut self, body: &mut Body, b: &hir::Block) {
        for s in &b.stmts {
            self.stmt(body, s);
            // `if (!mayAlias(this)) { …; return; }`: what follows is for other lists.
            if let S::If { cond, then, .. } = &s.kind {
                let returns = matches!(then.stmts.last().map(|s| &s.kind), Some(S::Return(_)));
                if returns && self.known(body, cond) == Some(true) {
                    return;
                }
            }
        }
        if let Some(e) = &b.value {
            self.expr(body, e);
        }
    }

    fn stmt(&mut self, body: &mut Body, s: &hir::Stmt) {
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.expr(body, e)),
            S::LetPat { pat, init } => match self.held(body, init) {
                Some(t) => {
                    self.inside(body, init);
                    self.bind(body, pat, t);
                }
                None => self.expr(body, init),
            },
            S::Expr(e) => self.read(body, e),
            S::Return(e) => e.iter().for_each(|e| self.expr(body, e)),
            S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(body, cond);
                let known = self.known(body, cond);
                if known != Some(false) {
                    self.block(body, then);
                }
                if known != Some(true) {
                    els.iter().for_each(|b| self.block(body, b));
                }
            }
            S::While {
                cond,
                body: b,
                step,
                ..
            } => {
                self.expr(body, cond);
                self.block(body, b);
                step.iter().for_each(|e| self.expr(body, e));
            }
            S::ForOf {
                binding,
                iter,
                body: b,
                consume,
                ..
            } => {
                match self.place(body, iter) {
                    Some(t) => {
                        self.inside(body, iter);
                        match self.cx.kind(t) {
                            TyKind::Array(e) if !consume => {
                                let e = self.cx.canon(e);
                                self.bind(body, binding, e);
                            }
                            _ => self.no("consumed by a loop"),
                        }
                    }
                    None => self.expr(body, iter),
                }
                self.block(body, b);
            }
            S::Try {
                body: b,
                catch,
                finally,
            } => {
                self.block(body, b);
                catch.iter().for_each(|(_, b)| self.block(body, b));
                finally.iter().for_each(|b| self.block(body, b));
            }
            S::Block(b) => self.block(body, b),
        }
    }

    /// What `cond` is when it asks of a part what lowering knows: that it is of its very class and no
    /// subclass, as a literal made it, and that nothing changes it while it is read (frozen.rs).
    fn known(&mut self, body: &Body, cond: &hir::Expr) -> Option<bool> {
        match &cond.kind {
            E::Unary {
                op: UnOp::Not,
                expr,
            } => self.known(body, expr).map(|is| !is),
            E::Call {
                callee: Callee::Intrinsic(i @ (I::IsExactClass | I::MayAlias)),
                args,
            } => {
                self.place(body, args.first()?)?;
                Some(matches!(i, I::IsExactClass))
            }
            _ => None,
        }
    }

    /// `pat` takes a part of type `t` apart.
    fn bind(&mut self, body: &mut Body, pat: &Pat, t: TyId) {
        if !self.stays(t) {
            return;
        }
        match &pat.kind {
            PatKind::Wildcard | PatKind::None | PatKind::Lit(_) => {}
            PatKind::Binding(l, UseMode::Borrow) => {
                body.parts.insert(*l, t);
            }
            PatKind::Binding(..) => self.no("kept in a variable by a pattern"),
            PatKind::Tuple(ps) => {
                for (i, p) in (0..).zip(ps) {
                    let part = self.cx.member_ty(t, i);
                    let part = self.cx.canon(part);
                    self.bind(body, p, part);
                }
            }
            PatKind::Adt { fields } => {
                for (i, p) in fields {
                    let part = self.cx.member_ty(t, *i);
                    let part = self.cx.canon(part);
                    self.bind(body, p, part);
                }
            }
            PatKind::Array { elems, rest: None } => match self.cx.kind(t) {
                TyKind::Array(e) => {
                    let e = self.cx.canon(e);
                    elems.iter().for_each(|p| self.bind(body, p, e));
                }
                _ => self.no("taken apart as an array"),
            },
            PatKind::Some(p) => match self.cx.kind(t) {
                TyKind::Option(e, _) => {
                    let e = self.cx.canon(e);
                    self.bind(body, p, e);
                }
                _ => self.bind(body, p, t),
            },
            PatKind::Array { .. }
            | PatKind::Or(_)
            | PatKind::Variant { .. }
            | PatKind::InstanceOf(_) => self.no("taken apart by another pattern"),
        }
    }

    fn expr(&mut self, body: &mut Body, e: &hir::Expr) {
        if self.out.is_some() {
            return;
        }
        if let Some(t) = self.place(body, e) {
            let mode = match &e.kind {
                E::Local(_, m)
                | E::Field { mode: m, .. }
                | E::Index { mode: m, .. }
                | E::UnwrapSome(_, m) => Some(*m),
                _ => None,
            };
            if mode == Some(UseMode::BorrowMut) {
                return self.no("written through");
            }
            if self.stays(t) {
                return self.no("handed on");
            }
            return self.inside(body, e);
        }
        match &e.kind {
            E::Block(b) => self.block(body, b),
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                if self.place(body, place).is_some() {
                    return self.no("assigned");
                }
                self.expr(body, place);
                self.expr(body, value);
            }
            E::Binary {
                op: BinOp::Eq | BinOp::NotEq,
                lhs,
                rhs,
            } => {
                self.read(body, lhs);
                self.read(body, rhs);
            }
            E::Call { callee, args } => self.call(body, callee, args),
            E::Closure(c) => self.closure(body, *c),
            E::Match { scrutinee, arms } => {
                let t = self.held(body, scrutinee);
                match t {
                    Some(_) => self.inside(body, scrutinee),
                    None => self.expr(body, scrutinee),
                }
                for a in arms {
                    if let Some(t) = t {
                        self.bind(body, &a.pat, t);
                    }
                    a.guard.iter().for_each(|g| self.expr(body, g));
                    self.expr(body, &a.body);
                }
            }
            _ => {
                let mut parts: Vec<&hir::Expr> = vec![];
                collect(e, &mut parts);
                parts.into_iter().for_each(|x| self.expr(body, x));
            }
        }
    }

    fn call(&mut self, body: &mut Body, callee: &Callee, args: &[hir::Expr]) {
        match callee {
            Callee::Def(d, _) => {
                let hir::Def::Fn(f) = self.cx.hir.def(*d) else {
                    return args.iter().for_each(|a| self.expr(body, a));
                };
                let params: Vec<_> = f.params.iter().map(|p| (p.local, p.mode)).collect();
                let whole = !f.is_async && !f.is_generator && f.captures.is_empty();
                self.given(body, (*d, &params, whole), args);
            }
            Callee::Indirect(f) => {
                let known = match &f.kind {
                    E::Local(l, _) => body.callbacks.get(l).copied(),
                    _ => None,
                };
                self.expr(body, f);
                match known {
                    // Its captures are looked at where it is written.
                    Some(c) => {
                        let hir::Def::Fn(f) = self.cx.hir.def(c) else {
                            return;
                        };
                        let params = f.params[f.captures.len()..].iter();
                        let params: Vec<_> = params.map(|p| (p.local, p.mode)).collect();
                        self.given(body, (c, &params, true), args);
                    }
                    None => args.iter().for_each(|a| self.expr(body, a)),
                }
            }
            Callee::Intrinsic(i) if only_reads(i) => {
                args.iter().for_each(|a| self.read(body, a));
            }
            _ => args.iter().for_each(|a| self.expr(body, a)),
        }
    }

    /// A call of function `f` (its params; whether its code may be given a part) with `args`.
    fn given(
        &mut self,
        body: &mut Body,
        (f, params, whole): (DefId, &[(LocalId, PassMode)], bool),
        args: &[hir::Expr],
    ) {
        let (mut parts, mut callbacks) = (vec![], vec![]);
        for (i, a) in args.iter().enumerate() {
            let Some(&(param, mode)) = params.get(i) else {
                self.expr(body, a);
                continue;
            };
            // Sema's share for a value the callee may reach another way (frozen.rs).
            let lent = match mode {
                PassMode::Borrow => unshared(a),
                _ => a,
            };
            if let Some(t) = self.held(body, lent) {
                if i == 0 && sets_last_index(self.cx.hir, f) {
                    return self.no("given another lastIndex");
                }
                if mode != PassMode::Borrow || !whole || i >= 64 {
                    return self.no("given to a function that keeps it");
                }
                self.inside(body, lent);
                parts.push((param, t));
                continue;
            }
            if mode == PassMode::BorrowMut && self.place(body, lent).is_some() {
                return self.no("given to a function that writes it");
            }
            match &a.kind {
                E::Closure(c) if mode == PassMode::Borrow => callbacks.push((param, *c)),
                E::Local(l, _) if mode == PassMode::Borrow => {
                    callbacks.extend(body.callbacks.get(l).map(|c| (param, *c)));
                }
                _ => {}
            }
            self.expr(body, a);
        }
        if parts.is_empty() {
            return;
        }
        let hir::Def::Fn(def) = self.cx.hir.def(f) else {
            return;
        };
        if def.is_async || def.is_generator {
            return self.no("given to an async function");
        }
        let changed = |l: &LocalId| def.body.locals[l.0 as usize].mutable;
        if parts.iter().any(|(l, _)| changed(l)) {
            return self.no("given to a function that changes its param");
        }
        let given = Given {
            def: f,
            parts,
            callbacks,
        };
        if self.seen.insert(given.clone()) {
            self.todo.push(given);
        }
    }

    /// The closure `c` is made: what it captured of the constant, it uses in place while it is called
    /// here, or not at all.
    fn closure(&mut self, body: &mut Body, c: DefId) {
        let hir::Def::Fn(f) = self.cx.hir.def(c) else {
            return;
        };
        let mut parts = vec![];
        for cap in &f.captures {
            let Some(&t) = body.parts.get(&cap.outer) else {
                continue;
            };
            if cap.mode != PassMode::Borrow || f.is_async || f.is_generator {
                return self.no("captured by a function that keeps it");
            }
            parts.push((cap.inner, t));
        }
        if parts.is_empty() {
            return;
        }
        let given = Given {
            def: c,
            parts,
            callbacks: vec![],
        };
        if self.seen.insert(given.clone()) {
            self.todo.push(given);
        }
    }
}

/// The direct parts of `e` ([`children`]), to walk with what changes meanwhile.
fn collect<'e>(e: &'e hir::Expr, out: &mut Vec<&'e hir::Expr>) {
    children(e, &mut |x| out.push(x));
}

/// Does `i` look at its arguments and keep nothing of them?
pub(in crate::lower) fn only_reads(i: &I) -> bool {
    matches!(
        i,
        I::ArrayLen
            | I::SpreadLen
            | I::KeepsKeys
            | I::MayAlias
            | I::IsExactClass
            | I::NeedsDrop
            | I::IsUnique
            | I::KeyEq
            | I::Same
            | I::SameValue
            | I::IncludesEq
            | I::DropMayDispose
            | I::ArrayReadAddress
            | I::ArrayByteLength
            | I::ArrayPrefetch
            | I::Clone
    )
}

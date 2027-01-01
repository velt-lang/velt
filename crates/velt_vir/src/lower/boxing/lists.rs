//! List types whose lists never change once they are made (`const PRODUCTS = Array.from(…)`, handed to
//! every page): no code writes a list of the type but into one it has just made itself.
//!
//! A module constant that holds such a list may be read by many tasks at once, whatever they do with it
//! (module_state/lasting_class.rs, for objects whose fields never change). For a list that is a
//! question about all code that may have it, by its type: any function that gets a `Product[]` may
//! push to it.
//!
//! A write is what changes the list or an element that lies in it: `xs[i] = v`, `xs[i].n = v`, `push`,
//! `sort`, a shorter length, a list given to a param its function changes. (An element is moved out of a
//! list, and a loop takes one apart, only where nothing else holds it.)
//! It is no write here when the list is
//! - one that the function itself has just made: a local every value of which is a new list
//!   ([`Lists::fresh`]). What the function returns or stores after that is whole, and nobody has
//!   changed it since. In an async function or a generator, which goes on after others had their turn,
//!   the local is also used for nothing but its elements, and returned;
//! - a param the function changes: each call says what it gives to it. Not so for a closure, a method or
//!   a function that is made a value, which are called from where nothing is known of them, nor for an
//!   async function, which goes on when its caller has returned: they write it themselves.
//!
//! A list held as `any` is written by the code of a member called by its name (`x.push(v)`), which is
//! lowered for the types it is called on, and by an index, where the program writes any `any` so.
//!
//! Every function is asked once; a generic one's answer is taken with the types of each instance
//! that is lowered ([`Cx::note_list_writes`]), which std's own (`map`, a `Map`'s lists) are as well.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{
    self, AdtKind, Callee, DefId, ExprKind as E, Intrinsic as I, LocalId, PassMode, StmtKind as S,
    TyId, TyKind, UseMode,
};

use super::Boxing;
use crate::lower::frame_envs::children;
use crate::lower::module_state::{makes_new_list, only_reads};
use crate::lower::std_defs::not_there::Mark;
use crate::lower::whole::Whole;
use crate::lower::{record, Cx};

/// std's functions of the views of a list held as `any`.
const MIRRORS: &str = "std/lang/hooks/array_view::";

/// std's code that writes what a view or a proxy stands for: it runs only in a program that has one.
const VIEW_WRITES: [&str; 5] = [
    "std/lang/hooks/array_view::",
    "std/lang/hooks/array_view_original::",
    "std/lang/hooks/any_record::recordViewSetOne",
    "std/lang/hooks/proxy_delete::",
    "std/lang/proxy/view::",
];

/// std's functions behind the members of a list held as `any` (`x.push(v)`).
const ANY_METHODS: &str = "std/lang/hooks/any";

/// Per definition, the list types its code writes, as it is declared.
pub(in crate::lower) type ListWrites = FxHashMap<DefId, Rc<[TyId]>>;

impl Cx<'_> {
    /// Does no code write a list of type `t`, or an object of it through an `any`, but one it has just made
    /// (module docs)?
    ///
    /// Of a type that was never asked about the answer is no, and the next pass has the right one: only
    /// a program with a constant that may last is lowered once more for it.
    pub(in crate::lower) fn stays_unwritten(&mut self, t: TyId) -> bool {
        if !self.asks_of_lists() {
            return false;
        }
        self.facts.writes_asked.insert(t);
        self.boxing.unwritten.contains(&t) && !self.boxing.written_after.contains(&t)
    }

    /// Does no code write a field of an object of type `t`, an object type that is no class's? So far as the
    /// program names its fields; a write through an `any` is asked of the types that one holds. Nor is
    /// its count word used for anything but its count.
    pub(in crate::lower) fn object_unwritten(&mut self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        let t = self.canon(t);
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return false;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        let plain = a.kind != AdtKind::Class && !a.is_copy && !a.c_type && !a.absent;
        if !plain || a.dispose.is_some() || self.mentions_params(t) {
            return false;
        }
        let quiet = a.fields.iter().all(|f| !f.weak && !f.cell);
        let marked = self.marked(Mark::Assigned, d)
            || self.marked(Mark::Freezable, d)
            || self.keeps_extras(d)
            || self.is_extra_keys(t)
            || self.lock_counted(t)
            || self.weak_capable(t)
            || self.slot_target(t)
            || self.runs_traps(t);
        quiet && !marked && self.stays_unwritten(t)
    }

    /// Is a name of a field of `d` among those the program writes through an `any`?
    fn names_written(&mut self, d: DefId) -> bool {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return true;
        };
        (a.fields.iter()).any(|f| self.facts.any_write_keys.contains(&f.name))
    }

    /// Is there a constant that may hold a list, in a field or a function too?
    fn asks_of_lists(&mut self) -> bool {
        if self.jit || self.isolates || !self.executor_loaded() {
            return false;
        }
        if self.lists_asked.is_none() {
            let state = self.hir.module_state();
            self.lists_asked = Some(state.is_some_and(|m| !m.slots.is_empty()));
        }
        self.lists_asked == Some(true)
    }

    /// Notes what instance `def<targs>`, which is being lowered, writes.
    pub(in crate::lower) fn note_list_writes(&mut self, def: DefId, targs: &[TyId]) {
        if !self.asks_of_lists() {
            return;
        }
        for &t in self.written_by(def).iter() {
            let t = self.subst(t, targs);
            let t = self.canon(t);
            self.facts.list_writes.insert(t);
        }
    }

    /// A write through an `any` is lowered, of member `key` (`None`: an element, or a member known only
    /// at run time).
    pub(super) fn note_list_any_write(&mut self, key: Option<&str>) {
        let Some(hir::Def::Fn(f)) = self.cur_def.map(|d| self.hir.def(d)) else {
            return self.facts.list_any_write.set();
        };
        let of_views = VIEW_WRITES.iter().any(|m| f.name.starts_with(m));
        if !of_views && key.is_none_or(|k| k == "length") {
            self.facts.list_any_write.set();
        }
    }

    fn written_by(&mut self, def: DefId) -> Rc<[TyId]> {
        if let Some(known) = self.list_writes_of.get(&def) {
            return known.clone();
        }
        let (mut found, values) = writes_of(self.hir, def);
        for (f, targs) in values {
            let hir::Def::Fn(f) = self.hir.def(f) else {
                continue;
            };
            for p in f.params.iter().filter(|p| p.mode == PassMode::BorrowMut) {
                let t = self.subst(f.body.locals[p.local.0 as usize].ty, &targs);
                if matches!(self.kind(t), TyKind::Array(_)) && !found.contains(&t) {
                    found.push(t);
                }
            }
        }
        let found: Rc<[TyId]> = found.into();
        self.list_writes_of.insert(def, found.clone());
        found
    }

    /// What every function that was lowered writes, and the code that is no function's: the
    /// initializers of module state and of fields.
    pub(super) fn close_lists(&mut self, next: &mut Boxing) {
        if !self.asks_of_lists() {
            return;
        }
        let hir = self.hir;
        let apart: Vec<DefId> = (0..hir.all_defs(record::between()).len() as u32)
            .map(DefId)
            .filter(|d| matches!(hir.def(*d), hir::Def::Global(_) | hir::Def::Adt(_)))
            .collect();
        for d in apart {
            for &t in self.written_by(d).iter() {
                let t = self.canon(t);
                self.facts.list_writes.insert(t);
            }
        }
        // Written by an index or a name through an `any` that holds one, or through what stands for it: a
        // view, a proxy.
        let stands = !next.array_views.is_empty()
            || !next.record_views.is_empty()
            || !next.proxy_types.is_empty()
            || next.proxies_anywhere.get();
        let all = stands || self.facts.list_any_write.get() || self.facts.any_delete.get();
        let held: Vec<TyId> = self.facts.dyn_held.iter().copied().collect();
        for t in held {
            let t = self.canon(t);
            let written = match self.kind(t) {
                TyKind::Array(_) => all,
                TyKind::Adt(d, _) => all || self.names_written(d),
                _ => false,
            };
            if written {
                self.facts.list_writes.insert(t);
            }
        }
        // The mark of a frozen list is in its count word, where the mark of one that lasts would be.
        let frozen: Vec<TyId> = self.facts.frozen_arrays.iter().copied().collect();
        (self.facts.list_writes).extend(frozen);
        let asked: Vec<TyId> = self.facts.writes_asked.iter().copied().collect();
        for t in asked {
            if !self.facts.list_writes.contains(&t) {
                next.unwritten.insert(t);
            } else if self.boxing.unwritten.contains(&t) {
                next.written_after.insert(t);
            }
        }
    }
}

/// The list types the code of `def` writes (module docs), and the declared functions it makes values of,
/// with their type arguments.
fn writes_of(hir: Whole<'_>, def: DefId) -> (Vec<TyId>, Vec<(DefId, Vec<TyId>)>) {
    let mut lists = Lists {
        hir,
        suspends: false,
        changed: FxHashSet::default(),
        made: FxHashMap::default(),
        given: FxHashMap::default(),
        kept: FxHashSet::default(),
        writes: vec![],
        values: vec![],
    };
    match hir.def(def) {
        // What a view has read of the list it stands for, in a list of its own.
        hir::Def::Fn(f) if f.name.starts_with(MIRRORS) => {}
        hir::Def::Fn(f) => {
            lists.suspends = f.is_async || f.is_generator;
            let n = f.captures.len();
            // One that is called by name or through a table has no call that answers for it.
            let method = f.self_ty.is_some() && !f.name.starts_with("std/");
            let apart = f.name.starts_with(ANY_METHODS) || f.name.ends_with('}');
            if !apart && !method && !lists.suspends {
                lists.changed = (f.params.iter().skip(n))
                    .filter(|p| p.mode == PassMode::BorrowMut)
                    .map(|p| p.local)
                    .collect();
            }
            lists.block(&f.body.block);
        }
        hir::Def::Global(g) => lists.expr(&g.init),
        hir::Def::Adt(a) => (a.fields.iter())
            .filter_map(|f| f.default.as_ref())
            .for_each(|e| lists.expr(e)),
        _ => {}
    }
    let values = std::mem::take(&mut lists.values);
    (lists.settle(), values)
}

/// The walk over one function.
struct Lists<'h> {
    hir: Whole<'h>,
    /// An async function or a generator: others have their turn while it runs.
    suspends: bool,
    /// The params it changes, which are the caller's to answer for.
    changed: FxHashSet<LocalId>,
    /// The locals declared with a list: whether each of its values is a new one, as far as that is known
    /// without the others...
    made: FxHashMap<LocalId, bool>,
    /// ... and the locals whose lists it was given.
    given: FxHashMap<LocalId, Vec<LocalId>>,
    /// The locals whose lists go elsewhere than back to the caller.
    kept: FxHashSet<LocalId>,
    /// The lists written: in a local, or only its type.
    writes: Vec<(Option<LocalId>, TyId)>,
    /// The declared functions made values of.
    values: Vec<(DefId, Vec<TyId>)>,
}

/// What a value is, for who writes the list it is.
enum Value {
    New,
    /// What the local holds.
    Of(LocalId),
    Held,
}

impl<'h> Lists<'h> {
    /// The types written, now that every local is known.
    fn settle(mut self) -> Vec<TyId> {
        loop {
            let held: Vec<LocalId> = (self.given.iter())
                .filter(|(l, from)| {
                    let new = |l: &LocalId| self.made.get(l) == Some(&true);
                    self.made.get(l) == Some(&true) && !from.iter().all(new)
                })
                .map(|(l, _)| *l)
                .collect();
            if held.is_empty() {
                break;
            }
            held.iter().for_each(|l| _ = self.made.insert(*l, false));
        }
        let mut out = vec![];
        for (local, t) in &self.writes {
            let own = local.is_some_and(|l| {
                let new = self.made.get(&l) == Some(&true);
                self.changed.contains(&l) || new && !(self.suspends && self.kept.contains(&l))
            });
            if !own && !out.contains(t) {
                out.push(*t);
            }
        }
        out
    }

    fn is_list(&self, t: TyId) -> bool {
        matches!(self.hir.types().kind(t), TyKind::Array(_))
    }

    /// The list `e` is written.
    fn write(&mut self, e: &hir::Expr) {
        if !self.is_list(e.ty) {
            return;
        }
        match self.value(e) {
            Value::New => {}
            Value::Of(l) => self.writes.push((Some(l), e.ty)),
            Value::Held => self.writes.push((None, e.ty)),
        }
    }

    fn value(&self, e: &hir::Expr) -> Value {
        match &e.kind {
            E::ArrayLit(_) | E::ConstArray(_) => Value::New,
            E::Local(l, _) => Value::Of(*l),
            E::Call { callee, .. } => match callee {
                Callee::Intrinsic(I::ArrayWithCapacity | I::ArrayZeroed | I::Clone) => Value::New,
                Callee::Def(f, _) if makes_new_list(self.hir, *f) => Value::New,
                _ => Value::Held,
            },
            E::Block(b) => match &b.value {
                Some(v) => self.value(v),
                None => Value::Held,
            },
            _ => Value::Held,
        }
    }

    /// Local `l` is given `e`.
    fn give(&mut self, l: LocalId, e: &hir::Expr) {
        let new = match self.value(e) {
            Value::New => true,
            Value::Of(from) => {
                self.given.entry(l).or_default().push(from);
                true
            }
            Value::Held => false,
        };
        *self.made.entry(l).or_insert(true) &= new;
    }

    fn block(&mut self, b: &'h hir::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        b.value.iter().for_each(|e| self.expr(e));
    }

    fn stmt(&mut self, s: &'h hir::Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.give(*local, e);
                    self.expr(e);
                } else {
                    self.made.entry(*local).or_insert(true);
                }
            }
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(e) => self.expr(e),
            // Back to the caller, after the last write.
            S::Return(Some(e)) => self.read(e),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|b| self.block(b));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.block(body);
                step.iter().for_each(|e| self.expr(e));
            }
            S::ForOf { iter, body, .. } => {
                self.read(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                catch.iter().for_each(|(_, b)| self.block(b));
                finally.iter().for_each(|b| self.block(b));
            }
            S::Block(b) => self.block(b),
        }
    }

    /// `e`, whose list is only looked at, or whose place is part of a larger one.
    fn read(&mut self, e: &'h hir::Expr) {
        if !matches!(e.kind, E::Local(..)) {
            self.expr(e);
        }
    }

    /// The place `e` changes: with it, every list whose element it is or lies in.
    fn changes(&mut self, e: &'h hir::Expr) {
        match &e.kind {
            E::Index { base, .. } => {
                self.write(base);
                self.changes(base);
            }
            E::Field { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => self.changes(base),
            _ => {}
        }
    }

    /// The code in the place `e`, which is assigned: another list in a field is no write of the one there.
    fn inside(&mut self, e: &'h hir::Expr) {
        match &e.kind {
            E::Field { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => self.inside(base),
            E::Index { base, index, .. } => {
                self.inside(base);
                self.expr(index);
            }
            _ => self.read(e),
        }
    }

    fn expr(&mut self, e: &'h hir::Expr) {
        let mode = mode_of(e);
        if mode == Some(UseMode::BorrowMut) {
            self.write(e);
            self.changes(e);
        }
        match &e.kind {
            E::Local(l, _) => _ = self.kept.insert(*l),
            E::Field { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. } => self.read(base),
            E::Index { base, index, .. } => {
                self.read(base);
                self.expr(index);
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                match &place.kind {
                    E::Local(l, _) => self.give(*l, value),
                    _ => {
                        self.changes(place);
                        self.inside(place);
                    }
                }
                self.expr(value);
            }
            E::Block(b) => self.block(b),
            E::Call { callee, args } => self.call(callee, args),
            E::FnRef(f, targs) => self.values.push((*f, targs.clone())),
            E::Closure(c) => {
                if let hir::Def::Fn(f) = self.hir.def(*c) {
                    self.kept.extend(f.captures.iter().map(|c| c.outer));
                }
            }
            // Held as an interface, whose methods may write what they find. For an `any` see
            // `close_lists`.
            E::ToDyn { expr, impl_index } => {
                if self.hir.any_impl() != Some(*impl_index) {
                    self.write(expr);
                }
                self.expr(expr);
            }
            _ => children(e, &mut |x| self.expr(x)),
        }
    }

    fn call(&mut self, callee: &'h Callee, args: &'h [hir::Expr]) {
        match callee {
            Callee::Def(f, _) => {
                let params = match self.hir.def(*f) {
                    hir::Def::Fn(f) => &f.params[..],
                    _ => &[],
                };
                for (i, a) in args.iter().enumerate() {
                    match params.get(i).map(|p| p.mode) {
                        Some(PassMode::Borrow) => self.read(a),
                        // What a function outside the program does with it is not known.
                        None | Some(PassMode::BorrowMut) => {
                            self.write(a);
                            self.changes(a);
                            self.read(a);
                        }
                        Some(PassMode::Copy | PassMode::Owned) => self.expr(a),
                    }
                }
            }
            Callee::Intrinsic(i) if only_reads(i) => args.iter().for_each(|a| self.read(a)),
            Callee::Intrinsic(i) if only_hands_on(i) => args.iter().for_each(|a| self.expr(a)),
            // A place says in its mode whether the intrinsic writes it. A constant and what a call
            // gave have none.
            Callee::Intrinsic(_) => {
                for a in args {
                    if mode_of(a).is_none() {
                        self.write(a);
                    }
                    self.expr(a);
                }
            }
            Callee::Indirect(_)
            | Callee::Virtual { .. }
            | Callee::Dyn { .. }
            | Callee::ParamMethod { .. } => {
                if let Callee::Indirect(f) = callee {
                    self.expr(f);
                }
                args.iter().for_each(|a| self.expr(a));
            }
        }
    }
}

/// Does `i` keep or show its arguments, and write none of them?
fn only_hands_on(i: &I) -> bool {
    matches!(
        i,
        I::Share | I::Transfer | I::SharedNew | I::Print | I::PrintErr | I::ToString
    )
}

/// How the place `e` is used, if it is one that says so.
fn mode_of(e: &hir::Expr) -> Option<UseMode> {
    match &e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => Some(*m),
        _ => None,
    }
}

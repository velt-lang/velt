//! The walk over one function that finds which lists it writes (the module docs of boxing/lists.rs say
//! what a write is, and when it is none).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{
    self, AdtKind, Callee, DefId, ExprKind as E, Intrinsic as I, LocalId, PassMode, StmtKind as S,
    TyId, TyKind, UseMode,
};

use super::{add, Found, How, ANY_METHODS, CUTS, OWN_LISTS, PUTS, RECORD, SPREADS};
use crate::lower::frame_envs::children;
use crate::lower::module_state::{makes_new_list, only_reads};
use crate::lower::whole::Whole;

/// What the code of `def` does with lists (module docs).
pub(super) fn lists_of(hir: Whole<'_>, def: DefId) -> Found {
    let mut lists = Lists {
        hir,
        suspends: false,
        params: FxHashMap::default(),
        made: FxHashMap::default(),
        declared: FxHashSet::default(),
        aliases: FxHashMap::default(),
        kept: FxHashSet::default(),
        writes: vec![],
        given: vec![],
        values: vec![],
    };
    let mut apart = false;
    match hir.def(def) {
        hir::Def::Fn(f) if OWN_LISTS.iter().any(|own| f.name.starts_with(own)) => {
            return Found::default();
        }
        hir::Def::Fn(f) => {
            lists.suspends = f.is_async || f.is_generator;
            // What a param or a captured variable holds at first is the caller's, whatever it is given later.
            lists.made = f.params.iter().map(|p| (p.local, false)).collect();
            (lists.made).extend(f.captures.iter().map(|c| (c.inner, false)));
            // One that is called by name or through a table has no call that answers for it.
            let method = f.self_ty.is_some() && !f.name.starts_with("std/");
            let closure = f.name.ends_with('}');
            apart = f.name.starts_with(ANY_METHODS) || closure || method || lists.suspends;
            if !apart {
                lists.params = (f.params.iter().enumerate())
                    .map(|(i, p)| (p.local, i))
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
    let mut found = lists.settle();
    found.apart = apart;
    found
}

/// The walk over one function.
struct Lists<'h> {
    hir: Whole<'h>,
    /// An async function or a generator: others have their turn while it runs.
    suspends: bool,
    /// The params for which the caller answers, by their number.
    params: FxHashMap<LocalId, usize>,
    /// The locals declared with a list: whether each of its values is a new one, as far as that is known
    /// without the others...
    made: FxHashMap<LocalId, bool>,
    /// The locals a `let` declares, so that all they were given is known. What a loop, a pattern or a
    /// `catch` gives one that it declares is held elsewhere, also where the variable is given a new list later.
    declared: FxHashSet<LocalId>,
    /// ... and the locals whose lists it was given.
    aliases: FxHashMap<LocalId, Vec<LocalId>>,
    /// The locals whose lists go elsewhere than back to the caller.
    kept: FxHashSet<LocalId>,
    /// The lists written: in a local, or only its type.
    writes: Vec<(Option<LocalId>, TyId, How)>,
    /// The lists given to a param its function may change: as `writes`, and which.
    given: Vec<(Option<LocalId>, TyId, DefId, usize)>,
    /// The declared functions made values of.
    values: Vec<(DefId, Vec<TyId>)>,
}

/// Who answers for a write.
enum Whose {
    /// Nobody: the function has just made the list.
    Own,
    Param(usize),
    Held,
}

/// What a value is, for who writes the list it is.
enum Value {
    New,
    /// What the local holds.
    Of(LocalId),
    Held,
}

impl<'h> Lists<'h> {
    /// What the body does, now that every local is known.
    fn settle(mut self) -> Found {
        for (l, new) in &mut self.made {
            *new &= self.declared.contains(l);
        }
        loop {
            let held: Vec<LocalId> = (self.aliases.iter())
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
        let mut found = Found {
            values: std::mem::take(&mut self.values),
            ..Found::default()
        };
        for &(local, t, how) in &self.writes {
            match self.whose(local, t) {
                Whose::Own => {}
                Whose::Param(i) => *found.params.entry(i).or_default() |= how,
                Whose::Held => add(&mut found.types, t, how),
            }
        }
        for &(local, t, f, i) in &self.given {
            match self.whose(local, t) {
                Whose::Own => {}
                Whose::Param(of) => found.given.push((Some(of), t, f, i)),
                Whose::Held => found.given.push((None, t, f, i)),
            }
        }
        found
    }

    /// Who answers for a write of the list of type `t` in `local` (`None`: in no local).
    fn whose(&self, local: Option<LocalId>, t: TyId) -> Whose {
        let Some(l) = local else { return Whose::Held };
        if let Some(&i) = self.params.get(&l) {
            return Whose::Param(i);
        }
        let new = self.made.get(&l) == Some(&true);
        // (A write of a `Record` counts only where it is a view, which a new one never is.)
        let alone = || !(self.suspends && self.kept.contains(&l)) || self.is_record(t);
        match new && alone() {
            true => Whose::Own,
            false => Whose::Held,
        }
    }

    fn is_record(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.hir.types().kind(t) else {
            return false;
        };
        matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == RECORD)
    }

    fn is_list(&self, t: TyId) -> bool {
        // (An object of an object type is asked as a list is. A `Record` is one of the views that an `any`
        // may be seen through.)
        match self.hir.types().kind(t) {
            TyKind::Array(_) => true,
            TyKind::Adt(d, _) => match self.hir.def(*d) {
                hir::Def::Adt(a) => a.name == RECORD || a.kind != AdtKind::Class && !a.is_copy,
                _ => false,
            },
            _ => false,
        }
    }

    /// The list `e` is written.
    fn write(&mut self, e: &hir::Expr, how: How) {
        if !self.is_list(e.ty) {
            return;
        }
        match self.value(e) {
            Value::New => {}
            Value::Of(l) => self.writes.push((Some(l), e.ty, how)),
            Value::Held => self.writes.push((None, e.ty, how)),
        }
    }

    fn value(&self, e: &hir::Expr) -> Value {
        match &e.kind {
            E::ArrayLit(_) | E::ConstArray(_) | E::New { .. } | E::AdtLit { .. } => Value::New,
            E::Local(l, _) => Value::Of(*l),
            E::Call { callee, .. } => match callee {
                Callee::Intrinsic(I::ArrayWithCapacity | I::ArrayZeroed | I::Clone) => Value::New,
                Callee::Def(f, _) if makes_new_list(self.hir, *f) => Value::New,
                Callee::Def(f, _) if self.spreads(*f) => Value::New,
                _ => Value::Held,
            },
            E::Block(b) => match &b.value {
                Some(v) => self.value(v),
                None => Value::Held,
            },
            _ => Value::Held,
        }
    }

    /// Does `f` make the list of a proxy's keys and values for `{ ...x }`?
    fn spreads(&self, f: DefId) -> bool {
        matches!(self.hir.def(f), hir::Def::Fn(f) if f.name.starts_with(SPREADS))
    }

    /// Local `l` is given `e`.
    fn give(&mut self, l: LocalId, e: &hir::Expr) {
        let new = match self.value(e) {
            Value::New => true,
            Value::Of(from) => {
                self.aliases.entry(l).or_default().push(from);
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
                self.declared.insert(*local);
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
                self.write(base, PUTS);
                self.changes(base);
            }
            E::Field { base, .. } => {
                self.write(base, PUTS);
                self.changes(base);
            }
            E::UnwrapSome(base, _)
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
            self.write(e, PUTS | CUTS);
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
                    // It may give the variable another list.
                    let given = (f.captures.iter())
                        .filter(|c| f.body.locals[c.inner.0 as usize].mutable)
                        .map(|c| (c.outer, false));
                    self.made.extend(given);
                }
            }
            // Held as an interface, whose methods may write what they find. For an `any` see
            // `close_lists`.
            E::ToDyn { expr, impl_index } => {
                if self.hir.any_impl() != Some(*impl_index) {
                    self.write(expr, PUTS | CUTS);
                }
                self.expr(expr);
            }
            _ => children(e, &mut |x| self.expr(x)),
        }
    }

    /// `e` is given to param `index` of `f`, which may change it: with it, every list it is an element of.
    fn give_out(&mut self, e: &'h hir::Expr, f: DefId, index: usize) {
        if self.is_list(e.ty) {
            match self.value(e) {
                Value::New => {}
                Value::Of(l) => self.given.push((Some(l), e.ty, f, index)),
                Value::Held => self.given.push((None, e.ty, f, index)),
            }
        }
        let mut at = e;
        loop {
            at = match &at.kind {
                E::Index { base, .. } => {
                    if let Value::Of(l) = self.value(base) {
                        self.given.push((Some(l), base.ty, f, index));
                    } else {
                        self.given.push((None, base.ty, f, index));
                    }
                    base
                }
                E::Field { base, .. }
                | E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base)
                | E::Upcast(base) => base,
                _ => break,
            };
        }
    }

    /// `e` is given to a function that does not change it.
    fn lend(&mut self, e: &'h hir::Expr) {
        match mode_of(e) {
            Some(_) => self.inside(e),
            None => self.read(e),
        }
    }

    /// `e` is given to code that is not known here, which answers for what it writes.
    fn hand(&mut self, e: &'h hir::Expr) {
        match mode_of(e) {
            Some(_) => {
                if let E::Local(l, _) = &e.kind {
                    self.kept.insert(*l);
                }
                self.inside(e);
            }
            None => self.expr(e),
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
                        Some(PassMode::Borrow) => self.lend(a),
                        // (What a function outside the program does with it is not known.)
                        None | Some(PassMode::BorrowMut) => {
                            self.give_out(a, *f, i);
                            self.inside(a);
                        }
                        // One the function gives another list may be written before.
                        Some(PassMode::Copy | PassMode::Owned) => {
                            self.give_out(a, *f, i);
                            self.hand(a);
                        }
                    }
                }
            }
            Callee::Intrinsic(i) if only_reads(i) => args.iter().for_each(|a| self.read(a)),
            Callee::Intrinsic(i) if only_hands_on(i) => args.iter().for_each(|a| self.expr(a)),
            Callee::Intrinsic(I::ArrayPush) => {
                for (i, a) in args.iter().enumerate() {
                    if i == 0 {
                        self.write(a, PUTS);
                        self.changes(a);
                    }
                    match mode_of(a) {
                        Some(_) if i == 0 => self.inside(a),
                        _ => self.expr(a),
                    }
                }
            }
            // A place says in its mode whether the intrinsic writes it. A constant and what a call
            // gave have none.
            Callee::Intrinsic(_) => {
                for a in args {
                    if mode_of(a).is_none() {
                        self.write(a, PUTS | CUTS);
                    }
                    self.expr(a);
                }
            }
            // Whoever is called answers for what it writes.
            Callee::Indirect(_)
            | Callee::Virtual { .. }
            | Callee::Dyn { .. }
            | Callee::ParamMethod { .. } => {
                if let Callee::Indirect(f) = callee {
                    self.expr(f);
                }
                args.iter().for_each(|a| self.hand(a));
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

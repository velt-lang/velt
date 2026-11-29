//! A method a constructor calls on `this` that reads a field the constructor has not assigned
//! yet (#4082). JavaScript reads `undefined` there (and a member of it throws a `TypeError`),
//! where the field's slot holds no value: such a call is an error.
//!
//! While checking a constructor (body/ctor.rs), each call on `this` is recorded with the own
//! fields without a default that are not assigned on every path to it. Once every body is
//! checked, the fields each method reads through `this` are collected, following the methods it
//! calls on `this` in turn (a virtual call: every override of the slot in the class and its
//! subclasses). A call is refused when what it reads holds:
//!
//! - one of those fields of the constructor's class; or
//! - a field a subclass declares, read by an override in that subclass (when the constructor
//!   runs as the subclass's `super(...)`, the subclass's fields, initialized ones too, are set
//!   only after it returns, as in JavaScript).
//!
//! A method that hands `this` to anything else (a function, a closure, a field) is followed no
//! further.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{self, Callee, Def, DefId, Expr, ExprKind as E, LocalId, StmtKind as SK};

/// What a call on `this` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A method called directly.
    Method(DefId),
    /// A virtual call of the receiver class's slot.
    Slot(u32),
}

/// A call on `this` in the constructor of `class`, with the own fields (their indexes) not
/// assigned on every path to it.
#[derive(Clone, Debug)]
pub(crate) struct ThisCall {
    pub class: DefId,
    pub target: Target,
    pub span: Span,
    pub unassigned: Vec<u32>,
}

/// The call `x` makes on the local `this`, if it is one.
pub(crate) fn this_call(x: &Expr, this: LocalId) -> Option<Target> {
    let E::Call { callee, args } = &x.kind else {
        return None;
    };
    if !args.first().is_some_and(|a| is_this(a, this)) {
        return None;
    }
    match callee {
        Callee::Def(d, _) => Some(Target::Method(*d)),
        Callee::Virtual { slot } => Some(Target::Slot(*slot)),
        _ => None,
    }
}

fn is_this(e: &Expr, this: LocalId) -> bool {
    match &e.kind {
        E::Local(l, _) => *l == this,
        E::Upcast(x) => is_this(x, this),
        _ => false,
    }
}

/// Reports the calls of [`ThisCall`] whose methods read what isn't set yet (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    let calls = std::mem::take(&mut cx.ctor_this_calls);
    if calls.is_empty() {
        return;
    }
    let mut reads = Reads::default();
    let mut reported: FxHashSet<(DefId, u32)> = FxHashSet::default();
    for call in calls {
        let methods = methods_of(cx, call.class, call.target);
        let read = reads.of(cx, &methods);
        // The constructor's own fields, not assigned yet.
        for &f in &call.unassigned {
            if read.contains(&(call.class, f))
                && !zero_is_value(cx, call.class, f)
                && reported.insert((call.class, f))
            {
                let field = field_name(cx, call.class, f);
                let class = cx.adt(call.class).map_or(String::new(), |a| a.name.clone());
                cx.error(
                    Diagnostic::error(
                        format!("this call reads `this.{field}` before the constructor of `{class}` assigns it"),
                        call.span,
                    )
                    .with_note(format!(
                        "the method it calls reads `this.{field}`, which JavaScript reads as `undefined` here"
                    ))
                    .with_note(format!(
                        "assign `this.{field}` before the call, or give the field a default"
                    )),
                );
            }
        }
        // A subclass's own fields, read by its override while this constructor runs as its
        // `super(...)`.
        for &(owner, f) in &read {
            if owner != call.class
                && is_subclass(cx, owner, call.class)
                && !zero_is_value(cx, owner, f)
                && reported.insert((owner, f))
            {
                let field = field_name(cx, owner, f);
                let (class, sub) = (
                    cx.adt(call.class).map_or(String::new(), |a| a.name.clone()),
                    cx.adt(owner).map_or(String::new(), |a| a.name.clone()),
                );
                cx.error(
                    Diagnostic::error(
                        format!("this call in the constructor of `{class}` reads `this.{field}` of `{sub}` before it is set"),
                        call.span,
                    )
                    .with_note(format!(
                        "`{sub}` overrides the method and reads its own field `{field}`, which is set only after `super(...)` returns; JavaScript reads `undefined` here"
                    ))
                    .with_note("don't call a method a subclass overrides from a constructor, or don't read the subclass's fields in the override"),
                );
            }
        }
    }
}

/// The methods `target`, called on a `class` (or subclass) receiver, may run.
fn methods_of(cx: &Ctx, class: DefId, target: Target) -> Vec<DefId> {
    match target {
        Target::Method(m) => vec![m],
        Target::Slot(slot) => {
            let mut out = vec![];
            for d in (0..cx.info.len() as u32).map(DefId) {
                let Some(a) = cx.adt(d) else { continue };
                if (d == class || is_subclass(cx, d, class))
                    && a.vtable
                        .get(slot as usize)
                        .is_some_and(|m| !out.contains(m))
                {
                    out.push(a.vtable[slot as usize]);
                }
            }
            out
        }
    }
}

/// Is `d` a (transitive) subclass of `of`?
fn is_subclass(cx: &Ctx, d: DefId, of: DefId) -> bool {
    let mut cur = d;
    for _ in 0..64 {
        let Some(b) = cx.adt(cur).and_then(|a| a.base) else {
            return false;
        };
        let Some((b, _)) = cx.class_of(b) else {
            return false;
        };
        if b == of {
            return true;
        }
        cur = b;
    }
    false
}

/// The class of `class`'s ancestry (itself included) that declares field `f` of its layout.
fn declarer(cx: &Ctx, class: DefId, f: u32) -> DefId {
    let mut cur = class;
    for _ in 0..64 {
        let Some(a) = cx.adt(cur) else { return cur };
        if f as usize >= a.own_fields_start {
            return cur;
        }
        match a.base.and_then(|b| cx.class_of(b)) {
            Some((b, _)) => cur = b,
            None => return cur,
        }
    }
    cur
}

fn field_name(cx: &Ctx, class: DefId, f: u32) -> String {
    cx.adt(class)
        .and_then(|a| a.fields.get(f as usize))
        .map_or(String::new(), |fl| fl.name.clone())
}

/// The fields (declaring class, index) each method reads through `this` before it assigns
/// them itself, following its calls on `this` (what a callee reads counts where the caller has
/// not assigned it before the call).
#[derive(Default)]
struct Reads {
    memo: FxHashMap<DefId, Vec<(DefId, u32)>>,
    busy: FxHashSet<DefId>,
}

impl Reads {
    fn of(&mut self, cx: &Ctx, methods: &[DefId]) -> FxHashSet<(DefId, u32)> {
        let mut out = FxHashSet::default();
        for &m in methods {
            out.extend(self.summary(cx, m));
        }
        out
    }

    fn summary(&mut self, cx: &Ctx, m: DefId) -> Vec<(DefId, u32)> {
        if let Some(s) = self.memo.get(&m) {
            return s.clone();
        }
        // A method that calls itself: what it reads is found on the way in.
        if !self.busy.insert(m) {
            return vec![];
        }
        let mut out = vec![];
        if let (Some(owner), Some(Some(Def::Fn(f)))) =
            (method_owner(cx, m), cx.defs.get(m.0 as usize))
        {
            let n = cx.adt(owner).map_or(0, |a| a.fields.len()) as u32;
            let mut flow = ReadFlow {
                this: LocalId(0),
                needed: (0..n).collect(),
                reported: vec![],
                exits: None,
                calls: vec![],
            };
            flow.block(&f.body.block, Some(vec![]));
            for (i, _) in std::mem::take(&mut flow.reported) {
                let d = (declarer(cx, owner, i), i);
                if !out.contains(&d) {
                    out.push(d);
                }
            }
            for (target, _, unassigned) in std::mem::take(&mut flow.calls) {
                for callee in methods_of(cx, owner, target) {
                    for (d, i) in self.summary(cx, callee) {
                        // A field of a subclass of `owner` (past its layout) is never assigned
                        // here; one of `owner`'s counts if not assigned before the call.
                        if (i >= n || unassigned.contains(&i)) && !out.contains(&(d, i)) {
                            out.push((d, i));
                        }
                    }
                }
            }
        }
        self.busy.remove(&m);
        self.memo.insert(m, out.clone());
        out
    }
}

/// Is the zero a slot holds before the field is assigned a value of field `f` of `class` (a
/// number, `false`, `""`, an empty array, `null`)? Velt reads that before a subclass's
/// initializer runs (docs: classes). Any other type's zero is no value (a class instance, a
/// function, a map): a read of it stops the program.
fn zero_is_value(cx: &Ctx, class: DefId, f: u32) -> bool {
    let Some(fl) = cx.adt(class).and_then(|a| a.fields.get(f as usize)) else {
        return true;
    };
    use crate::hir::TyKind as T;
    matches!(
        cx.ty.kind(fl.ty),
        T::Int(_)
            | T::Float(_)
            | T::Bool
            | T::Str
            | T::Array(_)
            | T::Option(..)
            | T::Literal(_)
            | T::Unit
    )
}

/// The class whose method `m` is (with a `this` parameter), if it is one.
fn method_owner(cx: &Ctx, m: DefId) -> Option<DefId> {
    let info = cx.info.get(m.0 as usize)?;
    let crate::defs::DefInfo::Fn(f) = info else {
        return None;
    };
    f.this.as_ref()?;
    f.owner
}

pub(crate) fn field_assign(e: &hir::Expr, this: LocalId, out: &mut Vec<u32>) {
    if let E::Assign { place, .. } = &e.kind {
        if let E::Field { base, index, .. } = &place.kind {
            if matches!(base.kind, E::Local(l, _) if l == this) {
                out.push(*index);
            }
        }
    }
}

/// The own fields a constructor has assigned at each point of its body, in order (`None`: no
/// path reaches it), and the first read of each field where it isn't yet (TS2565).
pub(crate) struct ReadFlow {
    pub this: LocalId,
    pub needed: Vec<u32>,
    pub reported: Vec<(u32, velt_common::Span)>,
    /// The fields assigned on every `return` seen so far (`None`: none seen).
    pub exits: Option<Vec<u32>>,
    /// Each method call on `this`, and the own fields without a default not assigned where it
    /// runs (ctor_reads.rs checks what the method reads).
    pub calls: Vec<(Target, velt_common::Span, Vec<u32>)>,
}

/// The fields assigned on both of two paths that meet.
pub(crate) fn meet(a: Option<Vec<u32>>, b: Option<Vec<u32>>) -> Option<Vec<u32>> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.into_iter().filter(|x| b.contains(x)).collect()),
    }
}

impl ReadFlow {
    pub fn block(&mut self, b: &hir::Block, mut set: Option<Vec<u32>>) -> Option<Vec<u32>> {
        for st in &b.stmts {
            set = self.stmt(st, set);
        }
        if let (Some(e), Some(now)) = (&b.value, &set) {
            let now = now.clone();
            self.reads(e, &now);
        }
        set
    }

    fn stmt(&mut self, st: &hir::Stmt, set: Option<Vec<u32>>) -> Option<Vec<u32>> {
        // No path reaches it: nothing to check.
        let now = set.clone()?;
        match &st.kind {
            SK::Let { init, .. } => {
                if let Some(e) = init {
                    self.reads(e, &now);
                }
                set
            }
            SK::LetPat { init, .. } => {
                self.reads(init, &now);
                set
            }
            SK::Expr(e) => {
                self.reads(e, &now);
                if matches!(e.kind, E::Throw(_)) {
                    return None;
                }
                let mut set = now;
                field_assign(e, self.this, &mut set);
                Some(set)
            }
            SK::Return(e) => {
                if let Some(e) = e {
                    self.reads(e, &now);
                }
                self.exits = meet(self.exits.take(), Some(now));
                None
            }
            SK::Break(_) | SK::Continue(_) => None,
            SK::If { cond, then, els } => {
                self.reads(cond, &now);
                let t = self.block(then, set.clone());
                let e = match els {
                    Some(els) => self.block(els, set),
                    None => set,
                };
                meet(t, e)
            }
            // A loop's body may run no time: what it assigns isn't assigned after it.
            SK::While {
                cond, body, step, ..
            } => {
                self.reads(cond, &now);
                let after = self.block(body, set.clone());
                if let (Some(step), Some(after)) = (step, after) {
                    self.reads(step, &after);
                }
                set
            }
            SK::ForOf { iter, body, .. } => {
                self.reads(iter, &now);
                self.block(body, set.clone());
                set
            }
            // A `catch` may run before any statement of the `try` did; a `finally`, before any
            // statement of either.
            SK::Try {
                body,
                catch,
                finally,
            } => {
                let b = self.block(body, set.clone());
                let after = match catch {
                    Some((_, c)) => {
                        let c = self.block(c, set.clone());
                        meet(b, c)
                    }
                    None => b,
                };
                match finally {
                    Some(f) => {
                        let f = self.block(f, set)?;
                        after.map(|a| {
                            let mut a = a;
                            a.extend(f.into_iter().filter(|x| !a.contains(x)).collect::<Vec<_>>());
                            a
                        })
                    }
                    None => after,
                }
            }
            SK::Block(b) => self.block(b, set),
        }
    }

    /// The reads of `this.f` in `e` (not the field an assignment writes), where `set` holds
    /// the fields assigned so far.
    fn reads(&mut self, e: &hir::Expr, set: &[u32]) {
        let this = self.this;
        let mut written = vec![];
        crate::visit_ref::exprs_in(e, &mut |x| {
            if let E::Assign { place, .. } = &x.kind {
                written.push(&**place as *const hir::Expr);
            }
        });
        let mut found = vec![];
        crate::visit_ref::exprs_in(e, &mut |x| {
            if let E::Field { base, index, .. } = &x.kind {
                if matches!(base.kind, E::Local(l, _) if l == this)
                    && !written.contains(&(x as *const hir::Expr))
                {
                    found.push((*index, x.span));
                }
            }
        });
        let mut calls = vec![];
        crate::visit_ref::exprs_in(e, &mut |x| {
            if let Some(target) = this_call(x, this) {
                calls.push((target, x.span));
            }
        });
        for (target, span) in calls {
            let unassigned = self
                .needed
                .iter()
                .copied()
                .filter(|f| !set.contains(f))
                .collect();
            self.calls.push((target, span, unassigned));
        }
        for (idx, span) in found {
            if self.needed.contains(&idx)
                && !set.contains(&idx)
                && !self.reported.iter().any(|(i, _)| *i == idx)
            {
                self.reported.push((idx, span));
            }
        }
    }
}

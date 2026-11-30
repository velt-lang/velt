//! A method a constructor calls on `this` that reads a field the constructor has not assigned
//! yet (#4082). JavaScript reads `undefined` there, and a member of it, or a call of it, throws a
//! `TypeError`. The program compiles, as tsc accepts it; where the field's type has no empty
//! value (a class instance, a `Map`, a function) its slot holds nothing, so such a read stops the
//! program with that `TypeError`'s text instead (the owner's decision). A number, string, array or
//! nullable field reads its zero, as the classes docs describe.
//!
//! While checking a constructor (body/ctor.rs), each call on `this` is recorded with the own
//! fields without a default that are not assigned on every path to it. Once every body is
//! checked, the reads each method makes through `this` of fields it hasn't assigned itself are
//! collected, following the methods it calls on `this` in turn (a virtual call: every override of
//! the slot in the class and its subclasses). A read is tested when the field is:
//!
//! - one of the constructor's class's fields not assigned at the call; or
//! - a field a subclass declares, read by an override in that subclass (when the constructor
//!   runs as the subclass's `super(...)`, the subclass's fields, initialized ones too, are set
//!   only after it returns, as in JavaScript).
//!
//! The test (`Intrinsic::FieldUnset`, the slot's first word is zero) is put before those reads
//! only, in the methods that make them (`guard_reads`): no other code changes. Its message is
//! Node's for how the read is used: `Cannot read properties of undefined (reading 'v')` for a
//! member, `this.f is not a function` for a call, and one naming the field otherwise (a getter
//! returning it). A method that hands `this` to anything else (a function, a closure, a field)
//! is followed no further.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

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
    // The reads to test, by method: the span of each `this.f` and the field's index.
    let mut guards: FxHashMap<DefId, Vec<(Span, u32)>> = FxHashMap::default();
    for call in calls {
        let methods = methods_of(cx, call.class, call.target);
        for r in reads.of(cx, &methods) {
            let (owner, f) = r.field;
            // The constructor's own field not assigned yet, or a subclass's field read by its
            // override while this constructor runs as its `super(...)`.
            let unset = match owner == call.class {
                true => call.unassigned.contains(&f),
                false => is_subclass(cx, owner, call.class),
            };
            if unset && !zero_is_value(cx, owner, f) {
                let at = guards.entry(r.method).or_default();
                if !at.contains(&(r.span, f)) {
                    at.push((r.span, f));
                }
            }
        }
    }
    for (m, sites) in guards {
        guard_reads(cx, m, &sites);
    }
}

/// Each read of `sites` (a `this.f` by span and field index) in method `m`'s body, tested
/// first: a field that holds no value yet stops the program with JavaScript's `TypeError` for
/// how the read is used (module docs). Nothing else changes.
fn guard_reads(cx: &mut Ctx, m: DefId, sites: &[(Span, u32)]) {
    let Some(Some(Def::Fn(f))) = cx.defs.get(m.0 as usize) else {
        return;
    };
    let messages = read_messages(cx, &f.body.block, sites);
    let (bool_, never, str_) = (cx.ty.bool_, cx.ty.never, cx.ty.str_);
    let Some(Some(Def::Fn(f))) = cx.defs.get_mut(m.0 as usize) else {
        return;
    };
    let mut g = Guard {
        this: LocalId(0),
        left: sites.to_vec(),
        messages,
        types: (bool_, never, str_),
    };
    crate::visit::block(&mut f.body.block, &mut g);
}

/// The message of each read in `sites`: JavaScript's `TypeError` for a member read or call of
/// `undefined` (`Cannot read properties of undefined (reading 'v')`, `this.f is not a
/// function`), else one saying the field is read before the constructor assigns it.
fn read_messages(cx: &Ctx, b: &hir::Block, sites: &[(Span, u32)]) -> FxHashMap<Span, String> {
    let this = LocalId(0);
    let site = |e: &Expr| match &e.kind {
        E::Field { base, index, .. }
            if is_this(base, this) && sites.contains(&(e.span, *index)) =>
        {
            Some(*index)
        }
        _ => None,
    };
    let field_of = |e: &Expr, j: u32| {
        cx.class_of(e.ty)
            .map(|(d, _)| field_name(cx, d, j))
            .unwrap_or_default()
    };
    let mut out = FxHashMap::default();
    crate::visit_ref::exprs(b, &mut |x| match &x.kind {
        E::Field { base, index, .. } if site(base).is_some() => {
            let name = field_of(base, *index);
            out.insert(
                base.span,
                format!("TypeError: Cannot read properties of undefined (reading '{name}')"),
            );
        }
        E::Call {
            callee: Callee::Indirect(c),
            ..
        } if site(c).is_some() => {
            let name = site(c)
                .map(|i| this_field_name(cx, x, i))
                .unwrap_or_default();
            out.insert(c.span, format!("TypeError: this.{name} is not a function"));
        }
        E::Call { callee, args } if args.first().is_some_and(|a| site(a).is_some()) => {
            let member = match callee {
                Callee::Def(d, _) => member_name(&cx.fn_info(*d).name),
                _ => String::new(),
            };
            if let Some(a) = args.first() {
                out.entry(a.span).or_insert(format!(
                    "TypeError: Cannot read properties of undefined (reading '{member}')"
                ));
            }
        }
        _ => {}
    });
    for &(span, idx) in sites {
        out.entry(span).or_insert_with(|| {
            format!(
                "TypeError: this.{} is read before the constructor assigns it",
                field_by_index(cx, b, idx)
            )
        });
    }
    out
}

/// The member a method's name is (`size` of `std/prelude/map::Map.size`).
fn member_name(qualified: &str) -> String {
    qualified
        .rsplit(['.', ':'])
        .next()
        .unwrap_or(qualified)
        .to_string()
}

/// The name of field `idx` of `this`, read in a method whose body is `b` (`this`'s class).
fn field_by_index(cx: &Ctx, b: &hir::Block, idx: u32) -> String {
    let mut name = String::new();
    crate::visit_ref::exprs(b, &mut |x| {
        if let E::Field { base, index, .. } = &x.kind {
            if *index == idx && is_this(base, LocalId(0)) && name.is_empty() {
                name = cx
                    .class_of(base.ty)
                    .map(|(d, _)| field_name(cx, d, idx))
                    .unwrap_or_default();
            }
        }
    });
    name
}

fn this_field_name(cx: &Ctx, call: &Expr, idx: u32) -> String {
    let E::Call {
        callee: Callee::Indirect(c),
        ..
    } = &call.kind
    else {
        return String::new();
    };
    let E::Field { base, .. } = &c.kind else {
        return String::new();
    };
    cx.class_of(base.ty)
        .map(|(d, _)| field_name(cx, d, idx))
        .unwrap_or_default()
}

/// Wraps each read of `left` as `{ if (FieldUnset(this.f)) panic(message); this.f }`, once.
struct Guard {
    this: LocalId,
    left: Vec<(Span, u32)>,
    messages: FxHashMap<Span, String>,
    types: (crate::hir::TyId, crate::hir::TyId, crate::hir::TyId),
}

impl crate::visit::VisitMut for Guard {
    fn expr(&mut self, e: &mut Expr) {
        let E::Field { base, index, .. } = &e.kind else {
            return;
        };
        if !is_this(base, self.this) {
            return;
        }
        let Some(at) = self
            .left
            .iter()
            .position(|&(s, i)| s == e.span && i == *index)
        else {
            return;
        };
        self.left.swap_remove(at);
        let (bool_, never, str_) = self.types;
        let span = e.span;
        let msg = self.messages.get(&span).cloned().unwrap_or_default();
        let mk = |kind: E, ty| Expr { kind, ty, span };
        let read = e.clone();
        // The test forms the field's place only: a borrow, so an unset pointer is never
        // counted.
        let mut place = read.clone();
        if let E::Field { mode, .. } = &mut place.kind {
            *mode = hir::UseMode::Borrow;
        }
        let unset = mk(
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::FieldUnset),
                args: vec![place],
            },
            bool_,
        );
        let stop = mk(
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::Panic),
                args: vec![mk(E::Lit(hir::Lit::Str(msg)), str_)],
            },
            never,
        );
        let test = hir::Stmt {
            kind: SK::If {
                cond: unset,
                then: hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: SK::Expr(stop),
                        span,
                    }],
                    value: None,
                    span,
                },
                els: None,
            },
            span,
        };
        let ty = e.ty;
        *e = mk(
            E::Block(hir::Block {
                stmts: vec![test],
                value: Some(Box::new(read)),
                span,
            }),
            ty,
        );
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

/// A read of `this.f` that may run before `f` is assigned: the field (declaring class, index),
/// the method that reads it and where.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Read {
    field: (DefId, u32),
    method: DefId,
    span: Span,
}

/// The reads (`Read`) each method makes through `this` of fields it hasn't assigned itself,
/// following its calls on `this` (what a callee reads counts where the caller has not assigned
/// it before the call).
#[derive(Default)]
struct Reads {
    memo: FxHashMap<DefId, Vec<Read>>,
    busy: FxHashSet<DefId>,
}

impl Reads {
    fn of(&mut self, cx: &Ctx, methods: &[DefId]) -> FxHashSet<Read> {
        let mut out = FxHashSet::default();
        for &m in methods {
            out.extend(self.summary(cx, m));
        }
        out
    }

    fn summary(&mut self, cx: &Ctx, m: DefId) -> Vec<Read> {
        if let Some(s) = self.memo.get(&m) {
            return s.clone();
        }
        // A method that calls itself: what it reads is found on the way in.
        if !self.busy.insert(m) {
            return vec![];
        }
        let mut out: Vec<Read> = vec![];
        if let (Some(owner), Some(Some(Def::Fn(f)))) =
            (method_owner(cx, m), cx.defs.get(m.0 as usize))
        {
            let n = cx.adt(owner).map_or(0, |a| a.fields.len()) as u32;
            let mut flow = ReadFlow::new(LocalId(0), (0..n).collect());
            flow.block(&f.body.block, Some(vec![]));
            for (i, span) in std::mem::take(&mut flow.unassigned_reads) {
                let r = Read {
                    field: (declarer(cx, owner, i), i),
                    method: m,
                    span,
                };
                if !out.contains(&r) {
                    out.push(r);
                }
            }
            for (target, _, unassigned) in std::mem::take(&mut flow.calls) {
                for callee in methods_of(cx, owner, target) {
                    for r in self.summary(cx, callee) {
                        // A field of a subclass of `owner` (past its layout) is never assigned
                        // here; one of `owner`'s counts if not assigned before the call.
                        let i = r.field.1;
                        if (i >= n || unassigned.contains(&i)) && !out.contains(&r) {
                            out.push(r);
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

/// The own fields a constructor (or method) has assigned at each point of its body, in the
/// order it runs, statements and the expressions in them alike (`None`: no path reaches it),
/// and the first read of each field in `needed` where it isn't yet (TS2565).
pub(crate) struct ReadFlow {
    pub this: LocalId,
    pub needed: Vec<u32>,
    pub reported: Vec<(u32, velt_common::Span)>,
    /// Every read of a field of `needed` where it isn't assigned yet (`reported` has the first).
    pub unassigned_reads: Vec<(u32, velt_common::Span)>,
    /// The fields assigned on every `return` seen so far (`None`: none seen).
    pub exits: Option<Vec<u32>>,
    /// Each method call on `this`, and the fields of `needed` not assigned where it runs.
    pub calls: Vec<(Target, velt_common::Span, Vec<u32>)>,
    /// The loops the walk is in, innermost last: each one's label and what is assigned on
    /// every `break` that leaves it so far.
    pub loops: Vec<(Option<String>, Option<Vec<u32>>)>,
}

/// The fields assigned on both of two paths that meet.
pub(crate) fn meet(a: Option<Vec<u32>>, b: Option<Vec<u32>>) -> Option<Vec<u32>> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.into_iter().filter(|x| b.contains(x)).collect()),
    }
}

type Set = Option<Vec<u32>>;

impl ReadFlow {
    pub(crate) fn new(this: LocalId, needed: Vec<u32>) -> Self {
        ReadFlow {
            this,
            needed,
            reported: vec![],
            unassigned_reads: vec![],
            exits: None,
            calls: vec![],
            loops: vec![],
        }
    }

    pub fn block(&mut self, b: &hir::Block, mut set: Set) -> Set {
        for st in &b.stmts {
            set = self.stmt(st, set);
        }
        match &b.value {
            Some(e) => self.expr(e, set),
            None => set,
        }
    }

    fn stmt(&mut self, st: &hir::Stmt, set: Set) -> Set {
        // No path reaches it: nothing to check.
        set.as_ref()?;
        match &st.kind {
            SK::Let { init, .. } => match init {
                Some(e) => self.expr(e, set),
                None => set,
            },
            SK::LetPat { init, .. } => self.expr(init, set),
            SK::Expr(e) => self.expr(e, set),
            SK::Return(e) => {
                let now = match e {
                    Some(e) => self.expr(e, set),
                    None => set,
                };
                self.exits = meet(self.exits.take(), now);
                None
            }
            SK::Break(label) => {
                let at = match label {
                    None => self.loops.len().checked_sub(1),
                    Some(l) => self
                        .loops
                        .iter()
                        .rposition(|(n, _)| n.as_deref() == Some(l)),
                };
                if let Some(at) = at {
                    let prev = self.loops[at].1.take();
                    self.loops[at].1 = meet(prev, set);
                }
                None
            }
            SK::Continue(_) => None,
            SK::If { cond, then, els } => {
                let set = self.expr(cond, set);
                let t = self.block(then, set.clone());
                let e = match els {
                    Some(els) => self.block(els, set),
                    None => set,
                };
                meet(t, e)
            }
            // A loop's body may run no time, unless its condition is `true` (also a `do`'s
            // body, `while (true) { body; if (!c) break; }`): then it is left only through a
            // `break`, with what each `break` has assigned.
            SK::While {
                label,
                cond,
                body,
                step,
            } => {
                let forever = matches!(cond.kind, E::Lit(hir::Lit::Bool(true)));
                let set = self.expr(cond, set);
                self.loops.push((label.clone(), None));
                let end = self.block(body, set.clone());
                if let Some(step) = step {
                    // A `continue` reaches the step too: what the loop entered with is safe.
                    self.expr(step, meet(end, set.clone()));
                }
                let (_, breaks) = self.loops.pop().unwrap_or((None, None));
                match forever {
                    true => breaks,
                    false => meet(set, breaks),
                }
            }
            SK::ForOf {
                label, iter, body, ..
            } => {
                let set = self.expr(iter, set);
                self.loops.push((label.clone(), None));
                self.block(body, set.clone());
                let (_, breaks) = self.loops.pop().unwrap_or((None, None));
                meet(set, breaks)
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
                        after.map(|mut a| {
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

    /// `e`, in the order it runs: what is assigned after it, each read of `this.f` checked
    /// against what is assigned where it runs, and each call on `this` recorded.
    fn expr(&mut self, e: &hir::Expr, set: Set) -> Set {
        set.as_ref()?;
        let this = self.this;
        match &e.kind {
            E::Assign { place, value } => {
                let set = self.expr(value, set);
                match &place.kind {
                    E::Field { base, index, .. } if is_this(base, this) => set.map(|mut s| {
                        if !s.contains(index) {
                            s.push(*index);
                        }
                        s
                    }),
                    _ => self.expr(place, set),
                }
            }
            E::Field { base, index, .. } if is_this(base, this) => {
                self.read(*index, e.span, set.as_deref().unwrap_or(&[]));
                set
            }
            E::If { cond, then, els } => {
                let set = self.expr(cond, set);
                let t = self.expr(then, set.clone());
                let e = self.expr(els, set);
                meet(t, e)
            }
            E::Logical { lhs, rhs, .. } => {
                let set = self.expr(lhs, set);
                let r = self.expr(rhs, set.clone());
                meet(set, r)
            }
            E::Match { scrutinee, arms } => {
                let set = self.expr(scrutinee, set);
                let mut out: Set = None;
                for a in arms {
                    let s = match &a.guard {
                        Some(g) => self.expr(g, set.clone()),
                        None => set.clone(),
                    };
                    let s = self.expr(&a.body, s);
                    out = meet(out, s);
                }
                if arms.is_empty() {
                    return set;
                }
                out
            }
            E::Block(b) => self.block(b, set),
            E::Throw(x) => {
                self.expr(x, set);
                None
            }
            E::Call { callee, args } => {
                let mut set = set;
                if let Callee::Indirect(c) = callee {
                    set = self.expr(c, set);
                }
                for a in args {
                    set = self.expr(a, set);
                }
                if let (Some(target), Some(now)) = (this_call(e, this), &set) {
                    let unassigned = self
                        .needed
                        .iter()
                        .copied()
                        .filter(|f| !now.contains(f))
                        .collect();
                    self.calls.push((target, e.span, unassigned));
                }
                set
            }
            _ => {
                // Any other expression: its parts in order.
                let mut set = set;
                for x in children(e) {
                    set = self.expr(x, set);
                }
                set
            }
        }
    }

    /// A read of field `idx` of `this` where `set` is assigned.
    fn read(&mut self, idx: u32, span: velt_common::Span, set: &[u32]) {
        if !self.needed.contains(&idx) || set.contains(&idx) {
            return;
        }
        self.unassigned_reads.push((idx, span));
        if !self.reported.iter().any(|(i, _)| *i == idx) {
            self.reported.push((idx, span));
        }
    }
}

/// The subexpressions of `e` in the order they run (closures and literals have none).
fn children(e: &hir::Expr) -> Vec<&hir::Expr> {
    match &e.kind {
        E::Lit(_)
        | E::ConstArray(_)
        | E::Global(_)
        | E::FnRef(..)
        | E::Closure(_)
        | E::Local(..) => {
            vec![]
        }
        E::Unary { expr: x, .. }
        | E::Cast(x)
        | E::Await(x)
        | E::WrapSome(x)
        | E::UnwrapSome(x, _)
        | E::UnwrapVariant { expr: x, .. }
        | E::Upcast(x)
        | E::Downcast(x)
        | E::ToDyn { expr: x, .. }
        | E::Throw(x)
        | E::Field { base: x, .. } => vec![&**x],
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => vec![&**lhs, &**rhs],
        E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
            vec![&**place, &**value]
        }
        E::Index { base, index, .. } => vec![&**base, &**index],
        E::Call { callee, args } => {
            let mut out: Vec<&hir::Expr> = vec![];
            if let Callee::Indirect(c) = callee {
                out.push(c);
            }
            out.extend(args.iter());
            out
        }
        E::If { cond, then, els } => vec![&**cond, &**then, &**els],
        E::AdtLit { fields: xs, .. }
        | E::Variant { args: xs, .. }
        | E::ArrayLit(xs)
        | E::Tuple(xs)
        | E::New { args: xs, .. } => xs.iter().collect(),
        E::Block(_) | E::Match { .. } => vec![],
    }
}

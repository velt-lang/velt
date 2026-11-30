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
            let mut flow = ReadFlow::new(LocalId(0), (0..n).collect());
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

/// The own fields a constructor (or method) has assigned at each point of its body, in the
/// order it runs, statements and the expressions in them alike (`None`: no path reaches it),
/// and the first read of each field in `needed` where it isn't yet (TS2565).
pub(crate) struct ReadFlow {
    pub this: LocalId,
    pub needed: Vec<u32>,
    pub reported: Vec<(u32, velt_common::Span)>,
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
        if self.needed.contains(&idx)
            && !set.contains(&idx)
            && !self.reported.iter().any(|(i, _)| *i == idx)
        {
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

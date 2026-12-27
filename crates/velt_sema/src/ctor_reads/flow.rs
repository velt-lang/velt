//! The walk of a constructor's (or method's) body in the order it runs: which own fields are
//! assigned at each point, the reads of those that aren't yet, and the calls on `this` (module
//! docs of `ctor_reads`).

use super::{is_this, this_call, Target};
use crate::hir::{self, Callee, DefId, ExprKind as E, LocalId, StmtKind as SK};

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
    /// The loops the walk is in, innermost last: each one's label, what is assigned on every
    /// `break` that leaves it so far, and on every `continue` of it so far.
    pub loops: Vec<Loop>,
    /// The targets of the constructor's `??=` and `||=` on a field of `this` whose read of the
    /// field is no read before its assignment (`ctor::logical_reads`).
    pub logical: Vec<velt_common::Span>,
    /// The fields of `needed` not assigned yet where `this` escapes: a closure made, a method
    /// called on it, `this` handed on (`ctor_reads::check` tests their reads elsewhere).
    pub escaped: Vec<u32>,
    /// `this` escapes anywhere (also after every field of `needed` is assigned).
    pub escapes: bool,
    /// Each closure made, and what is assigned where it is made: an escape when it captures
    /// `this` (`Ctx::this_free_closures`, #4298).
    pub closures: Vec<(DefId, Vec<u32>)>,
    /// The base class's constructor: `super(...)` hands it `this`, but an own field holds
    /// nothing until it returns either way, and what its overrides read is checked on their own
    /// (`ctor_reads::check`), so that is no escape.
    pub super_ctor: Option<hir::DefId>,
}

/// A loop the walk is in: its label, and what is assigned on every `break` and `continue` of
/// it so far (`None`: none seen).
pub struct Loop {
    label: Option<String>,
    breaks: Set,
    continues: Set,
}

/// The field of `this` that condition `c` tests for holding nothing (`FieldUnset(this.f)`).
fn unset_field(c: &hir::Expr, this: LocalId) -> Option<u32> {
    let E::Call {
        callee: Callee::Intrinsic(hir::Intrinsic::FieldUnset),
        args,
    } = &c.kind
    else {
        return None;
    };
    match &args.first()?.kind {
        E::Field { base, index, .. } if is_this(base, this) => Some(*index),
        _ => None,
    }
}

/// What `a` assigns, and then `b` (`None`: `a` reaches nowhere).
fn union(a: Set, b: Option<&[u32]>) -> Set {
    let mut a = a?;
    for x in b.unwrap_or(&[]) {
        if !a.contains(x) {
            a.push(*x);
        }
    }
    Some(a)
}

/// The fields assigned on both of two paths that meet.
pub(crate) fn meet(a: Option<Vec<u32>>, b: Option<Vec<u32>>) -> Option<Vec<u32>> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.into_iter().filter(|x| b.contains(x)).collect()),
    }
}

type Set = Option<Vec<u32>>;

impl Loop {
    fn new(label: &Option<String>) -> Self {
        Loop {
            label: label.clone(),
            breaks: None,
            continues: None,
        }
    }
}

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
            logical: vec![],
            escaped: vec![],
            escapes: false,
            closures: vec![],
            super_ctor: None,
        }
    }

    pub fn block(&mut self, b: &hir::Block, mut set: Set) -> Set {
        velt_common::work_counts::add(velt_common::work_counts::Work::CheckedBlocks, 1);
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
                if let Some(l) = self.loop_of(label.as_deref()) {
                    l.breaks = meet(l.breaks.take(), set);
                }
                None
            }
            SK::Continue(label) => {
                if let Some(l) = self.loop_of(label.as_deref()) {
                    l.continues = meet(l.continues.take(), set);
                }
                None
            }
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
                self.loops.push(Loop::new(label));
                let end = self.block(body, set.clone());
                if let Some(step) = step {
                    // Each `continue` reaches the step too (a `do`'s condition is in it).
                    let continues = self.loops.last_mut().and_then(|l| l.continues.take());
                    self.expr(step, meet(end, continues));
                }
                let breaks = self.loops.pop().and_then(|l| l.breaks);
                match forever {
                    true => breaks,
                    false => meet(set, breaks),
                }
            }
            SK::ForOf {
                label, iter, body, ..
            } => {
                let set = self.expr(iter, set);
                self.loops.push(Loop::new(label));
                self.block(body, set.clone());
                let breaks = self.loops.pop().and_then(|l| l.breaks);
                meet(set, breaks)
            }
            // A `catch` may run before any statement of the `try` did; a `finally`, before any
            // statement of either. A `return` in either leaves after the `finally`, with what
            // it assigns too.
            SK::Try {
                body,
                catch,
                finally,
            } => {
                let outer = match finally {
                    Some(_) => Some(self.exits.take()),
                    None => None,
                };
                let b = self.block(body, set.clone());
                let after = match catch {
                    Some((_, c)) => {
                        let c = self.block(c, set.clone());
                        meet(b, c)
                    }
                    None => b,
                };
                let Some(f) = finally else { return after };
                let f = self.block(f, set);
                let inner = self.exits.take();
                self.exits = meet(outer.flatten(), union(inner, f.as_deref()));
                let f = f?;
                union(after, Some(&f))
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
            // A test of the slot, not a read of the value (`ctor_logical`).
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::FieldUnset),
                ..
            } => set,
            // `this` escapes: as a value (an argument, a method's receiver) or in a closure.
            E::Local(l, _) if *l == this => {
                self.escape(set.as_deref().unwrap_or(&[]));
                set
            }
            // A closure made here: it lets `this` escape if it captures it, which the
            // constructor's check decides once the walk is done (`closures`).
            E::Closure(d) => {
                self.closures.push((*d, set.clone().unwrap_or_default()));
                set
            }
            E::Field { base, index, .. } if is_this(base, this) => {
                self.read(*index, e.span, set.as_deref().unwrap_or(&[]));
                set
            }
            E::If { cond, then, els } => {
                let set = self.expr(cond, set);
                let t = self.expr(then, set.clone());
                // A logical assignment on a slot that may hold nothing (`ctor_logical`): `f`
                // holds a value where the test fails. `??=` / `||=` assign it where it passes;
                // a statement `&&=` leaves it unset there.
                let e = match unset_field(cond, this) {
                    Some(f) => self.expr(els, union(set, Some(&[f]))),
                    None => self.expr(els, set),
                };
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
            // The stop of a value `&&=` on an unset slot (`ctor_logical`).
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::Panic),
                ..
            } => None,
            E::Call { callee, args } => {
                let mut set = set;
                if let Callee::Indirect(c) = callee {
                    set = self.expr(c, set);
                }
                let is_super = matches!(callee, Callee::Def(d, _) if Some(*d) == self.super_ctor);
                for (i, a) in args.iter().enumerate() {
                    set = match is_super && i == 0 && is_this(a, this) {
                        true => set,
                        false => self.expr(a, set),
                    };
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

    /// The loop a `break` or `continue` with `label` leaves.
    fn loop_of(&mut self, label: Option<&str>) -> Option<&mut Loop> {
        match label {
            None => self.loops.last_mut(),
            Some(l) => self
                .loops
                .iter_mut()
                .rev()
                .find(|x| x.label.as_deref() == Some(l)),
        }
    }

    /// `this` escapes where `set` is assigned.
    pub(crate) fn escape(&mut self, set: &[u32]) {
        self.escapes = true;
        for &f in &self.needed {
            if !set.contains(&f) && !self.escaped.contains(&f) {
                self.escaped.push(f);
            }
        }
    }

    /// A read of field `idx` of `this` where `set` is assigned.
    fn read(&mut self, idx: u32, span: velt_common::Span, set: &[u32]) {
        if !self.needed.contains(&idx) || set.contains(&idx) || self.logical.contains(&span) {
            return;
        }
        self.unassigned_reads.push((idx, span));
        if !self.reported.iter().any(|(i, _)| *i == idx) {
            self.reported.push((idx, span));
        }
    }
}

/// The subexpressions of `e` in the order they run (closures and literals have none).
pub(crate) fn children(e: &hir::Expr) -> Vec<&hir::Expr> {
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

//! Appending to a string variable, a module-level `let` or a field in place: `s += x`,
//! `s = s + x` and `` s = `${s}${x}` `` (sema lowers all three to `s = StrConcat(s, …)`). The old
//! value of `s` is dead after the assignment, so the new text goes onto the end of it with
//! std's `strAppend` (amortized O(1): in place when `s` holds the only reference to its
//! buffer, which grows geometrically) instead of copying the whole string every time, which made
//! a loop of appends quadratic.
//!
//! The text appended (everything after the leading read of `s`) is evaluated first and `s` is
//! only touched once all of it is: a part that throws leaves `s` unchanged, as in JS. Each part's
//! value is held against the parts after it and then pushed onto `s` itself (no string in
//! between) when every formatted part is a number or a boolean; otherwise the text is built into
//! a string of its own first. When that text may change `s` itself (it reads `s`, or calls code
//! that could reach it), `s` keeps its old value alive while the text is evaluated (one count
//! increment), as JS reads `s` before the right-hand side runs.

use std::collections::VecDeque;

use velt_sema::hir::{self, Callee, Intrinsic, LocalId, TyId, TyKind};

use super::assign_target::Pinned;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::sequence::Later;
use super::template::{flatten, Part};
use super::{unit, FnLower};
use crate::vir::{Operand, Place, Ty, STR_AGG};

const STR: Ty = Ty::Agg(STR_AGG);

/// What the appended text may do to the target without the old value being kept alive.
struct Target<'e> {
    place: &'e hir::Expr,
    /// Direct calls are allowed in the text: the target is a plain local no other code can
    /// reach (not captured by a closure, not a parameter written in place).
    calls_ok: bool,
    /// An array element (`xs[i] += x`): its place is formed after the text, so the text must
    /// leave everything alone (no call, no assignment that could move the index or the
    /// array); otherwise the assignment is not an append.
    element: bool,
}

impl FnLower<'_, '_> {
    /// `place = value` as an in-place append when `value` is a concatenation that starts with a
    /// read of the string `place` (a local, or a field path rooted at one). `None` (nothing
    /// emitted) for any other assignment.
    pub(super) fn str_append(&mut self, place: &hir::Expr, value: &hir::Expr) -> Option<Operand> {
        let hir::ExprKind::Call {
            callee: Callee::Intrinsic(Intrinsic::StrConcat),
            ..
        } = &value.kind
        else {
            return None;
        };
        let mut parts = vec![];
        flatten(value, &mut parts, &mut |c| self.const_cond(c));
        let (Part::Str(read), rest) = parts.split_first()? else {
            return None;
        };
        if !same_place(read, place) {
            return None;
        }
        self.append_parts(place, rest)
    }

    /// `place += value` on a string, as an in-place append (`None`: not a string target this
    /// applies to, nothing emitted).
    pub(super) fn str_append_compound(
        &mut self,
        place: &hir::Expr,
        value: &hir::Expr,
    ) -> Option<Operand> {
        let mut parts = vec![];
        flatten(value, &mut parts, &mut |c| self.const_cond(c));
        self.append_parts(place, &parts)
    }

    /// Append the text of `rest` to the string `place`, if it owns its value.
    fn append_parts(&mut self, place: &hir::Expr, rest: &[Part]) -> Option<Operand> {
        let ty = self.sub(place.ty);
        if !matches!(self.cx.kind(ty), TyKind::Str) {
            return None;
        }
        let target = self.append_target(place)?;
        let cx = &*self.cx;
        // A function value passed to a call may be a closure that captures the target.
        let is_fn = |t: TyId| {
            matches!(
                cx.kind(t),
                TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_)
            )
        };
        let alone = rest.iter().all(|p| match p {
            Part::Text(_) => true,
            Part::Str(e) | Part::Format(e, _) => leaves_alone(e, &target, &is_fn),
        });
        // A guard, not a case any program reaches today: an element target is taken only when
        // the text calls and assigns nothing (`append_target`), so the text reading the element
        // is all that makes it not alone, and that path shares the element before appending.
        // The element's place is formed after the text; keep it to texts that leave it alone.
        if target.element && !alone {
            return None;
        }
        let done = match alone {
            true => self.append_now(place, rest, ty),
            false => self.append_keeping_old(place, rest, ty),
        };
        // The flag of a field a constructor may find unassigned (`Cx::set_slot`).
        if let hir::ExprKind::Field { base, index, .. } = &place.kind {
            let bt = self.sub(base.ty);
            if !self.dead() && self.cx.set_slot(bt, *index).is_some() {
                let p = self.place_expr(place);
                self.mark_written(place, &p);
            }
        }
        Some(done)
    }

    /// Can `place` be appended to in place: does it own its string, the way an assignment
    /// drops the old value? Fields moved out of a local (re-initialized by the assignment) and
    /// locals that only borrow their value are not.
    fn append_target<'e>(&mut self, place: &'e hir::Expr) -> Option<Target<'e>> {
        match &place.kind {
            hir::ExprKind::Local(id, _) => {
                let info = &self.info[id.0 as usize];
                info.vir?;
                let owned = info.droppable && !info.cell;
                (owned || info.indirect).then_some(Target {
                    place,
                    calls_ok: owned && !info.indirect,
                    element: false,
                })
            }
            // A module-level `let` (its slot of the module state, #3947): it owns its string as a
            // field does. Any call in the text may reach it, so the text keeps its old value
            // alive then (`calls_ok: false`).
            hir::ExprKind::Global(d) if self.slot_of(*d).is_some() => Some(Target {
                place,
                calls_ok: false,
                element: false,
            }),
            // An element of an array of strings, at an index that is a variable or a constant,
            // in an array reached by a field path (`xs[i] += x`, `this.parts[k] += x`): evaluating
            // the path and the index again reads the same element while nothing changes them.
            hir::ExprKind::Index { base, index, .. } => {
                let bty = self.sub(base.ty);
                let array = matches!(self.cx.kind(bty), TyKind::Array(_));
                let slot = |d: hir::DefId| self.slot_of(d).is_some();
                let simple = matches!(index.kind, hir::ExprKind::Local(..) | hir::ExprKind::Lit(_));
                (simple && array && is_field_path(base, &slot)).then_some(Target {
                    place,
                    calls_ok: false,
                    element: true,
                })
            }
            hir::ExprKind::Field { base, index, .. } => {
                // Only paths of fields rooted at a variable or a module-level `let`: evaluating
                // them again (after the appended text) has no effect of its own.
                let slot = |d: hir::DefId| self.slot_of(d).is_some();
                if !is_field_path(base, &slot) {
                    return None;
                }
                if let hir::ExprKind::Local(id, _) = &base.kind {
                    if self.info[id.0 as usize].moved_fields.contains(index) {
                        return None;
                    }
                }
                Some(Target {
                    place,
                    calls_ok: false,
                    element: false,
                })
            }
            _ => None,
        }
    }

    /// The appended text cannot change the target: evaluate it, then append. Parts that cannot
    /// fail half-way go straight onto the end of the target (no string in between).
    fn append_now(&mut self, place: &hir::Expr, rest: &[Part], ty: TyId) -> Operand {
        if rest.len() > 1 && rest.iter().all(|p| !may_fail(p)) {
            let p = self.place_expr(place);
            let bp = self.addr(p);
            self.push_parts_onto(&bp, rest);
            return unit();
        }
        let element = matches!(place.kind, hir::ExprKind::Index { .. });
        if !element && !matches!(rest, [Part::Text(_) | Part::Str(_)]) && self.evaluable_first(rest)
        {
            // Every part evaluated first, then pushed onto the target: a part that throws
            // leaves the target as it was, and no string is built in between.
            let values = self.eval_parts(rest);
            if self.dead() {
                return unit();
            }
            let p = self.place_expr(place);
            let bp = self.addr(p);
            for (part, v) in rest.iter().zip(values) {
                self.push_onto(&bp, part, v);
            }
            return unit();
        }
        if let [Part::Text(s)] = rest {
            // `s += "</div>"`: the literal pushed onto the target, inline when it can be.
            let p = self.place_expr(place);
            let bp = self.addr(p);
            self.push_text_onto(&bp, s);
            return unit();
        }
        let text = match rest {
            [Part::Str(e)] => self.expr(e),
            _ => self.build_parts(rest, ty),
        };
        if self.dead() {
            return unit();
        }
        let text = self.operand_addr(text, STR);
        let p = self.place_expr(place);
        self.append_to(p, text);
        unit()
    }

    /// The appended text may change the target: share its old value first, evaluate the text
    /// into a string of its own, then put the old value back (dropping whatever the text left
    /// there; the count is back to one when it left the target alone) and append.
    fn append_keeping_old(&mut self, place: &hir::Expr, rest: &[Part], ty: TyId) -> Operand {
        let pin = match place.kind {
            hir::ExprKind::Local(..) => None,
            _ => {
                let texts: Vec<_> = (rest.iter())
                    .filter_map(|p| match p {
                        Part::Text(_) => None,
                        Part::Str(e) | Part::Format(e, _) => Some(*e),
                    })
                    .collect();
                self.pin_target(place, &VecDeque::new(), (&texts, later_parts(rest)))
            }
        };
        let first = self.place_expr(place);
        let old = self.share_value(Operand::Copy(first), ty);
        let old = self.own_value(old, ty);
        // A text that reads the target itself (`s += s`) is built apart: its value held while the
        // old one goes back would be a second reference to the target's buffer, and the first
        // push would copy the whole target out of a buffer with room.
        let reads_target = |p: &Part| matches!(p, Part::Str(e) if same_place(e, place));
        if !rest.iter().any(reads_target) && self.evaluable_first(rest) {
            return self.keep_old_and_push(place, rest, old, pin, ty);
        }
        let text = self.build_parts(rest, ty);
        if self.dead() {
            return unit();
        }
        let text = self.operand_addr(text, STR);
        let old = self.take_owned(old);
        let p = match &place.kind {
            hir::ExprKind::Local(id, _) => {
                let p = self.place_expr(place);
                self.drop_old(*id, &old);
                self.store(p.clone(), old);
                self.mark_init(*id);
                p
            }
            _ => {
                // Formed again: the text may have replaced objects along the path. When it
                // replaced the object the target lies in, the text goes to a string of its
                // own, dropped with it.
                let p = self.place_after(pin.as_ref(), place, &mut VecDeque::new());
                let (o, t) = (old.clone(), text.clone());
                let write = |this: &mut Self, p: Place| {
                    let prev = this.copy_to_temp(Operand::Copy(p.clone()), STR);
                    this.store(p.clone(), old);
                    this.drop_glue(Place::local(prev), ty);
                    this.append_to(p, text);
                };
                let skip = |this: &mut Self| {
                    let scratch = Place::local(this.copy_to_temp(o, STR));
                    this.append_to(scratch.clone(), t);
                    this.drop_glue(scratch, ty);
                };
                self.write_pinned(pin, p, write, skip);
                return unit();
            }
        };
        self.append_to(p, text);
        unit()
    }

    /// [`append_keeping_old`](Self::append_keeping_old) without a string in between: every part
    /// is evaluated first (`old` holds the target's old value meanwhile), each string value
    /// that may be the target's slot held also against what follows (a part that read the target
    /// another way, `f() + same.s` or `f() + (c ? s : t)`, keeps what it read when the old
    /// value goes back and the parts before it are pushed onto that slot), then the old value
    /// goes back and the parts are pushed.
    fn keep_old_and_push(
        &mut self,
        place: &hir::Expr,
        rest: &[Part],
        old: Operand,
        pin: Option<Pinned>,
        ty: TyId,
    ) -> Operand {
        let values = self.eval_parts(rest);
        if self.dead() {
            return unit();
        }
        // What putting the old value back and pushing the parts write: the target variable, or
        // the memory of the object the target field lies in.
        let restore = match &place.kind {
            hir::ExprKind::Local(id, _) => Later {
                locals: true,
                only: Some(*id),
                memory: false,
                converts: false,
            },
            _ => Later {
                locals: false,
                only: None,
                memory: true,
                converts: false,
            },
        };
        let values: Vec<_> = rest
            .iter()
            .zip(values)
            .map(|(p, v)| match (p, v) {
                (Part::Str(e), Some(v)) if self.may_be_target_slot(e, place) => {
                    Some(self.hold(v, e.ty, restore))
                }
                (_, v) => v,
            })
            .collect();
        let old = self.take_owned(old);
        if let hir::ExprKind::Local(id, _) = &place.kind {
            let p = self.place_expr(place);
            self.drop_old(*id, &old);
            self.store(p.clone(), old);
            self.mark_init(*id);
            let bp = self.addr(p);
            for (part, v) in rest.iter().zip(values) {
                self.push_onto(&bp, part, v);
            }
            return unit();
        }
        // Formed again: the text may have replaced objects along the path. When it replaced
        // the object the target lies in, the old value is dropped and the text goes nowhere.
        let p = self.place_after(pin.as_ref(), place, &mut VecDeque::new());
        let o = old.clone();
        let write = |this: &mut Self, p: Place| {
            let prev = this.copy_to_temp(Operand::Copy(p.clone()), STR);
            this.store(p.clone(), old);
            this.drop_glue(Place::local(prev), ty);
            let bp = this.addr(p);
            for (part, v) in rest.iter().zip(values) {
                this.push_onto(&bp, part, v);
            }
        };
        let skip = |this: &mut Self| {
            let scratch = Place::local(this.copy_to_temp(o, STR));
            this.drop_glue(scratch, ty);
        };
        self.write_pinned(pin, p, write, skip);
        unit()
    }

    /// May the value of the string part `e`, read where it is, be the slot of `target`, which
    /// putting the old value back and the pushes change? A variable target holds only its own
    /// reads (the hold sees which local it is). For a field or a module-level `let`: a field of
    /// another name, a variable that is not a reference to a slot elsewhere and a literal are
    /// not; anything else may be (holding a call's result, a temporary of its own, costs
    /// nothing).
    fn may_be_target_slot(&self, e: &hir::Expr, target: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match (&e.kind, &target.kind) {
            (_, K::Local(..)) => true,
            (
                K::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                },
                _,
            ) if args.len() == 1 => self.may_be_target_slot(&args[0], target),
            (K::Lit(_), _) => false,
            (K::Local(id, _), _) => self.info[id.0 as usize].indirect,
            (K::Field { index, .. }, K::Field { index: t, .. }) => index == t,
            (K::Field { .. }, K::Global(_)) | (K::Global(_), K::Field { .. }) => false,
            (K::Global(d), K::Global(t)) => d == t,
            _ => true,
        }
    }

    /// Append an evaluated part to the target string at `bp`: static text with
    /// [`push_text_onto`](Self::push_text_onto) (inline when it can be), anything else as a
    /// builder's part.
    fn push_onto(&mut self, bp: &Operand, part: &Part, v: Option<Operand>) {
        match part {
            Part::Text(s) => self.push_text_onto(bp, s),
            _ => self.push_part(bp, part, v),
        }
    }

    /// Evaluate `parts` in order, appending each to the target string at `bp`
    /// ([`push_onto`](Self::push_onto) for static text).
    fn push_parts_onto(&mut self, bp: &Operand, parts: &[Part]) {
        for p in parts {
            match p {
                Part::Text(s) => self.push_text_onto(bp, s),
                _ => self.push_parts(bp, std::slice::from_ref(p)),
            }
        }
    }

    /// std's `strAppend(&p, text)` (std/lang/hooks/str_core.velt).
    fn append_to(&mut self, p: Place, text: Operand) {
        let pa = self.addr(p);
        hooks::str_append(self, ty::Str::arg(pa), ty::Str::arg(text)).emit(self);
    }
}

/// What evaluating the parts of an appended text may do.
fn later_parts(rest: &[Part]) -> Later {
    rest.iter()
        .map(|p| match p {
            Part::Text(_) => Later::default(),
            Part::Str(e) | Part::Format(e, _) => Later::of(e),
        })
        .fold(Later::default(), Later::or)
}

/// Is `read` (a string read, possibly shared) the same variable or field path as `place`?
pub(super) fn same_place(read: &hir::Expr, place: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match (&read.kind, &place.kind) {
        (
            K::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            },
            _,
        ) if args.len() == 1 => same_place(&args[0], place),
        (K::Local(a, _), K::Local(b, _)) => a == b,
        (K::Global(a), K::Global(b)) => a == b,
        (
            K::Field {
                base: rb,
                index: ri,
                ..
            },
            K::Field {
                base: pb,
                index: pi,
                ..
            },
        ) => ri == pi && same_place(rb, pb),
        // The same element: the same array at the same variable or constant index.
        (
            K::Index {
                base: rb,
                index: ri,
                ..
            },
            K::Index {
                base: pb,
                index: pi,
                ..
            },
        ) => {
            let same_index = match (&ri.kind, &pi.kind) {
                (K::Local(a, _), K::Local(b, _)) => a == b,
                (K::Lit(a), K::Lit(b)) => a == b,
                _ => false,
            };
            same_index && same_place(rb, pb)
        }
        _ => false,
    }
}

/// Can evaluating `e` neither read nor change the target? Conservative: plain reads, operators
/// and string formatting, plus direct calls when the target is a local no callee can reach.
fn leaves_alone(e: &hir::Expr, t: &Target, is_fn: &dyn Fn(TyId) -> bool) -> bool {
    use hir::ExprKind as K;
    let all = |es: &[hir::Expr]| es.iter().all(|e| leaves_alone(e, t, is_fn));
    let alone = |e: &hir::Expr| leaves_alone(e, t, is_fn);
    match &e.kind {
        K::Lit(_) => true,
        K::Local(id, _) => !is_local(t.place, *id),
        K::Field { base, index, .. } => {
            let same_field = matches!(&t.place.kind, K::Field { index: i, .. } if i == index);
            !same_field && alone(base)
        }
        // An element of the target's array may be the target itself (`xs[0] += xs[i]`). A guard:
        // an `Index` part is never infallible, so it is never appended part by part, and a
        // single `xs[i]` part is shared before `strAppend`, which copies it.
        K::Index { base, index, .. } => !t.element && alone(base) && alone(index),
        K::Unary { expr, .. } | K::Cast(expr) | K::Upcast(expr) => alone(expr),
        K::Binary { lhs, rhs, .. } => alone(lhs) && alone(rhs),
        K::If { cond, then, els } => alone(cond) && alone(then) && alone(els),
        // A value bound to a name of its own first (`s += t[i]`, velt_sema str_index.rs).
        K::Block(b) => {
            let binds = |s: &hir::Stmt| match &s.kind {
                hir::StmtKind::Let { local, init } => {
                    !is_local(t.place, *local) && init.as_ref().is_none_or(alone)
                }
                _ => false,
            };
            b.stmts.iter().all(binds) && b.value.as_deref().is_some_and(alone)
        }
        K::Call {
            callee:
                Callee::Intrinsic(
                    Intrinsic::ToString
                    | Intrinsic::TemplateToString
                    | Intrinsic::ConcatToString
                    | Intrinsic::StrConcat
                    | Intrinsic::Share,
                ),
            args,
        } => all(args),
        // A closure passed along may capture the target without boxing it.
        K::Call {
            callee: Callee::Def(..),
            args,
        } => t.calls_ok && all(args) && !args.iter().any(|a| is_fn(a.ty)),
        _ => false,
    }
}

/// Can evaluating `part` throw or leave the function (so that a text appended part by part
/// would be left half-appended)? Conservative: only plain reads, formatting and arithmetic
/// that cannot divide by zero are known not to.
fn may_fail(part: &Part) -> bool {
    match part {
        Part::Text(_) => false,
        Part::Str(e) | Part::Format(e, _) => !infallible(e),
    }
}

fn infallible(e: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match &e.kind {
        K::Lit(_) | K::Local(..) => true,
        K::Field { base, .. } => infallible(base),
        K::Unary { expr, .. } | K::Upcast(expr) => infallible(expr),
        K::Binary { op, lhs, rhs } => {
            !matches!(op, hir::BinOp::Div | hir::BinOp::Rem) && infallible(lhs) && infallible(rhs)
        }
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::ToString | Intrinsic::Share),
            args,
        } => args.iter().all(infallible),
        _ => false,
    }
}

/// A variable or a module-level `let` (`slot`), or a path of fields rooted at one.
fn is_field_path(e: &hir::Expr, slot: &dyn Fn(hir::DefId) -> bool) -> bool {
    match &e.kind {
        hir::ExprKind::Local(..) => true,
        hir::ExprKind::Global(d) => slot(*d),
        hir::ExprKind::Field { base, .. } => is_field_path(base, slot),
        _ => false,
    }
}

/// Is `place` the local `id`?
fn is_local(place: &hir::Expr, id: LocalId) -> bool {
    matches!(place.kind, hir::ExprKind::Local(l, _) if l == id)
}

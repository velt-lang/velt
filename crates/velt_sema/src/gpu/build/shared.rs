//! Whole numbers that several runs add to at once: `counts[k] += 1` for any `k`. Where everything a
//! marked function, and those it calls, does with an array is one kind of update, nobody can tell in
//! which order the runs did it, so the array is one of atomic numbers there ([`super::own`] asks).
//! With `atomicAdd` a run may have the number before, too ([`super::taken`]).

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Span};

use super::own::{Access, Own};
use super::Builder;
use crate::gpu::ir::{visit_stmts, BinOp, Buffer, Expr, Lit, Place, Stmt, StmtKind, Ty, Visit};
use crate::hir::{self, ExprKind as H};

/// Updates whose order nobody can tell from what they leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    /// `+=` and `-=`.
    Add,
    Or,
    And,
    Xor,
}

impl Group {
    fn of(op: BinOp) -> Option<Self> {
        match op {
            BinOp::Add | BinOp::Sub => Some(Group::Add),
            BinOp::BitOr => Some(Group::Or),
            BinOp::BitAnd => Some(Group::And),
            BinOp::BitXor => Some(Group::Xor),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Group::Add => "+=",
            Group::Or => "|=",
            Group::And => "&=",
            Group::Xor => "^=",
        }
    }
}

/// What is done with an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Does {
    Read,
    Write,
    /// `xs[k] += v`, a statement of its own.
    Update(Group),
    /// `atomicAdd(xs, k, by)`; is `by` written out as 1?
    Take {
        one: bool,
    },
}

impl Does {
    /// What it leaves in the array.
    fn change(self) -> Self {
        match self {
            Does::Take { .. } => Does::Update(Group::Add),
            does => does,
        }
    }
}

/// Everything that is done with one buffer.
#[derive(Clone, Debug)]
pub(super) struct Uses {
    first: (Does, Span),
    /// One that does something else than the first.
    other: Option<(Does, Span)>,
    /// The run's own elements, while every use is of these.
    by: Option<Own>,
    /// The first `atomicAdd`: the array has to be an atomic one.
    pub takes: Option<Span>,
}

pub(super) type AllUses = FxHashMap<u32, Uses>;

/// Notes the use `a`, of one of the run's own `by` elements.
pub(super) fn note(uses: &mut AllUses, a: &Access, by: Option<Own>) {
    let u = uses.entry(a.buffer.param).or_insert(Uses {
        first: (a.does, a.span),
        other: None,
        by,
        takes: None,
    });
    if matches!(a.does, Does::Take { .. }) {
        u.takes = u.takes.or(Some(a.span));
    }
    u.by = u.by.filter(|b| by == Some(*b));
    if u.first.0.change() != a.does.change() {
        u.other = u.other.or(Some((a.does, a.span)));
    }
}

impl Uses {
    /// Several runs may do it with one element, and in any order.
    fn is_shared(&self) -> bool {
        let updated = matches!(self.first.0.change(), Does::Update(_));
        (self.by.is_none() || self.takes.is_some()) && self.other.is_none() && updated
    }

    /// A use that isn't of `group`.
    pub(super) fn beside(&self, group: Group) -> Option<(Does, Span)> {
        let mut all = [Some(self.first), self.other].into_iter().flatten();
        all.find(|(d, _)| d.change() != Does::Update(group))
    }

    fn updated(&self) -> bool {
        let all = [Some(self.first), self.other];
        (all.iter().flatten()).any(|(d, _)| matches!(d.change(), Does::Update(_)))
    }
}

/// Does it write to a buffer?
struct Writes<'p>(&'p [crate::gpu::ir::Func], bool);

impl Visit for Writes<'_> {
    fn expr(&mut self, e: &Expr) {
        self.1 |= match e {
            Expr::Call(f, _) => self.0[f.0].writes,
            Expr::AtomicAdd(..) => true,
            _ => false,
        };
    }

    fn stmt(&mut self, s: &Stmt) {
        self.1 |= matches!(
            &s.kind,
            StmtKind::Assign(Place::Elem(..), ..) | StmtKind::Call(..)
        );
    }
}

/// Is `place = value` what sema makes of `place op= …` (body/expr/int32.rs)? Then `value` stands where
/// all of it does, and not behind the `=`.
pub(super) fn is_made_update(place: &hir::Expr, value: &hir::Expr) -> bool {
    matches!(place.kind, H::Index { .. }) && value.span.lo <= place.span.lo
}

/// `value` as an update of `place` by a bit operator: `x & -5`, or for a `u32` as
/// JavaScript calculates it, `u32(i32(x) & -5)`.
pub(super) fn update_of(place: &Place, value: &Expr) -> Option<(BinOp, Expr)> {
    let old = place.read();
    let (signed, e) = match value {
        Expr::Convert(Ty::U32, e) => (true, &**e),
        e => (false, e),
    };
    let Expr::Binary(op, a, b) = e else {
        return None;
    };
    let same = match (&**a, signed) {
        (Expr::Convert(Ty::I32, a), true) => **a == old,
        (a, false) => *a == old,
        _ => false,
    };
    let bits = matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor);
    if !same || !bits {
        return None;
    }
    let by = match (&**b, signed) {
        (Expr::Lit(Lit::I32(n)), true) => Expr::Lit(Lit::U32(*n as u32)),
        (b, true) => Expr::Convert(Ty::U32, Box::new(b.clone())),
        (b, false) => b.clone(),
    };
    Some((*op, by))
}

impl Builder<'_, '_> {
    /// Does `place` hold the same before and after the statements made since `at`? An index that
    /// doesn't has been kept.
    pub(super) fn unwritten(&self, place: &Place, at: usize) -> bool {
        let mut w = Writes(&self.program.funcs, false);
        visit_stmts(&self.f.out[at..], &mut w);
        matches!(place, Place::Elem(..)) && !w.1
    }

    /// The write noted as `access` is `place op= value`.
    pub(super) fn touch_update(&mut self, access: usize, op: BinOp) {
        if let (Some(g), Some(a)) = (Group::of(op), self.f.touched.accesses.get_mut(access)) {
            a.does = Does::Update(g);
        }
    }

    /// The write noted as `access` and the read behind it, of the same element, are one update.
    pub(super) fn touch_made_update(&mut self, access: usize, op: BinOp) {
        let accesses = &mut self.f.touched.accesses;
        let buffer = accesses.get(access).map(|a| a.buffer);
        let read = accesses.get(access + 1);
        if read.is_some_and(|r| r.does == Does::Read && Some(r.buffer) == buffer) {
            accesses.remove(access + 1);
            self.touch_update(access, op);
        }
    }

    /// Does `b` hold whole numbers?
    pub(super) fn whole_buffer(&self, b: Buffer) -> bool {
        self.program
            .buffers
            .get(&b)
            .is_some_and(|t: &Ty| t.is_int())
    }

    /// Makes the buffers of the marked function `root` that runs share atomic; gives their
    /// parameters.
    pub(super) fn share(&mut self, root: hir::DefId, uses: &AllUses) -> Vec<u32> {
        let mut shared: Vec<u32> = (uses.iter())
            .filter(|(_, u)| u.is_shared())
            .map(|(param, _)| *param)
            .collect();
        shared.retain(|param| {
            let b = Buffer {
                root,
                param: *param,
            };
            let whole = self.whole_buffer(b);
            if whole {
                self.program.atomic.insert(b);
            }
            whole
        });
        shared
    }

    /// `d`, an error for the use `a` of `array` at an element that isn't the run's own, with what an array the
    /// runs add to needs; `d` itself as an `Err` when that doesn't help.
    pub(super) fn why_not_shared(
        &self,
        d: Diagnostic,
        a: &Access,
        array: &str,
        uses: Option<&Uses>,
    ) -> Result<Diagnostic, Diagnostic> {
        let Some(uses) = uses else { return Err(d) };
        let whole = self.whole_buffer(a.buffer);
        match a.does.change() {
            Does::Update(g) if whole => {
                let op = g.text();
                let Some((does, span)) = uses.beside(g) else {
                    return Err(d);
                };
                let what = match does {
                    Does::Read => "read here".into(),
                    Does::Write => "written here".into(),
                    Does::Update(g) => format!("`{}` here", g.text()),
                    Does::Take { .. } => "`atomicAdd` here".into(),
                };
                Ok(d.with_label(span, what).with_note(format!("turns may do `{array}[k] {op} …` at once for any `k` when the loop does nothing else with `{array}`: a read, another operator or a plain `=` would show which came first")))
            }
            Does::Update(Group::Add) => Ok(d.with_note(format!("turns can add to one element at once only in whole numbers, since the sum of `f32`s depends on their order: make `{array}` an `i32[]` and add `(x * 1024.0) as i32`"))),
            Does::Read if whole && uses.updated() => Ok(d.with_note(format!("turns may add to `{array}` at once, but what is in it before the last one is done depends on their order: read it after the loop, where the function is called{}", self.or_take(a.buffer)))),
            _ => Err(d),
        }
    }
}

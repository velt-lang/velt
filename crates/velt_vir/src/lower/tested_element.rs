//! `if (xs[i])`, `xs[i] || d`, `xs[i]?.f`: sema writes the test that the element is there out before
//! the read of it (velt_sema `past_end.rs`):
//!
//! ```text
//! i >= 0 && i < xs.length && <xs[i] is truthy>
//! i >= 0 && i < xs.length ? xs[i].f : undefined
//! ```
//!
//! The read needs no bounds check of its own, whose answer the test gave, when it is the first
//! thing evaluated after it, of the same array and index. An index of an integer type is tested
//! with one unsigned compare, as a read's check is.

use velt_sema::hir::{self, Callee, ExprKind as K, Intrinsic, LogicOp, TyKind};

use super::append::same_place;
use super::FnLower;
use crate::vir::{BinOp, Operand, Rvalue, Ty};

/// std's `xs[i]` with a float `i` (std/lang/hooks/number.velt): the one that stops for what is no
/// index, and the one that gives a position no array has. A whole number from 0 up stays itself.
const FLOAT_INDEX: [&str; 2] = [
    velt_common::std_hook!(float_index),
    velt_common::std_hook!(float_position),
];

/// The test `i < xs.length`, after `i >= 0` where the index may be negative.
struct Bounds<'e> {
    index: &'e hir::Expr,
    /// `xs.length`, and `xs`.
    len: &'e hir::Expr,
    array: &'e hir::Expr,
}

impl FnLower<'_, '_> {
    /// The value of the condition `cond` before `then`, which is evaluated only where it holds.
    /// Notes the element read that `then` starts with when `cond` tested it
    /// ([`element_is_there`](Self::element_is_there)); [`after_condition`](Self::after_condition)
    /// follows once `then` is lowered.
    pub(super) fn condition_before(&mut self, cond: &hir::Expr, then: &hir::Expr) -> Operand {
        let Some((b, read)) = self.tested_read(cond, then) else {
            return self.expr(cond);
        };
        let ity = self.vty(b.index.ty);
        let c = if ity.is_int() {
            // One compare: a negative index is past every length as a `u64`.
            let i = self.expr(b.index);
            let i = self.cast_to(i, ity, Ty::U64);
            let len = self.expr(b.len);
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i, len))
        } else {
            self.expr(cond)
        };
        self.element_there = Some(address(read));
        c
    }

    /// What a condition told of the code after it holds no longer.
    pub(super) fn after_condition(&mut self) {
        self.element_there = None;
    }

    /// Did the condition right before the read being lowered, whose index is the expression
    /// `index`, find its element there?
    pub(super) fn element_is_there(&mut self, index: &hir::Expr) -> bool {
        self.element_there
            .take_if(|a| *a == address(index))
            .is_some()
    }

    /// Does reading the path `e` twice in a row give the same array, with no code of the program's
    /// run by it: no proxy's trap, and no view, which reads the array it is of?
    fn reads_alike(&mut self, e: &hir::Expr) -> bool {
        let t = self.sub(e.ty);
        if matches!(self.cx.kind(t), TyKind::Array(_)) && self.cx.array_view(t) {
            return false;
        }
        match &e.kind {
            K::Local(..) => true,
            // Not a constant, which is evaluated at each use.
            K::Global(d) => self.slot_of(*d).is_some(),
            K::Field { base, index, .. } => {
                let t = self.sub(base.ty);
                let object = match self.cx.kind(t) {
                    TyKind::Shared(inner) => inner,
                    _ => t,
                };
                matches!(self.cx.kind(object), TyKind::Adt(..))
                    && !self.cx.trapped_field(t, *index)
                    && self.reads_alike(base)
            }
            K::Index { base, .. } => self.reads_alike(base),
            _ => false,
        }
    }
}

/// Which expression `e` is, for as long as it is lowered.
fn address(e: &hir::Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

impl FnLower<'_, '_> {
    /// The bounds test `cond` is, and the index of the element read that `then` starts with, when
    /// it is the read of the element tested.
    fn tested_read<'e>(
        &mut self,
        cond: &'e hir::Expr,
        then: &'e hir::Expr,
    ) -> Option<(Bounds<'e>, &'e hir::Expr)> {
        let b = self.bounds(cond)?;
        let K::Index { base, index, .. } = &first_read(then)?.kind else {
            return None;
        };
        let same = same_place(base, b.array)
            && self.same_index(index, b.index)
            && self.reads_alike(b.array);
        same.then_some((b, &**index))
    }

    /// `i >= 0 && i < xs.length`, or `i < xs.length` of an index written out or unsigned.
    fn bounds<'e>(&mut self, cond: &'e hir::Expr) -> Option<Bounds<'e>> {
        if let K::Logical {
            op: LogicOp::And,
            lhs,
            rhs,
        } = &cond.kind
        {
            let b = self.below(rhs)?;
            let K::Binary {
                op: hir::BinOp::GtEq,
                lhs: i,
                rhs: zero,
            } = &lhs.kind
            else {
                return None;
            };
            return (self.same_index(i, b.index) && self.is_zero(zero)).then_some(b);
        }
        let b = self.below(cond)?;
        let t = self.vty(b.index.ty);
        let written = matches!(b.index.kind, K::Lit(hir::Lit::Int(_)));
        (written || t.is_int() && !t.is_signed()).then_some(b)
    }

    /// `i < xs.length`.
    fn below<'e>(&mut self, e: &'e hir::Expr) -> Option<Bounds<'e>> {
        let K::Binary {
            op: hir::BinOp::Lt,
            lhs,
            rhs,
        } = &e.kind
        else {
            return None;
        };
        let len = self.uncast(rhs);
        let K::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayLen),
            args,
        } = &len.kind
        else {
            return None;
        };
        let array = args.first()?;
        Some(Bounds {
            index: self.uncast(lhs),
            len,
            array,
        })
    }

    /// `e` without the conversions around it that keep what an index of an array can be: of an
    /// integer to 64 bits or to an `f64`, and std's of a float that is an index. (One to fewer
    /// bits, or of any float, may give another.)
    fn uncast<'e>(&mut self, e: &'e hir::Expr) -> &'e hir::Expr {
        let inner = match &e.kind {
            K::Cast(inner) => inner,
            K::Call {
                callee: Callee::Def(d, _),
                args,
            } if args.len() == 1 && self.is_float_index(*d) => return self.uncast(&args[0]),
            _ => return e,
        };
        let wide = matches!(self.vty(e.ty), Ty::F64 | Ty::I64 | Ty::U64);
        match wide && self.vty(inner.ty).is_int() {
            true => self.uncast(inner),
            false => e,
        }
    }

    /// Is `d` one of std's conversions of a float to an index?
    fn is_float_index(&self, d: hir::DefId) -> bool {
        matches!(self.cx.hir.def(d), hir::Def::Fn(f) if FLOAT_INDEX.contains(&f.name.as_str()))
    }

    fn is_zero(&mut self, e: &hir::Expr) -> bool {
        match &self.uncast(e).kind {
            K::Lit(hir::Lit::Int(v)) => *v == velt_common::U128::new(0),
            K::Lit(hir::Lit::Float(v)) => *v == 0.0,
            _ => false,
        }
    }

    /// Are `a` and `b` the same variable or the same number written out?
    fn same_index(&mut self, a: &hir::Expr, b: &hir::Expr) -> bool {
        match (&self.uncast(a).kind, &self.uncast(b).kind) {
            (K::Local(a, _), K::Local(b, _)) => a == b,
            (K::Lit(a), K::Lit(b)) => a == b,
            _ => false,
        }
    }
}

/// The element read evaluated first in `e`, before anything that may change an array.
fn first_read(e: &hir::Expr) -> Option<&hir::Expr> {
    match &e.kind {
        K::Index { .. } => Some(e),
        K::Field { base: inner, .. }
        | K::Unary { expr: inner, .. }
        | K::Binary { lhs: inner, .. }
        | K::Logical { lhs: inner, .. }
        | K::Cast(inner)
        | K::WrapSome(inner)
        | K::UnwrapSome(inner, _)
        | K::Match {
            scrutinee: inner, ..
        } => first_read(inner),
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::StrLen | Intrinsic::Truthy | Intrinsic::Share),
            args,
        } => first_read(args.first()?),
        K::Block(b) => match b.stmts.first() {
            Some(hir::Stmt {
                kind: hir::StmtKind::Let { init: Some(i), .. },
                ..
            }) => first_read(i),
            None => first_read(b.value.as_deref()?),
            _ => None,
        },
        _ => None,
    }
}

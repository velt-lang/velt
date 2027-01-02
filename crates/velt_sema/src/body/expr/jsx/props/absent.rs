//! The keys a component's props don't have: an optional prop that only spreads give, whose objects
//! all lack it, as in an object literal (`spread_posts.rs`). The props are made without it, and it is set
//! afterwards where a source has it:
//!
//! ```text
//! <C c={1} {...o} />      const props = { a: <absent>, c: 1 }; if (FieldPresent(o.a)) props.a = o.a;
//! ```

use super::{is_constant, Filled};
use crate::body::expr::spread::{Src, Value};
use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H};

/// A prop that is set afterwards: its field, its value, and when a source has it.
pub(super) type Post = (usize, hir::Expr, hir::Expr);

impl FnCx<'_, '_> {
    /// When field `i` has a key after a spread that gives it where `has` (`None`: always).
    pub(super) fn present_after(
        &mut self,
        filled: &Filled,
        i: usize,
        has: Option<hir::Expr>,
    ) -> Option<hir::Expr> {
        let has = has?;
        if filled.values[i].is_none() {
            return Some(has);
        }
        let before = filled.present[i].clone()?;
        Some(self.one_has(before, has))
    }

    /// `a || b`.
    pub(super) fn one_has(&mut self, a: hir::Expr, b: hir::Expr) -> hir::Expr {
        let span = b.span;
        let one = H::Logical {
            op: hir::LogicOp::Or,
            lhs: Box::new(a),
            rhs: Box::new(b),
        };
        self.mk(one, self.cx.ty.bool_, span)
    }

    /// Takes the props that may have no key out of `values`, where the props' type `d` tells an
    /// absent one from an `undefined`.
    pub(super) fn keys_to_set(
        &mut self,
        d: DefId,
        filled: &mut Filled,
        values: &mut [Option<hir::Expr>],
    ) -> Vec<Post> {
        let Some(a) = self.cx.adt(d) else {
            return vec![];
        };
        let told: Vec<bool> = (a.fields.iter())
            .map(|f| crate::anon::has_presence(&self.cx.ty, a.kind, f))
            .collect();
        (values.iter_mut().zip(&mut filled.present).zip(told))
            .enumerate()
            .filter(|(_, (_, told))| *told)
            .filter_map(|(i, ((v, has), _))| {
                let has = has.take()?;
                Some((i, v.take()?, has))
            })
            .collect()
    }

    /// `posts`, each read into temporaries in its place where something after it in the element is
    /// evaluated, which may change what its source has.
    pub(super) fn held_posts(
        &mut self,
        filled: &mut Filled,
        values: &[Option<hir::Expr>],
        posts: Vec<Post>,
        (key, key_seq): (&hir::Expr, usize),
    ) -> Vec<Post> {
        let given = (values.iter().zip(&filled.seq))
            .filter_map(|(v, s)| Some((v.as_ref()?, (*s)?)))
            .chain(filled.extra.iter().map(|e| (&e.value, e.seq)))
            .chain([(key, key_seq)]);
        let last = (given.filter(|(v, _)| !is_constant(v)).map(|(_, s)| s))
            .chain(
                filled
                    .staged
                    .iter()
                    .filter(|s| !s.1.is_empty())
                    .map(|s| s.0),
            )
            .max();
        (posts.into_iter())
            .map(|(i, v, has)| {
                let seq = filled.seq[i].unwrap_or_default();
                if last.is_none_or(|last| last <= seq) {
                    return (i, v, has);
                }
                let mut stmts = vec![];
                let has = self.moved_temp(has, &mut stmts);
                let v = self.moved_temp(v, &mut stmts);
                filled.staged.push((seq, stmts));
                (i, v, has)
            })
            .collect()
    }

    /// Leaves the fields of `posts` absent in `values`, and gives what sets them afterwards.
    pub(super) fn left_absent(
        &mut self,
        posts: Vec<Post>,
        values: &mut [Option<hir::Expr>],
    ) -> Vec<(u32, Value<'static>)> {
        (posts.into_iter())
            .map(|(i, v, has)| {
                let absent = hir::Intrinsic::FieldAbsent;
                values[i] = Some(self.intrinsic(absent, vec![], v.ty, v.span));
                let src = Src {
                    optional: true,
                    guard: Some(has),
                    ..Src::default()
                };
                (i as u32, Value::Read(v, src))
            })
            .collect()
    }
}

//! A `catch` that the strict rule of `catch_any.rs` gives no `TypeError` takes it all the same
//! where its body checks with one and throws what it threw, or the error itself through a function
//! it makes (`const fail = () => { throw e; }`): TypeScript's reading of the program,
//! in which a check in the `try` always may fail (#6599):
//!
//! ```text
//! let total: number;
//! try { total = data.items.length; } catch (e) { log(e.message); total = 0; }
//! ```
//!
//! What the strict rule asks beyond that is that the code after the `try` is checked against the
//! same facts as before: an assignment to a variable without a value, a closure, a narrowing. With
//! the error taken they are those TypeScript has, which a program it accepts is right with. One it
//! refuses (a variable read that the `catch` leaves without a value) may have compiled while the
//! `catch` was never reached: when a check ends with errors and some `catch` was read as written,
//! the check starts over with the strict rule alone ([`retry`]), so no program is refused for it.
//!
//! A body that asks what its error is (`e instanceof AppError`) is written for any error. Its
//! variable is then `TypeError | AppError` ([`FnCx::takes_tested`]), so that the test and what
//! it narrows check, though only a `TypeError` comes.

use velt_common::Span;
use velt_syntax::ast;

use super::catch_any::{shorthand_uses, wrap, AnyTry};
use crate::body::FnCx;
use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, ThrowSrc};
use crate::hir::{AdtKind, TyId, TyKind};

/// The `catch`es of a check read as written (module docs).
#[derive(Clone, Default)]
pub(crate) struct AsWritten {
    /// The check is the one with the strict rule alone.
    strict: bool,
    /// The bodies of those that took a `TypeError` the strict rule gives them none of.
    taken: Vec<Span>,
}

impl FnCx<'_, '_> {
    /// May the `catch`es of this function be read as written? Not the standard library's, which
    /// states what it catches.
    pub(super) fn reads_as_written(&self) -> bool {
        !self.cx.catches_as_written.strict && !self.cx.scopes[self.module].is_std
    }

    /// The type of a `catch` variable whose body doesn't check with a `TypeError` (`te`) but does
    /// with one of the classes it is tested for too (module docs).
    pub(super) fn takes_tested(
        &mut self,
        srcs: &[ThrowSrc],
        (pat, blk): (Option<&ast::Pattern>, &ast::Block),
        te: TyId,
        calls: (AnyTry, bool),
        span: Span,
    ) -> Option<TyId> {
        if !self.reads_as_written() {
            return None;
        }
        let ast::PatternKind::Ident(name) = &pat?.kind else {
            return None;
        };
        let mut wide = te;
        for class in tested_classes(blk, &name.name) {
            let Some(Item::Def(d)) = self.lookup_type_path(&class) else {
                continue;
            };
            let plain = self.cx.adt(d);
            if !plain.is_some_and(|a| a.kind == AdtKind::Class && a.generics.names.is_empty()) {
                continue;
            }
            let t = self.cx.ty.intern(TyKind::Adt(d, vec![]));
            // `Error`, which a `TypeError` is, needs no member.
            if self.cx.error_outside(Some(t), Some(te)).is_some() {
                wide = self.cx.join_errors(Some(wide), Some(t))?;
            }
        }
        if wide == te || !self.takes_type_error(srcs, pat, blk, wide, calls, span) {
            return None;
        }
        self.note_as_written(blk.span);
        Some(wide)
    }

    /// A `throw e` in a body checked as `t` hands on the check's error alone: a class that `e` is
    /// only tested for adds nothing to what the function throws (`rethrow.rs`).
    pub(super) fn drop_rethrown(&mut self, throws: &mut Vec<ThrowSrc>) {
        throws.retain(|s| match s {
            ThrowSrc::Direct(_, at) if self.rethrow_spans.contains(at) => {
                self.rethrow_types.insert(*at, self.cx.ty.never);
                false
            }
            _ => true,
        });
    }

    /// The `catch` whose body is at `at` is read as written.
    pub(super) fn note_as_written(&mut self, at: Span) {
        self.cx.catches_as_written.taken.push(at);
    }
}

/// Starts a check with the strict rule alone, if `strict`.
pub(crate) fn assume(cx: &mut Ctx, strict: bool) {
    cx.catches_as_written.strict = strict;
}

/// May the strict rule mend an error of `cx`: is one in a function that has a `catch` read as
/// written (the functions around that one included), or does such a `catch` reach its function's
/// callers, by what it throws or as a part of a result that isn't written?
pub(crate) fn may_mend(cx: &Ctx) -> bool {
    if cx.catches_as_written.taken.is_empty() || crate::error_count(cx) == 0 {
        return false;
    }
    let errors: Vec<Span> = (cx.diags.iter())
        .filter(|d| d.is_error())
        .filter_map(|d| d.labels.first().map(|l| l.span))
        .collect();
    let taken = &cx.catches_as_written.taken;
    let inside = |f: Span, at: Span| f.file == at.file && f.lo <= at.lo && at.hi <= f.hi;
    // Of the unit being checked: std's unit has none of these `catch`es.
    cx.unit_defs().into_iter().any(|d| {
        let DefInfo::Fn(f) = &cx.info[d] else {
            return false;
        };
        let throws = (f.throw_srcs.iter())
            .any(|s| matches!(s, ThrowSrc::Direct(_, at) if taken.iter().any(|t| inside(*t, *at))));
        let has = || taken.iter().any(|t| inside(f.span, *t));
        throws || (f.ret_span.is_none() || errors.iter().any(|e| inside(f.span, *e))) && has()
    })
}

/// Is the check that ended in `cx` to start over with the strict rule alone (module docs)?
pub(crate) fn retry(cx: &Ctx, strict: &mut bool) -> bool {
    if *strict || cx.catches_as_written.taken.is_empty() || crate::error_count(cx) == 0 {
        return false;
    }
    *strict = true;
    true
}

/// The classes that `name` is tested for in `blk` (`name instanceof C`), in order.
fn tested_classes(blk: &ast::Block, name: &str) -> Vec<Vec<ast::Ident>> {
    struct Tests<'n>(&'n str, Vec<Vec<ast::Ident>>);
    impl<'a> velt_syntax::visit::Visit<'a> for Tests<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::InstanceOf { expr, ty } = &e.kind {
                let tested = super::object_builtins::strip_parens(expr);
                let ours = matches!(&tested.kind, ast::ExprKind::Ident(i) if i.name == self.0);
                if let (true, ast::TypeExprKind::Named { path, args }) = (ours, &ty.kind) {
                    if args.is_empty() {
                        self.1.push(path.clone());
                    }
                }
            }
        }
    }
    let mut tests = Tests(name, vec![]);
    velt_syntax::visit::walk_expr(&wrap(blk), &mut tests);
    tests.1
}

/// Does the name `name` occur in `blk` (nested functions included)?
pub(super) fn used(blk: &ast::Block, name: &str) -> bool {
    struct Uses<'n>(&'n str, bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Uses<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Ident(i) if i.name == self.0 => self.1 = true,
                // `{ e }`: the visitor skips shorthand properties.
                ast::ExprKind::Object(props) | ast::ExprKind::StructLit { props, .. }
                    if shorthand_uses(props, self.0) > 0 =>
                {
                    self.1 = true
                }
                _ => {}
            }
        }
    }
    let mut u = Uses(name, false);
    velt_syntax::visit::walk_expr(&wrap(blk), &mut u);
    u.1
}

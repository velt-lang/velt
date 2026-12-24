//! `const ps = [f(a), g(b)]; … await Promise.all(ps)` with the array used by nothing else: the
//! join of the array literal itself, `await Promise.all([f(a), g(b)])`, which lowering compiles
//! inline (velt_vir `async_fn/all.rs`: no runtime join, no boxed promise, no array of promises),
//! as the users who write the first shape expect it to cost (#4098).
//!
//! Only where that is Node's behaviour exactly. JavaScript runs each call of the literal up to
//! its first `await` before the next element is evaluated, and the inline join evaluates every
//! element first, then runs the children in array order, each up to where it suspends (an
//! `await` of a settled promise doesn't suspend it there, where Node runs the next call first).
//! The two agree when each child runs to its end in one go and evaluating an element can't
//! observe or change what an earlier child did, and can't throw:
//! - every element is a direct call of an async function with no `await` in its body (nor
//!   `for await` or `await using`: it runs to its end when called), whose arguments are literals
//!   (also negative numbers) and locals (no call, member read or arithmetic, which could read
//!   what a child wrote or throw);
//! - the function has no closure, which could see the locals change or let a child reach them;
//! - the array is used once, by the `await Promise.all(ps)` that starts the next statement
//!   (`const rs = await …`, `await …;`, `return await …`), so its identity never shows and
//!   nothing runs between the two.
//!
//! Then the children start in array order, a rejection rejects the join in array order, and the
//! other children run on, handled, as with the stored array.

use rustc_hash::FxHashMap;
use velt_syntax::ast;
use velt_syntax::visit::{walk_block, Visit};

use crate::ctx::Ctx;
use crate::defs::FnSource;
use crate::hir::{self, Block, Callee, Expr, ExprKind as E, LocalId, Stmt, StmtKind as S};
use crate::visit::{self, VisitMut};

/// Rewrites the stored joins of the body `body` of an async function (`is_async`; module docs).
pub(super) fn inline_stored_joins(cx: &Ctx, is_async: bool, body: &mut Block) {
    if !is_async {
        return;
    }
    let mut uses: FxHashMap<LocalId, u32> = FxHashMap::default();
    let mut closure = false;
    visit::exprs_mut(body, &mut |e| match &e.kind {
        E::Local(l, _) => *uses.entry(*l).or_default() += 1,
        E::Closure(_) => closure = true,
        _ => {}
    });
    if closure {
        return;
    }
    let mut pass = Pass { cx, uses: &uses };
    pass.block(body);
    visit::block(body, &mut pass);
}

struct Pass<'a, 'c> {
    cx: &'a Ctx<'c>,
    uses: &'a FxHashMap<LocalId, u32>,
}

impl Pass<'_, '_> {
    /// Each pair of statements of `b` that is a stored join, as the join of the literal.
    fn block(&mut self, b: &mut Block) {
        let mut i = 0;
        while i + 1 < b.stmts.len() {
            if self.joins(&b.stmts[i], &b.stmts[i + 1]) {
                let first = b.stmts.remove(i);
                let S::Let {
                    init: Some(lit), ..
                } = first.kind
                else {
                    unreachable!("ICE: a stored join's first statement is its `let`")
                };
                if let Some(arg) = awaited_arg(&mut b.stmts[i]) {
                    *arg = lit;
                }
            }
            i += 1;
        }
    }

    /// Is `first` `const ps = [calls…]` and `next` `… await Promise.all(ps)`, with `ps` used
    /// once (module docs)?
    fn joins(&self, first: &Stmt, next: &Stmt) -> bool {
        let S::Let {
            local,
            init: Some(lit),
        } = &first.kind
        else {
            return false;
        };
        let E::ArrayLit(es) = &lit.kind else {
            return false;
        };
        if es.is_empty() || self.uses.get(local) != Some(&1) {
            return false;
        }
        let Some(arg) = awaited(next) else {
            return false;
        };
        matches!(&arg.kind, E::Local(l, _) if *l == *local)
            // The join takes a `readonly` array, the same array for lowering.
            && self.cx.ty.array_elem(arg.ty) == self.cx.ty.array_elem(lit.ty)
            && es.iter().all(|e| self.plain_call(e))
    }

    /// A direct call of an async function with literals and locals as its arguments.
    fn plain_call(&self, e: &Expr) -> bool {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return false;
        };
        let info = self.cx.fn_info(*d);
        info.is_async
            && !info.is_async_gen
            && matches!(info.source.get(), Some(FnSource::Decl(f)) if !awaits(&f.body))
            && args.iter().all(plain_arg)
    }
}

impl VisitMut for Pass<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            S::If { then, els, .. } => {
                self.block(then);
                if let Some(b) = els {
                    self.block(b);
                }
            }
            S::While { body, .. } | S::ForOf { body, .. } | S::Block(body) => self.block(body),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((_, b)) = catch {
                    self.block(b);
                }
                if let Some(b) = finally {
                    self.block(b);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Block(b) = &mut e.kind {
            self.block(b);
        }
    }
}

/// A literal (also a negative number), or a local: an argument whose evaluation can't throw or
/// read what a child wrote.
fn plain_arg(a: &Expr) -> bool {
    match &a.kind {
        E::Lit(_) | E::Local(..) => true,
        E::Unary {
            op: hir::UnOp::Neg,
            expr,
        } => matches!(expr.kind, E::Lit(_)),
        _ => false,
    }
}

/// Does body `b` have an `await` (also `for await`, `await using`, whose disposal is awaited at
/// the end of its block, and one in a function it holds)?
fn awaits(b: &ast::Block) -> bool {
    struct Awaits(bool);
    impl<'a> Visit<'a> for Awaits {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::ForOf { is_await: true, .. });
        }
        fn var_decl(&mut self, v: &'a ast::VarDecl) {
            self.0 |= v.kind == ast::VarKind::AwaitUsing;
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            self.0 |= matches!(e.kind, ast::ExprKind::Await(_));
        }
    }
    let mut v = Awaits(false);
    walk_block(b, &mut v);
    v.0
}

/// The argument of the `await Promise.all(x)` that statement `s` starts with.
fn awaited(s: &Stmt) -> Option<&Expr> {
    let e = match &s.kind {
        S::Let { init: Some(e), .. } | S::Expr(e) | S::Return(Some(e)) => e,
        _ => return None,
    };
    let E::Await(inner) = &e.kind else {
        return None;
    };
    match &inner.kind {
        E::Call {
            callee: Callee::Intrinsic(hir::Intrinsic::PromiseAll),
            args,
        } if args.len() == 1 => args.first(),
        _ => None,
    }
}

/// `awaited`, to replace.
fn awaited_arg(s: &mut Stmt) -> Option<&mut Expr> {
    let e = match &mut s.kind {
        S::Let { init: Some(e), .. } | S::Expr(e) | S::Return(Some(e)) => e,
        _ => return None,
    };
    let E::Await(inner) = &mut e.kind else {
        return None;
    };
    match &mut inner.kind {
        E::Call {
            callee: Callee::Intrinsic(hir::Intrinsic::PromiseAll),
            args,
        } if args.len() == 1 => args.first_mut(),
        _ => None,
    }
}

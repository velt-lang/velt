//! `for (kind k in r) body` over an open record (`Record<string, V>`; a record that may be a
//! nothing is `for_in_nullable`'s, which comes back here for the record), written as
//!
//! ```text
//! {
//!   const <forinr#N> = r;     // when `r` is no variable, or the body (or a call) may assign it
//!   // a body that runs no code of the program and deletes nothing (`for_in_quiet`):
//!   const <forinw#N> = <forinr#N>.[RECORD_KEY_WALK]();
//!   if (!<forinw#N>.live) <forinw#N>.keys = <forinr#N>.[RECORD_KEY_NAMES]();
//!   label: while (<forinr#N>.[RECORD_KEY_STEP](<forinw#N>)) {
//!     kind k = <forinr#N>.[RECORD_KEY_AT](<forinw#N>);
//!     { body }
//!   }
//!   // any other body, when the record is held: the parser's loop over the held record
//!   label: for (kind k of Object.keys(<forinr#N>)) body
//! }
//! ```
//!
//! (`r` itself where it is not held; a body that is not quiet over a record not held is the
//! parser's loop as written.)
//!
//! The walk (std/prelude/record_walk.velt) goes over a plain record live, up to the entries it
//! had when the loop started, with no array of its keys and no key copied or hashed again; a view
//! or a record with array-index keys, over a list of its keys, each tested for presence when
//! reached. The loop over `Object.keys` tests each key for presence too
//! (`object_keys::for_in_presence_test`): JavaScript visits a key deleted and added again before
//! it is reached, which a live walk would miss. Either way a key the body adds is not visited,
//! and assigning the variable or property in the body, or in a function it calls, changes
//! nothing. Any other `for...in` (an `any`, a closed key type, a proxy, a pattern) is the
//! parser's loop over `Object.keys(o)`.

use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::expr::object_keys::reevaluable;
use super::for_in_quiet::may_rebind;
use super::{FnCx, Want};
use crate::hir::{self, StmtKind as S};

impl FnCx<'_, '_> {
    /// The loop above for `for (kind k in iter) body` (`iter` the parser's `Object.keys(o)`) of
    /// an open record; `false` (nothing written) for any other loop.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn for_in_record(
        &mut self,
        kind: ast::VarKind,
        pattern: &ast::Pattern,
        iter: &ast::Expr,
        body: &ast::Block,
        label: Option<&ast::Ident>,
        span: velt_common::Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let E::Call { callee, args, .. } = &iter.kind else {
            return false;
        };
        let (E::Member { prop, .. }, [obj]) = (&callee.kind, args.as_slice()) else {
            return false;
        };
        if callee.span.lo != callee.span.hi || prop.name != "keys" {
            return false;
        }
        let ast::PatternKind::Ident(key) = &pattern.kind else {
            return false;
        };
        // The loop written below for a body that is not quiet, over the record held already.
        if matches!(&obj.kind, E::Ident(id) if id.name.starts_with("<forinr#")) {
            return false;
        }
        let Some(t) = self.trial_type(obj) else {
            return false;
        };
        match self.record_args(t) {
            Some((k, _)) if k == self.cx.ty.str_ => {}
            _ => return false,
        }
        let live = self.for_in_body_quiet(&key.name, obj, body);
        // The record the loop started on: its variable read again, unless the body may bind it to
        // another record, or the walk would read a property (which may be a getter) at each
        // step. Held by a counted reference, which the body's keyed reads and writes pay for, so
        // a body that is not quiet keeps the parser's loop as written when it can: over a variable
        // that nothing the body calls can assign. A property path is held for such a body, which
        // may assign the property or run code that does.
        let variable = match &obj.kind {
            E::Ident(id) => Some(id.name.as_str()),
            _ => None,
        };
        let hold = !reevaluable(obj)
            || may_rebind(body, obj)
            || match variable {
                None => true,
                Some(name) => !live && self.assigned_by_calls(name),
            };
        if !live && !hold {
            return false;
        }
        let n = self.f.locals.len();
        let syn = Synth::new(span, n);
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let rec = match hold {
            true => {
                let h = self.expr(obj, None, Want::Borrow);
                let init = self.share_if_place(h);
                self.hidden_local(syn.ident(&held_name(n)), init, false, &mut stmts);
                syn.name(&held_name(n))
            }
            false => obj.clone(),
        };
        let mut lp = match live {
            true => self.record_walk(kind, pattern, body, &syn, rec, n, &mut stmts),
            false => {
                // The parser's loop over the held record's keys (`for_in_presence_test`).
                let mut iter = iter.clone();
                if let E::Call { args, .. } = &mut iter.kind {
                    args[0] = rec;
                }
                syn.stmt(ast::StmtKind::ForOf {
                    kind,
                    pattern: pattern.clone(),
                    iter,
                    body: body.clone(),
                    is_await: false,
                })
            }
        };
        if let Some(label) = label {
            lp = syn.stmt(ast::StmtKind::Labeled {
                label: label.clone(),
                body: Box::new(lp),
            });
        }
        self.stmt(&lp, &mut stmts);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
        true
    }

    /// May a call assign variable `name`: a module variable (or an import of one), which any
    /// function may assign, or a local some closure assigns (by name, `Frame::closure_assigned`,
    /// in the function declaring it)?
    fn assigned_by_calls(&self, name: &str) -> bool {
        std::iter::once(&self.f)
            .chain(self.outer.iter().rev())
            .find(|f| super::locals::frame_lookup(f, name).is_some())
            .is_none_or(|f| f.closure_assigned.contains_key(name))
    }

    /// The live walk of the header over the record held in `rec`.
    #[allow(clippy::too_many_arguments)]
    fn record_walk(
        &mut self,
        kind: ast::VarKind,
        pattern: &ast::Pattern,
        body: &ast::Block,
        syn: &Synth,
        rec: ast::Expr,
        n: usize,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Stmt {
        let walk = format!("<forinw#{n}>");
        let hook = |name: &str, args: Vec<ast::Expr>| syn.method(rec.clone(), name, args);
        let start = hook(velt_common::std_key!(record_key_walk), vec![]);
        let start = self.expr(&start, None, Want::Move);
        self.hidden_local(syn.ident(&walk), start, false, stmts);
        // A walk over a list of the keys gets the list here, in the loop, rather than in the
        // walk's start: a program with no such loop then does not check `[RECORD_KEY_NAMES]`
        // and the sort it calls.
        let names = hook(velt_common::std_key!(record_key_names), vec![]);
        let fill = syn.expr(E::Assign {
            op: None,
            target: Box::new(syn.member(syn.name(&walk), "keys")),
            value: Box::new(names),
        });
        let listed = syn.stmt(ast::StmtKind::If {
            cond: syn.expr(E::Unary {
                op: ast::UnaryOp::Not,
                expr: Box::new(syn.member(syn.name(&walk), "live")),
            }),
            then: syn.block(vec![syn.expr_stmt(fill)]),
            els: None,
        });
        self.stmt(&listed, stmts);
        let key = ast::VarDecl {
            kind,
            pattern: pattern.clone(),
            ty: None,
            init: Some(hook(
                velt_common::std_key!(record_key_at),
                vec![syn.name(&walk)],
            )),
            span: pattern.span,
            c_const: false,
            c_global: None,
        };
        let inner = vec![
            syn.stmt(ast::StmtKind::Var(key)),
            syn.stmt(ast::StmtKind::Block(body.clone())),
        ];
        syn.stmt(ast::StmtKind::While {
            cond: hook(
                velt_common::std_key!(record_key_step),
                vec![syn.name(&walk)],
            ),
            body: syn.block(inner),
        })
    }
}

/// The hidden local holding the record of the loop whose first local is `n`.
fn held_name(n: usize) -> String {
    format!("<forinr#{n}>")
}

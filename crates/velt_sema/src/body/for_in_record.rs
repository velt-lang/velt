//! `for (kind k in r) body` over an open record (`Record<string, V>`; a record that may be a
//! nothing is `for_in_nullable`'s, which comes back here for the record): a walk of the record's
//! keys, as std/prelude/record_walk.velt gives them, written as
//!
//! ```text
//! {
//!   const <forinr#N> = r;     // the record the loop started on, whatever the body assigns
//!   const <forinw#N> = <forinr#N>.[RECORD_KEY_WALK](live);
//!   label: while (<forinr#N>.[RECORD_KEY_STEP](<forinw#N>)) {
//!     kind k = <forinr#N>.[RECORD_KEY_AT](<forinw#N>);
//!     { body }
//!   }
//! }
//! ```
//!
//! With `live` (a body that runs no code of the program and deletes nothing, `for_in_quiet`) a
//! plain record is walked live up to the entries it had when the loop started, with no array of
//! its keys and no key copied or hashed again. Otherwise, and for a view or a record with
//! array-index keys, the walk goes over a list of the keys taken at the start, each tested for
//! presence when reached: JavaScript visits a key deleted and added again before it is reached,
//! which a live walk would miss. Either way a key the body adds is not visited. Any other
//! `for...in` (an `any`, a closed key type, a proxy, a pattern) is the parser's loop over
//! `Object.keys(o)` (`object_keys::for_in_presence_test`).

use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::{FnCx, Want};
use crate::hir::{self, StmtKind as S};

impl FnCx<'_, '_> {
    /// The walk above for `for (kind k in iter) body` (`iter` the parser's `Object.keys(o)`) of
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
        let Some(t) = self.trial_type(obj) else {
            return false;
        };
        match self.record_args(t) {
            Some((k, _)) if k == self.cx.ty.str_ => {}
            _ => return false,
        }
        let live = self.for_in_body_quiet(&key.name, obj, body);
        let n = self.f.locals.len();
        let syn = Synth::new(span, n);
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let held = format!("<forinr#{n}>");
        let h = self.expr(obj, None, Want::Borrow);
        let init = self.share_if_place(h);
        self.hidden_local(syn.ident(&held), init, false, &mut stmts);
        let rec = syn.name(&held);
        let walk = format!("<forinw#{n}>");
        let hook = |name: &str, args: Vec<ast::Expr>| syn.method(rec.clone(), name, args);
        let live = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: E::Lit(ast::Lit::Bool(live)),
            span,
        };
        let start = hook(velt_common::std_key!(record_key_walk), vec![live]);
        let start = self.expr(&start, None, Want::Move);
        self.hidden_local(syn.ident(&walk), start, false, &mut stmts);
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
        let mut lp = syn.stmt(ast::StmtKind::While {
            cond: hook(
                velt_common::std_key!(record_key_step),
                vec![syn.name(&walk)],
            ),
            body: syn.block(inner),
        });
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
}

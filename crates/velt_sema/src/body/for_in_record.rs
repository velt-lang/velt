//! `for (kind k in r) body` over an open record (`Record<string, V>`; a record that may be a
//! nothing is `for_in_nullable`'s, which comes back here for the record), written as
//!
//! ```text
//! {
//!   const <forinr#N> = r;     // when `r` is no variable, or the body (or a call) may assign it
//!   // a body that runs no code of the program and deletes nothing (`for_in_quiet`):
//!   let <forinw#N> = <forinr#N>.[RECORD_KEY_WALK]();   // a struct of numbers
//!   const <forink#N> = <forinw#N>.listed ? <forinr#N>.[RECORD_KEY_NAMES]() : null;
//!   label: while (true) {
//!     <forinw#N> = <forinr#N>.[RECORD_KEY_STEP](<forinw#N>, <forink#N>);
//!     if (<forinw#N>.done) break;
//!     kind k = <forinr#N>.[RECORD_KEY_AT](<forinw#N>, <forink#N>);
//!     { body }
//!   }
//!   // any other body
//!   const <forink#N> = <forinr#N>.[RECORD_LOOP_KEYS]();
//!   label: for (kind k of <forink#N>) {
//!     if (!<forinr#N>.[RECORD_HAS](k)) continue;
//!     { body }
//!   }
//! }
//! ```
//!
//! (`r` itself where it is not held.) The list is a local, so that the loop borrows its keys: they
//! may be those of a shaped record's shape, which nothing may write (`recordShapedLoopKeys`).
//!
//! The walk (std/prelude/record_walk.velt) goes over a plain record live, up to the entries it
//! had when the loop started, with no array of its keys and no key copied or hashed again; a view
//! or a record with array-index keys, over a list of its keys, each tested for presence when
//! reached. The loop over the list tests each key for presence too: JavaScript visits a key deleted and added again before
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
        // not where the body isn't quiet but nothing it calls can assign the variable. A property
        // path is held for such a body, which may assign the property or run code that does.
        let hold = !reevaluable(obj)
            || match live {
                true => may_rebind(body, obj) || !matches!(obj.kind, E::Ident(_)),
                false => self.may_change(obj, body),
            };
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
                let list = format!("<forink#{n}>");
                let keys = velt_common::std_key!(record_loop_keys);
                let init = syn.method(rec.clone(), keys, vec![]);
                let init = self.expr(&init, None, Want::Move);
                self.hidden_local(syn.ident(&list), init, false, &mut stmts);
                let has = velt_common::std_key!(record_has);
                // A body that assigns `k` gets a copy: the loop's own name borrows the key.
                let own = kind != ast::VarKind::Const && may_rebind(body, &syn.name(&key.name));
                let entry = match own {
                    true => format!("<forine#{n}>"),
                    false => key.name.clone(),
                };
                let has = syn.method(rec, has, vec![syn.name(&entry)]);
                let gone = syn.stmt(ast::StmtKind::If {
                    cond: Box::new(syn.expr(E::Unary {
                        op: ast::UnaryOp::Not,
                        expr: Box::new(has),
                    })),
                    then: syn.block(vec![syn.stmt(ast::StmtKind::Continue(None))]),
                    els: None,
                });
                let mut inner = vec![gone];
                let (kind, pattern) = match own {
                    true => {
                        inner.push(syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
                            kind,
                            pattern: pattern.clone(),
                            ty: None,
                            init: Some(syn.name(&entry)),
                            span: pattern.span,
                            c_const: false,
                            c_global: None,
                        }))));
                        let name = ast::PatternKind::Ident(syn.ident(&entry));
                        let span = pattern.span;
                        let id = pattern.id;
                        (
                            ast::VarKind::Const,
                            ast::Pattern {
                                id,
                                kind: name,
                                span,
                            },
                        )
                    }
                    false => (kind, pattern.clone()),
                };
                inner.push(syn.stmt(ast::StmtKind::Block(body.clone())));
                syn.stmt(ast::StmtKind::ForOf {
                    kind,
                    pattern: Box::new(pattern),
                    iter: Box::new(syn.name(&list)),
                    body: syn.block(inner),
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

    /// May `body` give the path `obj` another value, itself or by what it calls?
    pub(super) fn may_change(&self, obj: &ast::Expr, body: &ast::Block) -> bool {
        may_rebind(body, obj)
            || match &obj.kind {
                E::Ident(id) => self.assigned_by_calls(&id.name),
                _ => true,
            }
    }

    /// May a call assign variable `name`: a module variable (or an import of one), which any
    /// function may assign, or a local some closure assigns (by name, `Frame::closure_assigned`,
    /// in the function declaring it)?
    pub(crate) fn assigned_by_calls(&self, name: &str) -> bool {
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
        let keys = format!("<forink#{n}>");
        let hook = |name: &str, args: Vec<ast::Expr>| syn.method(rec.clone(), name, args);
        // The walk's place: a struct of numbers, replaced at each step, so the loop allocates
        // nothing for it.
        let start = hook(velt_common::std_key!(record_key_walk), vec![]);
        let start = self.expr(&start, None, Want::Move);
        self.hidden_local(syn.ident(&walk), start, true, stmts);
        // A walk over a list of the keys gets the list here, in the loop, rather than in the
        // walk's start: a program with no such loop then does not check `[RECORD_KEY_NAMES]`
        // and the sort it calls. Any other walk has none.
        let names = hook(velt_common::std_key!(record_key_names), vec![]);
        let list = syn.expr(E::Cond {
            cond: Box::new(syn.member(syn.name(&walk), "listed")),
            then: Box::new(names),
            els: Box::new(syn.expr(E::Lit(ast::Lit::Null))),
        });
        let list = self.expr(&list, None, Want::Move);
        self.hidden_local(syn.ident(&keys), list, false, stmts);
        let step = syn.expr(E::Assign {
            op: None,
            target: Box::new(syn.name(&walk)),
            value: Box::new(hook(
                velt_common::std_key!(record_key_step),
                vec![syn.name(&walk), syn.name(&keys)],
            )),
        });
        let end = syn.stmt(ast::StmtKind::If {
            cond: Box::new(syn.member(syn.name(&walk), "done")),
            then: syn.block(vec![syn.stmt(ast::StmtKind::Break(None))]),
            els: None,
        });
        let key = ast::VarDecl {
            kind,
            pattern: pattern.clone(),
            ty: None,
            init: Some(hook(
                velt_common::std_key!(record_key_at),
                vec![syn.name(&walk), syn.name(&keys)],
            )),
            span: pattern.span,
            c_const: false,
            c_global: None,
        };
        let mut inner = self.record_step(syn, (&walk, &keys), &rec, vec![syn.expr_stmt(step), end]);
        inner.extend([
            syn.stmt(ast::StmtKind::Var(Box::new(key))),
            syn.stmt(ast::StmtKind::Block(body.clone())),
        ]);
        syn.stmt(ast::StmtKind::While {
            cond: Box::new(syn.expr(E::Lit(ast::Lit::Bool(true)))),
            body: syn.block(inner),
        })
    }

    /// The walk's step `plain`; where the traps of a proxy the record `rec` views may throw
    /// (`proxy_record_errors.rs`), a walk over a list of the keys steps by the hook that throws
    /// what they throw:
    ///
    /// ```text
    /// if (w.listed) { w = { ...w, i: step(r, keys, w.i) }; if (w.i == 0) break; } else { plain }
    /// ```
    fn record_step(
        &mut self,
        syn: &Synth,
        (walk, keys): (&str, &str),
        rec: &ast::Expr,
        plain: Vec<ast::Stmt>,
    ) -> Vec<ast::Stmt> {
        let Some(t) = self.trial_type(rec) else {
            return plain;
        };
        let at = || syn.member(syn.name(walk), "i");
        // The program's code reads std's integers as numbers.
        let index = |e: ast::Expr| {
            syn.expr(E::Cast {
                expr: Box::new(e),
                ty: Box::new(syn.named_type("usize")),
            })
        };
        let args = (rec, syn.name(keys), index(at()));
        let Some(step) = self.record_trap_step(t, args, syn.at) else {
            return plain;
        };
        let step = syn.expr(E::Assign {
            op: None,
            target: Box::new(syn.name(walk)),
            value: Box::new(syn.expr(E::Object(vec![
                ast::ObjectProp::Spread(syn.name(walk)),
                ast::ObjectProp::KeyValue(syn.ident("i"), index(step)),
            ]))),
        });
        let end = syn.stmt(ast::StmtKind::If {
            cond: Box::new(syn.binary(ast::BinaryOp::Eq, at(), syn.int(0))),
            then: syn.block(vec![syn.stmt(ast::StmtKind::Break(None))]),
            els: None,
        });
        vec![syn.stmt(ast::StmtKind::If {
            cond: Box::new(syn.member(syn.name(walk), "listed")),
            then: syn.block(vec![syn.expr_stmt(step), end]),
            els: Some(Box::new(syn.stmt(ast::StmtKind::Block(syn.block(plain))))),
        })]
    }
}

/// The hidden local holding the record of the loop whose first local is `n`.
fn held_name(n: usize) -> String {
    format!("<forinr#{n}>")
}

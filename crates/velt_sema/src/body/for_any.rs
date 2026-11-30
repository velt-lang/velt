//! `for...of` over an `any` (#924): the value must hold an array, whose elements the loop visits
//! as `any`s, reading the length before each step as JavaScript's array iterator does:
//!
//! ```text
//! { let <array> = it;  // checked: an array, else a TypeError
//!   for (let <index> = 0; <index> < <array>.length; <index>++) {
//!     kind pattern = <array>[<index>]; body } }
//! ```
//!
//! A `Map`'s or a `Set`'s iterator (`MapIterator`, `SetIterator`), or a helper (`IteratorHelper`,
//! which steps itself and ignores the cursor), is walked live on its own cursor,
//! as a loop over one held in a variable is (`for_map.rs`), so a loop left early leaves the rest:
//!
//! ```text
//!   if (<array> instanceof MapIterator || <array> instanceof SetIterator || … IteratorHelper) {
//!     const <cursor> = <array>[MAP_CURSOR]();
//!     while (<array>[MAP_ADVANCE](<cursor>)) { kind pattern = <array>[MAP_KEY_AT](<cursor>); body }
//!     // and a loop left early closes a helper (`any_iterator_walk`)
//!   } else { the loop above }
//! ```
//!
//! A spread of an `any` takes such an iterator's values in one pass ([`FnCx::any_iterator_values`]).
//! Another value (a string, a `Map`, an iterable object) stops the program with a `TypeError`
//! saying it is not supported through `any` yet, never a loop over the wrong values.

use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::for_iter::ForOfParts;
use super::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, StmtKind as S, UseMode};

impl FnCx<'_, '_> {
    /// `for (kind pattern of it) body` where `it` is an `any`.
    pub(super) fn for_of_any(
        &mut self,
        it: hir::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) {
        let span = p.span;
        let syn = Synth::new(span, self.f.locals.len());
        let (bool_, never) = (self.cx.ty.bool_, self.cx.ty.never);
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let init = self.share_if_place(it);
        let dty = init.ty;
        let array = self.hidden_local(syn.ident(&syn.array), init, false, &mut stmts);
        // Whether it holds an `IteratorHelper` (its module demanded), in a local the AST names.
        let helper = format!("<helper@{}>", span.lo);
        let read = self.mk(H::Local(array, UseMode::Borrow), dty, p.iter_span);
        let helper = match self.helper_test(read, p.iter_span) {
            Some(test) => {
                self.hidden_local(syn.ident(&helper), test, false, &mut stmts);
                Some(helper)
            }
            None => None,
        };
        // Not an array: a `TypeError`.
        let read = self.mk(H::Local(array, UseMode::Borrow), dty, p.iter_span);
        let is_array = self.intrinsic(Intrinsic::AnyIsArray, vec![read], bool_, p.iter_span);
        let msg = self.str_lit(
            "TypeError: `for...of` through `any` iterates arrays; this value is not one, which is not supported yet (#924)",
            p.iter_span,
        );
        let stop = self.intrinsic(Intrinsic::Panic, vec![msg], never, p.iter_span);
        let mut check = vec![];
        check.push(hir::Stmt {
            kind: S::If {
                cond: is_array,
                then: hir::Block {
                    stmts: vec![],
                    value: None,
                    span: p.iter_span,
                },
                els: Some(hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: S::Expr(stop),
                        span: p.iter_span,
                    }],
                    value: None,
                    span: p.iter_span,
                }),
            },
            span: p.iter_span,
        });
        let index = syn.index_name();
        let init = syn.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind: ast::VarKind::Let,
            pattern: syn.ident_pat(&index),
            ty: None,
            init: Some(syn.int(0)),
            span: syn.at,
            c_const: false,
            c_global: None,
        }));
        let length = syn.member(syn.name(&syn.array), "length");
        let cond = syn.binary(ast::BinaryOp::Lt, syn.name(&index), length);
        let update = syn.expr(E::Update {
            op: ast::UpdateOp::Inc,
            prefix: false,
            target: Box::new(syn.name(&index)),
        });
        let element = syn.expr(E::Index {
            object: Box::new(syn.name(&syn.array)),
            index: Box::new(syn.name(&index)),
            optional: false,
            more: Vec::new(),
        });
        let decl = syn.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind: p.kind,
            pattern: p.pattern.clone(),
            ty: None,
            init: Some(element),
            span: p.pattern.span,
            c_const: false,
            c_global: None,
        }));
        let body = ast::Stmt {
            kind: ast::StmtKind::Block(p.body.clone()),
            span: p.body.span,
        };
        let lp = ast::Stmt {
            kind: ast::StmtKind::For {
                init: Some(Box::new(init)),
                cond: Some(cond),
                update: Some(update),
                body: syn.block(vec![decl, body.clone()]),
            },
            span,
        };
        // An iterator walks on its cursor; anything else is checked to be an array first.
        let walk = self.any_iterator_walk(&syn, &p, body, helper.as_deref(), span);
        let test = std_iterator_test(&syn, &syn.array, helper.as_deref());
        let test = self.expr(&test, Some(bool_), super::Want::Move);
        let mut then = vec![];
        self.push_scope_until(span.hi);
        self.stmt(&walk, &mut then);
        self.pop_scope();
        self.push_scope_until(span.hi);
        self.loop_stmt(&lp, p.label, &mut check);
        self.pop_scope();
        let block = |stmts: Vec<hir::Stmt>| hir::Block {
            stmts,
            value: None,
            span,
        };
        stmts.push(hir::Stmt {
            kind: S::If {
                cond: test,
                then: block(then),
                els: Some(block(check)),
            },
            span,
        });
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
    }

    /// The loop over the `Map`'s or `Set`'s iterator (or the helper) in the `any` named
    /// `syn.array`, on its own cursor (the module docs), labelled as the `for...of` is. A loop
    /// left early closes a helper, as JavaScript's `for...of` calls its `return()` (a map's
    /// iterator has none, so it stays where it was):
    ///
    /// ```text
    /// { const <cursor> = a[MAP_CURSOR](); let <open> = true;
    ///   try { while (true) { <open> = false; if (!a[MAP_ADVANCE](<cursor>)) break; <open> = true;
    ///                        kind pattern = a[MAP_KEY_AT](<cursor>); body } }
    ///   finally { if (<open> && <helper>) a[MAP_STEP](false); } }
    /// ```
    ///
    /// `helper` names the local holding `a instanceof IteratorHelper` (`helper_test`).
    /// ```text
    /// ```
    fn any_iterator_walk(
        &mut self,
        syn: &Synth,
        p: &ForOfParts<'_>,
        body: ast::Stmt,
        helper: Option<&str>,
        span: velt_common::Span,
    ) -> ast::Stmt {
        let cursor = format!("<cursor@{}>", span.lo);
        let open = format!("<open@{}>", span.lo);
        let on = |method: &str, args: Vec<ast::Expr>| {
            syn.call(syn.member(syn.name(&syn.array), method), args)
        };
        let local = |kind: ast::VarKind, name: &str, init: ast::Expr| {
            syn.stmt(ast::StmtKind::Var(ast::VarDecl {
                kind,
                pattern: syn.ident_pat(name),
                ty: None,
                init: Some(init),
                span: syn.at,
                c_const: false,
                c_global: None,
            }))
        };
        let flag = |b: bool| syn.expr(E::Lit(ast::Lit::Bool(b)));
        let set_open = |b: bool| {
            syn.expr_stmt(syn.expr(E::Assign {
                op: None,
                target: Box::new(syn.name(&open)),
                value: Box::new(flag(b)),
            }))
        };
        let start = local(
            ast::VarKind::Const,
            &cursor,
            on(velt_common::std_key!(map_cursor), vec![]),
        );
        let opened = local(ast::VarKind::Let, &open, flag(true));
        let decl = syn.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind: p.kind,
            pattern: p.pattern.clone(),
            ty: None,
            init: Some(on(
                velt_common::std_key!(map_key_at),
                vec![syn.name(&cursor)],
            )),
            span: p.pattern.span,
            c_const: false,
            c_global: None,
        }));
        let advance = on(velt_common::std_key!(map_advance), vec![syn.name(&cursor)]);
        let ended = syn.stmt(ast::StmtKind::If {
            cond: syn.expr(E::Unary {
                op: ast::UnaryOp::Not,
                expr: Box::new(advance),
            }),
            then: syn.block(vec![syn.stmt(ast::StmtKind::Break(None))]),
            els: None,
        });
        let mut lp = syn.stmt(ast::StmtKind::While {
            cond: flag(true),
            body: syn.block(vec![set_open(false), ended, set_open(true), decl, body]),
        });
        if let Some(l) = p.label {
            lp = syn.stmt(ast::StmtKind::Labeled {
                label: l.clone(),
                body: Box::new(lp),
            });
        }
        let Some(helper) = helper else {
            // No helper can be held (its module could not be loaded): nothing to close.
            return syn.stmt(ast::StmtKind::Block(syn.block(vec![start, opened, lp])));
        };
        let is_helper = syn.name(helper);
        let close = syn.stmt(ast::StmtKind::If {
            cond: syn.binary(ast::BinaryOp::And, syn.name(&open), is_helper),
            then: syn.block(vec![
                syn.expr_stmt(on(velt_common::std_key!(map_step), vec![flag(false)]))
            ]),
            els: None,
        });
        let guarded = syn.stmt(ast::StmtKind::Try {
            body: syn.block(vec![lp]),
            catch: None,
            finally: Some(syn.block(vec![close])),
        });
        syn.stmt(ast::StmtKind::Block(
            syn.block(vec![start, opened, guarded]),
        ))
    }

    /// The `any` `h`, or the values it has left as an array when it holds a `Map`'s or a `Set`'s
    /// iterator or a helper: `{ const <any@N> = h; <any@N> instanceof MapIterator || …
    /// IteratorHelper ? <any@N>.toArray() : <any@N> }`. A loop or spread through `any` takes
    /// arrays; the iterators these methods returned were arrays before they were iterators.
    pub(super) fn any_iterator_values(&mut self, h: hir::Expr) -> hir::Expr {
        let (ty, span) = (h.ty, h.span);
        let syn = Synth::new(span, self.f.locals.len());
        let name = format!("<any@{}>", self.f.locals.len());
        self.push_scope_until(span.hi);
        let mut lets = vec![];
        let local = self.hidden_local(syn.ident(&name), h, false, &mut lets);
        let read = self.mk(H::Local(local, UseMode::Borrow), ty, span);
        let helper = format!("<helper@{}>", self.f.locals.len());
        let helper = match self.helper_test(read, span) {
            Some(test) => {
                self.hidden_local(syn.ident(&helper), test, false, &mut lets);
                Some(helper)
            }
            None => None,
        };
        let test = std_iterator_test(&syn, &name, helper.as_deref());
        let values = syn.call(syn.member(syn.name(&name), "toArray"), vec![]);
        let pick = syn.expr(E::Cond {
            cond: Box::new(test),
            then: Box::new(values),
            els: Box::new(syn.name(&name)),
        });
        let value = self.expr(&pick, Some(ty), super::Want::Move);
        let value = self.coerce(value, ty);
        self.pop_scope();
        self.with_lets(lets, value)
    }
}

/// `<name> instanceof MapIterator || <name> instanceof SetIterator || <helper>`, `helper` the
/// local holding whether it is an `IteratorHelper` (`helper_test`), when there is one.
fn std_iterator_test(syn: &Synth, name: &str, helper: Option<&str>) -> ast::Expr {
    let is = |class: &str| {
        syn.expr(E::InstanceOf {
            expr: Box::new(syn.name(name)),
            ty: syn.named_type(class),
        })
    };
    let either = syn.binary(ast::BinaryOp::Or, is("MapIterator"), is("SetIterator"));
    match helper {
        Some(h) => syn.binary(ast::BinaryOp::Or, either, syn.name(h)),
        None => either,
    }
}

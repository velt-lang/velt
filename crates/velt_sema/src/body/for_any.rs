//! `for...of` over an `any` (#924): the value must hold an array, whose elements the loop visits
//! as `any`s, reading the length before each step as JavaScript's array iterator does:
//!
//! ```text
//! { let <array> = it;  // checked: an array, else a TypeError
//!   for (let <index> = 0; <index> < <array>.length; <index>++) {
//!     kind pattern = <array>[<index>]; body } }
//! ```
//!
//! A `Map`'s or a `Set`'s iterator (`MapIterator`, `SetIterator`) is walked live on its own cursor,
//! as a loop over one held in a variable is (`for_map.rs`), so a loop left early leaves the rest:
//!
//! ```text
//!   if (<array> instanceof MapIterator || <array> instanceof SetIterator) {
//!     const <cursor> = <array>[MAP_CURSOR]();
//!     while (<array>[MAP_ADVANCE](<cursor>)) { kind pattern = <array>[MAP_KEY_AT](<cursor>); body }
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
        let walk = self.any_iterator_walk(&syn, &p, body, span);
        let test = std_iterator_test(&syn, &syn.array);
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

    /// The loop over the `Map`'s or `Set`'s iterator in the `any` named `syn.array`, on its own
    /// cursor (the module docs), labelled as the `for...of` is.
    fn any_iterator_walk(
        &mut self,
        syn: &Synth,
        p: &ForOfParts<'_>,
        body: ast::Stmt,
        span: velt_common::Span,
    ) -> ast::Stmt {
        let cursor = format!("<cursor@{}>", span.lo);
        let on = |method: &str, args: Vec<ast::Expr>| {
            syn.call(syn.member(syn.name(&syn.array), method), args)
        };
        let start = syn.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: syn.ident_pat(&cursor),
            ty: None,
            init: Some(on(velt_common::std_key!(map_cursor), vec![])),
            span: syn.at,
            c_const: false,
            c_global: None,
        }));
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
        let mut lp = syn.stmt(ast::StmtKind::While {
            cond: on(velt_common::std_key!(map_advance), vec![syn.name(&cursor)]),
            body: syn.block(vec![decl, body]),
        });
        if let Some(l) = p.label {
            lp = syn.stmt(ast::StmtKind::Labeled {
                label: l.clone(),
                body: Box::new(lp),
            });
        }
        syn.stmt(ast::StmtKind::Block(syn.block(vec![start, lp])))
    }

    /// The `any` `h`, or the values it has left as an array when it holds a `Map`'s or a `Set`'s
    /// iterator: `{ const <any@N> = h; <any@N> instanceof MapIterator || <any@N> instanceof
    /// SetIterator ? <any@N>.toArray() : <any@N> }`. A loop or spread through `any` takes
    /// arrays; the iterators these methods returned were arrays before they were iterators.
    pub(super) fn any_iterator_values(&mut self, h: hir::Expr) -> hir::Expr {
        let (ty, span) = (h.ty, h.span);
        let syn = Synth::new(span, self.f.locals.len());
        let name = format!("<any@{}>", self.f.locals.len());
        self.push_scope_until(span.hi);
        let mut lets = vec![];
        self.hidden_local(syn.ident(&name), h, false, &mut lets);
        let test = std_iterator_test(&syn, &name);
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

/// `<name> instanceof MapIterator || <name> instanceof SetIterator`.
fn std_iterator_test(syn: &Synth, name: &str) -> ast::Expr {
    let is = |class: &str| {
        syn.expr(E::InstanceOf {
            expr: Box::new(syn.name(name)),
            ty: syn.named_type(class),
        })
    };
    syn.binary(ast::BinaryOp::Or, is("MapIterator"), is("SetIterator"))
}

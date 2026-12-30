//! `for (const [i, x] of xs.entries())` over an array or a typed array walks it live, as in JS:
//! the loop sees the elements its body adds, replaces and removes, and makes no array of pairs. It
//! is desugared as the loop over a map's entries is (`for_map.rs`), with the index as the cursor:
//!
//! ```text
//! {
//!   const <array#n> = xs;                        // the array object, as JS holds it
//!   let <index#n>: usize = 0;
//!   label: while (<index#n> < <array#n>.length) {
//!     kind pattern = <array#n>.[ARRAY_ENTRY_AT](<index#n>);    // [<index#n>, the element]
//!     <index#n> += 1;                            // before the body, which may `continue`
//!     { body }
//!   }
//! }
//! ```
//!
//! `xs` is evaluated once. A variable that nothing assigns while the loop runs names one array
//! throughout, so there `<array#n>` is `xs` itself: a second name for an array that is still used
//! can make the program count its arrays. An `xs` that can't be checked twice (`for_map.rs`
//! `liftable`: one with a function in it, `xs.map((x) => …).entries()`) goes through the array of
//! pairs `entries()` makes, and so does every other use of `entries()`.

use velt_syntax::ast::{self, ExprKind as E, StmtKind};

use super::consume::Synth;
use super::for_iter::ForOfParts;
use super::for_map::liftable;
use super::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, StmtKind as S};

impl FnCx<'_, '_> {
    /// Lower `for (p of iter)` as the loop above when `iter` (checked: `it`) is `xs.entries()`
    /// of an array. False (nothing done) otherwise.
    pub(super) fn for_of_entries(
        &mut self,
        iter: &ast::Expr,
        it: &hir::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let Some(array) = entries_object(iter).filter(|xs| liftable(xs)) else {
            return false;
        };
        let H::Call {
            callee: hir::Callee::Def(d, _),
            args,
        } = &it.kind
        else {
            return false;
        };
        let std = self.cx.scopes[self.cx.fn_info(*d).module].is_std;
        let Some(recv) = args.first().filter(|_| std) else {
            return false;
        };
        // An array's or a typed array's; a subclass's own `entries()` is a call.
        let read = velt_common::std_key!(array_entry_at);
        if !self.method_exists(recv.ty, read) || self.overridden(recv.ty, "entries") {
            return false;
        }
        let fixed = self.names_one_array(recv, p.body);
        let syn = Synth::new(p.span, self.f.locals.len());
        let block = ast::Stmt {
            kind: StmtKind::Block(desugar(&syn, array, fixed, iter, &p)),
            span: p.span,
        };
        self.stmt(&block, out);
        if !fixed {
            if let Some(S::Block(b)) = out.last_mut().map(|s| &mut s.kind) {
                if let Some(first) = b.stmts.first_mut() {
                    self.own_hold(first);
                }
            }
        }
        true
    }

    /// Is `xs` a variable that names one array while a loop with body `body` runs?
    fn names_one_array(&self, xs: &hir::Expr, body: &ast::Block) -> bool {
        let H::Local(id, _) = &xs.kind else {
            return false;
        };
        match self.local_kind(*id) {
            LocalKind::Const | LocalKind::Using | LocalKind::This => true,
            LocalKind::Param | LocalKind::Let => {
                let mut assigned = super::assigned::Assigned::default();
                for s in &body.stmts {
                    super::assigned::assigned_in_stmt(s, &mut assigned);
                }
                let name = self.f.locals[id.0 as usize].name.as_str();
                !assigned.contains_key(name) && self.closure_assignment(*id).is_none()
            }
            _ => false,
        }
    }
}

/// The block of the module docs for `for (p of iter)`, `iter` being `array.entries()`.
fn desugar(
    syn: &Synth,
    array: &ast::Expr,
    fixed: bool,
    iter: &ast::Expr,
    p: &ForOfParts<'_>,
) -> ast::Block {
    let xs = || match fixed {
        true => array.clone(),
        false => syn.name(&syn.array),
    };
    let index = || syn.name(&syn.index);
    let var = |kind, pattern, ty, init| {
        syn.stmt(StmtKind::Var(Box::new(ast::VarDecl {
            kind,
            pattern,
            ty,
            init: Some(init),
            span: syn.at,
            c_const: false,
            c_global: None,
        })))
    };
    let read = velt_common::std_key!(array_entry_at);
    let pair = ast::Expr {
        // Where a diagnostic about the pair points.
        span: iter.span,
        ..syn.method(xs(), read, vec![index()])
    };
    let step = syn.binary(ast::BinaryOp::Add, index(), syn.int(1));
    let step = syn.expr_stmt(syn.expr(E::Assign {
        op: None,
        target: Box::new(index()),
        value: Box::new(step),
    }));
    let body = ast::Stmt {
        kind: StmtKind::Block(p.body.clone()),
        span: p.body.span,
    };
    let bind = var(p.kind, p.pattern.clone(), None, pair);
    let more = syn.binary(ast::BinaryOp::Lt, index(), syn.member(xs(), "length"));
    let mut walk = syn.stmt(StmtKind::While {
        cond: Box::new(more),
        body: syn.block(vec![bind, step, body]),
    });
    if let Some(l) = p.label {
        walk = syn.stmt(StmtKind::Labeled {
            label: l.clone(),
            body: Box::new(walk),
        });
    }
    let start = var(
        ast::VarKind::Let,
        syn.ident_pat(&syn.index),
        Some(Box::new(syn.named_type("usize"))),
        syn.int(0),
    );
    let mut stmts = vec![start, walk];
    if !fixed {
        let hold = syn.ident_pat(&syn.array);
        stmts.insert(0, var(ast::VarKind::Const, hold, None, array.clone()));
    }
    syn.block(stmts)
}

/// `xs` of `xs.entries()`.
pub(super) fn entries_object(e: &ast::Expr) -> Option<&ast::Expr> {
    let E::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    match &callee.kind {
        E::Member {
            object,
            prop,
            optional: false,
        } if args.is_empty() && prop.name == "entries" => Some(object),
        _ => None,
    }
}

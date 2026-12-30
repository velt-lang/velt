//! `for...of` over a chain of `map` and `filter` helpers on a `Map`'s or a `Set`'s iterator
//! (`for (const v of m.values().map(f))`), fused into a loop over the iterator itself: each
//! callback runs for a value right before the body does, as the helpers' `next()` runs it in
//! JavaScript, and the iterator is walked live (`for_map.rs`), so the loop costs what one over the
//! iterator does, with no helper in between (a helper's own walk is `iter_helpers.rs`):
//!
//! ```text
//! { const <f1> = f; const <p2> = p; let <i1> = 0; let <i2> = 0;
//!   label: for (const <x> of m.values()) {
//!     const <v1> = <f1>(<x>, <i1>++ as number); // map
//!     if (!<p2>(<v1>, <i2>++ as number)) continue; // filter
//!     kind pattern = <v1>; body } }
//! ```
//!
//! Only where nothing the program wrote can run between the callbacks' and the iterator's
//! evaluation, which the loop takes in the other order: the callbacks are function or arrow
//! literals or names, and the iterator is a variable or a `keys()`, `values()` or `entries()` call
//! without arguments on a variable or `this`. A callback gets its position only when it takes one
//! (a literal naming it, or a name whose function declares it or a rest parameter), counted as an
//! integer and passed `as number`; a literal with a rest parameter is left to the helper. Leaving
//! the loop early, or a callback throwing, closes the iterator as the helper's `return()` would
//! (a map's iterator has nothing to close, a helper's loop closes it).

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::FnCx;
use crate::hir::{self, ExprKind as H, StmtKind as S, TyId, TyKind};

/// One fused helper: `map` or `filter`, and its callback.
struct Step<'a> {
    filter: bool,
    callback: &'a ast::Expr,
}

impl FnCx<'_, '_> {
    /// `for (kind pattern of iter) body` fused as the module docs say, when `iter` is such a
    /// chain: true when done.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fused_helper_loop(
        &mut self,
        kind: ast::VarKind,
        pattern: &ast::Pattern,
        iter: &ast::Expr,
        body: &ast::Block,
        label: Option<&ast::Ident>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let Some((base, steps)) = helper_chain(iter) else {
            return false;
        };
        let Some(elem) = self.trial_with(|lw| lw.expr(base, None, super::Want::Borrow).ty) else {
            return false;
        };
        if !self.is_iterator_value(elem) {
            return false;
        }
        let mut t = self.std_iterator_elem(elem);
        let syn = Synth::new(span, self.f.locals.len());
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let x = format!("<x@{}>", span.lo);
        let mut value = x.clone();
        let mut each = vec![];
        for (k, step) in steps.iter().enumerate() {
            let Some((cb, takes, ret)) = self.fused_callback(step, t, k, span, &syn, &mut stmts)
            else {
                // Not a function of the value (an error reported where it was checked).
                self.pop_scope();
                return false;
            };
            let mut args = vec![syn.name(&value)];
            if takes {
                let i = format!("<i{k}@{}>", span.lo);
                // Counted as an integer and passed as a `number`, as JavaScript gives the
                // position (and `Array`'s callbacks get it): a double counter is a local the
                // program never wrote that `velt check --perf` would report.
                let zero = self.mk(
                    H::Lit(hir::Lit::Int(velt_common::U128::new(0))),
                    self.cx.ty.i64,
                    span,
                );
                self.hidden_local(syn.ident(&i), zero, true, &mut stmts);
                let next = syn.expr(E::Update {
                    op: ast::UpdateOp::Inc,
                    prefix: false,
                    target: Box::new(syn.name(&i)),
                });
                args.push(syn.expr(E::Cast {
                    expr: Box::new(next),
                    ty: Box::new(syn.named_type("number")),
                }));
            }
            let call = syn.call(syn.name(&cb), args);
            if step.filter {
                let not = syn.expr(E::Unary {
                    op: ast::UnaryOp::Not,
                    expr: Box::new(call),
                });
                each.push(syn.stmt(ast::StmtKind::If {
                    cond: Box::new(not),
                    then: syn.block(vec![syn.stmt(ast::StmtKind::Continue(None))]),
                    els: None,
                }));
            } else {
                let v = format!("<v{k}@{}>", span.lo);
                each.push(const_decl(&syn, &v, call));
                value = v;
                t = ret;
            }
        }
        each.push(ast::Stmt {
            kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
                kind,
                pattern: pattern.clone(),
                ty: None,
                init: Some(syn.name(&value)),
                span: pattern.span,
                c_const: false,
                c_global: None,
            })),
            span: pattern.span,
        });
        each.push(ast::Stmt {
            kind: ast::StmtKind::Block(body.clone()),
            span: body.span,
        });
        let lp = ast::Stmt {
            kind: ast::StmtKind::ForOf {
                kind: ast::VarKind::Const,
                pattern: Box::new(syn.ident_pat(&x)),
                iter: Box::new(base.clone()),
                body: syn.block(each),
                is_await: false,
            },
            span,
        };
        self.loop_stmt(&lp, label, &mut stmts);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
        true
    }

    /// The `k`th callback checked as a function of a `t` (and its position), held in a hidden
    /// local: its name, whether it takes the position, and what it returns.
    fn fused_callback(
        &mut self,
        step: &Step<'_>,
        t: TyId,
        k: usize,
        span: Span,
        syn: &Synth,
        stmts: &mut Vec<hir::Stmt>,
    ) -> Option<(String, bool, TyId)> {
        let (f64_, error) = (self.cx.ty.f64, self.cx.ty.error);
        let ret = match step.filter {
            true => self.cx.ty.bool_,
            false => error,
        };
        // A literal that doesn't name the position is checked without it (and called without
        // it); a name, with it, and called with it when its function declares it.
        let named = match &step.callback.kind {
            E::Arrow { params, .. } => params.len(),
            E::Function(f) => f.sig.params.len(),
            _ => 2,
        };
        let params = match named {
            0 | 1 => vec![t],
            _ => vec![t, f64_],
        };
        let expected = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: error,
            rest: false,
        });
        let h = self.expr(step.callback, Some(expected), super::Want::Move);
        // A rest parameter takes the position too (`(...a) => a.length` sees both values, as
        // JavaScript passes the helper's two arguments to it).
        let (params, rest, ret) = match self.cx.ty.kind(h.ty) {
            TyKind::Closure(d) => {
                let f = self.cx.fn_info(*d);
                (f.params.len(), f.rest, f.ret)
            }
            TyKind::FnPtr {
                params, ret, rest, ..
            } => (params.len(), *rest, *ret),
            _ => return None,
        };
        let name = format!("<cb{k}@{}>", span.lo);
        self.hidden_local(syn.ident(&name), h, false, stmts);
        Some((name, params >= 2 || rest, ret))
    }
}

/// `const name = init`.
fn const_decl(syn: &Synth, name: &str, init: ast::Expr) -> ast::Stmt {
    syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
        kind: ast::VarKind::Const,
        pattern: syn.ident_pat(name),
        ty: None,
        init: Some(init),
        span: syn.at,
        c_const: false,
        c_global: None,
    })))
}

/// `base.map(f).filter(p)…`: the base and the helpers in the order they run, when every link is
/// a `map` or `filter` with one callback that is a function or arrow literal or a name, and the
/// base quiet (`quiet_base`).
fn helper_chain(e: &ast::Expr) -> Option<(&ast::Expr, Vec<Step<'_>>)> {
    let mut steps = vec![];
    let mut at = e;
    while let E::Call {
        callee,
        args,
        optional: false,
        ..
    } = &at.kind
    {
        let E::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            break;
        };
        let filter = match prop.name.as_str() {
            "map" => false,
            "filter" => true,
            _ => break,
        };
        let [callback] = args.as_slice() else {
            break;
        };
        // A rest parameter takes the position too, as an array: such a callback is left to
        // the helper.
        let fusable = match &callback.kind {
            E::Arrow { params, .. } => !params.iter().any(|p| p.rest),
            E::Function(f) => !f.sig.params.iter().any(|p| p.rest),
            E::Ident(_) => true,
            _ => false,
        };
        if !fusable {
            return None;
        }
        steps.push(Step { filter, callback });
        at = object;
    }
    if steps.is_empty() || !quiet_base(at) {
        return None;
    }
    steps.reverse();
    Some((at, steps))
}

/// Is `e` a variable or `this`, or a `keys()`, `values()` or `entries()` call without arguments on
/// one: nothing the program wrote runs to evaluate it?
fn quiet_base(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Call {
            callee,
            args,
            optional: false,
            ..
        } if args.is_empty() => match &callee.kind {
            E::Member {
                object,
                prop,
                optional: false,
            } => matches!(prop.name.as_str(), "keys" | "values" | "entries") && place(object),
            _ => false,
        },
        _ => place(e),
    }
}

/// A variable or `this` (a field read may call a getter).
fn place(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Ident(_) | E::This => true,
        E::Paren(x) => place(x),
        _ => false,
    }
}

//! `for...of` over an `any` (#924), out of the program's code (std/lang/hooks/any_walk.velt, which a
//! program with such a loop loads): the value must hold an array, whose elements the loop visits
//! as `any`s, reading the length before each step as JavaScript's array iterator does, or a
//! `Map`'s or a `Set`'s iterator (`MapIterator`, `SetIterator`) or a helper (`IteratorHelper`),
//! walked live on its own cursor, as a loop over one held in a variable is (`for_map.rs`), so a
//! loop left early leaves the rest. A `Map` and a `Set` are walked live too, on a cursor of the
//! loop's, and a string by its code points:
//!
//! ```text
//! { const <array> = proxyIterable(it);                   // `it` in a program without proxies
//!   const <helper> = <array> instanceof IteratorHelper;   // only where the class is loaded
//!   const <proxied> = anyIsArrayProxy(<array>);           // only in a program with proxies
//!   const <walk> = anyWalk(<array>, <helper>, <proxied>); // else a TypeError
//!   label: while (<walk>.next()) { kind pattern = <walk>.value(); body } }
//! ```
//!
//! Where a helper may be walked, a loop left early closes it, as JavaScript's `for...of` calls
//! its `return()` (a map's iterator has none, so it stays where it was): `any_walk_loop`. A spread
//! of an `any` takes such an iterator's values in one pass ([`FnCx::any_iterator_values`]).
//! Another value (a typed array, a generator, an iterable object) stops the program with a
//! `TypeError` saying it is not supported through `any` yet, never a loop over the wrong values.

use velt_common::std_hooks::{hook_index as ix, Hook, HOOKS};
use velt_common::{std_module, Span};
use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::for_iter::ForOfParts;
use super::FnCx;
use crate::hir::{self, ExprKind as H, StmtKind as S, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The loops' module.
pub(crate) const MODULE: &str = std_module!(lang_hooks_any_walk);
/// The spreads' module.
pub(crate) const VALUES: &str = std_module!(lang_hooks_any_values);
/// The spreads' and array patterns' module in a program that may hold a generator as `any`.
pub(crate) const GENERATORS: &str = std_module!(lang_hooks_any_generators);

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
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let init = self.share_if_place(it);
        let init = self.proxy_iterable(init, p.iter_span);
        let dty = init.ty;
        let array = self.hidden_local(syn.ident(&syn.array), init, false, &mut stmts);
        let helper = self.any_helper_local(&syn, array, dty, p.iter_span, &mut stmts);
        let walk = format!("<walk@{}>", span.lo);
        let proxied = self.any_proxied_local(&syn, array, dty, p.iter_span, &mut stmts);
        let made = self.any_walk_call(
            &HOOKS[ix::any_walk],
            &syn.array,
            &[helper.as_deref(), proxied.as_deref()],
            p.iter_span,
        );
        let lp = match made {
            Some(made) => {
                self.hidden_local(syn.ident(&walk), made, false, &mut stmts);
                any_walk_loop(&syn, &p, &walk, helper.as_deref())
            }
            // The module cannot be loaded (the editor's check): the body is checked alone.
            None => syn.stmt(ast::StmtKind::While {
                cond: syn.expr(E::Lit(ast::Lit::Bool(false))),
                body: syn.block(vec![pattern_decl(&p, syn.name(&syn.array)), body_stmt(&p)]),
            }),
        };
        self.push_scope_until(span.hi);
        self.stmt(&lp, &mut stmts);
        self.pop_scope();
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
    }

    /// The `any` `h` that a loop or a spread takes, in a program with proxies: what the iterator
    /// method of a proxy gives in place of the proxy (std/lang/hooks/proxy_walk.velt). Its
    /// `TypeError` and what a trap throws count as thrown here, and are never a compile error
    /// (`FnCx::proxy_field_src`).
    fn proxy_iterable(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        if !self.uses_proxy() || self.cx.scopes[self.module].is_std {
            return h;
        }
        let h = self.share_if_place(h);
        let ty = h.ty;
        let h = ty::Any::of(h);
        match self.proxy_iterable_counts(span) {
            true => hooks::proxy_iterable(h).emit(self, ty, span),
            false => hooks::proxy_iterable_uncaught(h).emit(self, ty, span),
        }
    }

    /// Before a call of `proxyIterable` at `span`: do its errors count as thrown here? Else it is
    /// `proxyIterableUncaught`.
    pub(super) fn proxy_iterable_counts(&mut self, span: Span) -> bool {
        self.note_any_call();
        let counts = self.proxy_errors_count();
        if counts {
            self.cx.fn_sites.proxy_fields = true;
            self.proxy_field_spans.insert(span);
        }
        counts
    }

    /// `<helper> = <array> instanceof IteratorHelper` into `stmts` where the class is loaded
    /// (`helper_test`): its name, else `None`.
    fn any_helper_local(
        &mut self,
        syn: &Synth,
        array: hir::LocalId,
        dty: hir::TyId,
        span: Span,
        stmts: &mut Vec<hir::Stmt>,
    ) -> Option<String> {
        let read = self.mk(H::Local(array, UseMode::Borrow), dty, span);
        let test = self.helper_test(read, span)?;
        let name = format!("<helper@{}>", self.f.locals.len());
        self.hidden_local(syn.ident(&name), test, false, stmts);
        Some(name)
    }

    /// `<proxied> = Array.isArray(<array>)` into `stmts` in a program with proxies, where a proxy of an
    /// array is one (`dynamic_is_array_call`): its name, else `None`.
    fn any_proxied_local(
        &mut self,
        syn: &Synth,
        array: hir::LocalId,
        dty: hir::TyId,
        span: Span,
        stmts: &mut Vec<hir::Stmt>,
    ) -> Option<String> {
        if !self.uses_proxy() || self.cx.scopes[self.module].is_std {
            return None;
        }
        let read = self.mk(H::Local(array, UseMode::Borrow), dty, span);
        let b = self.cx.ty.bool_;
        let test = hooks::any_is_array_proxy(ty::Any::of(read)).emit(self, b, span);
        let name = format!("<proxied@{}>", self.f.locals.len());
        self.hidden_local(syn.ident(&name), test, false, stmts);
        Some(name)
    }

    /// The call `f(<array>, <helper> or false, …)` of walk hook `hook` with what the caller tested, its module demanded: `None`
    /// where it cannot be loaded (a check without a loader). A loaded module without the hook is
    /// an internal error, as an iterator helper's is (`iter_helpers.rs`), not a loop that runs
    /// no step.
    fn any_walk_call(
        &mut self,
        hook: &'static Hook,
        array: &str,
        tested: &[Option<&str>],
        span: Span,
    ) -> Option<hir::Expr> {
        let d = self.cx.hook_fn(hook, span)?;
        let syn = Synth::new(span, self.f.locals.len());
        let mut args = vec![syn.name(array)];
        args.extend(tested.iter().map(|t| match t {
            Some(t) => syn.name(t),
            None => syn.expr(E::Lit(ast::Lit::Bool(false))),
        }));
        Some(self.fn_call(d, hook.item, &[], &args, None, span))
    }

    /// The `any` `h`, or the values it has left as an array when it holds a `Map`'s or a `Set`'s
    /// iterator or a helper: `anyValues(h, <helper>)` (std/lang/hooks/any_values.velt). A spread
    /// through `any` takes arrays; the iterators these methods returned were arrays before they
    /// were iterators. In a program that may hold a generator as `any`, a generator's values too:
    /// `anyGenValues(h, <helper>)` (std/lang/hooks/any_generators.velt).
    pub(super) fn any_iterator_values(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.cx.scopes[self.module].is_std {
            self.cx.method_facts.any_iterated = true;
        }
        let (ty, span) = (h.ty, h.span);
        let h = self.proxy_iterable(h, span);
        let syn = Synth::new(span, self.f.locals.len());
        let name = format!("<any@{}>", self.f.locals.len());
        self.push_scope_until(span.hi);
        let mut lets = vec![];
        let local = self.hidden_local(syn.ident(&name), h, false, &mut lets);
        let helper = self.any_helper_local(&syn, local, ty, span, &mut lets);
        // A generator's values only where the program may hold one as `any`: its `next()` is a
        // call through `any` the program makes (`ANY_CALL_MODULES`), which a program that holds
        // none does not pay for.
        let hook = match self.cx.any_patterns_take() {
            true => &HOOKS[ix::any_gen_values],
            false => &HOOKS[ix::any_walk_values],
        };
        let value = match self.any_walk_call(hook, &name, &[helper.as_deref()], span) {
            Some(v) => self.coerce(v, ty),
            None => self.mk(H::Local(local, UseMode::Move), ty, span),
        };
        self.pop_scope();
        self.with_lets(lets, value)
    }
}

/// The loop over the walk named `walk`, labelled as the `for...of` is. Where a helper may be
/// walked (`helper` names the local holding whether it is one), a loop left early closes it:
///
/// ```text
/// { let <open> = true;
///   try { while (true) { <open> = false; if (!<walk>.next()) break; <open> = true;
///                        kind pattern = <walk>.value(); body } }
///   finally { if (<open> && <helper>) <walk>.close(); } }
/// ```
fn any_walk_loop(syn: &Synth, p: &ForOfParts<'_>, walk: &str, helper: Option<&str>) -> ast::Stmt {
    let call = |method: &str| syn.call(syn.member(syn.name(walk), method), vec![]);
    let decl = pattern_decl(p, call("value"));
    let labelled = |lp: ast::Stmt| match p.label {
        Some(l) => syn.stmt(ast::StmtKind::Labeled {
            label: l.clone(),
            body: Box::new(lp),
        }),
        None => lp,
    };
    let Some(helper) = helper else {
        let lp = syn.stmt(ast::StmtKind::While {
            cond: call("next"),
            body: syn.block(vec![decl, body_stmt(p)]),
        });
        return labelled(lp);
    };
    let open = format!("<open@{}>", p.span.lo);
    let flag = |b: bool| syn.expr(E::Lit(ast::Lit::Bool(b)));
    let set_open = |b: bool| {
        syn.expr_stmt(syn.expr(E::Assign {
            op: None,
            target: Box::new(syn.name(&open)),
            value: Box::new(flag(b)),
        }))
    };
    let opened = syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
        kind: ast::VarKind::Let,
        pattern: syn.ident_pat(&open),
        ty: None,
        init: Some(flag(true)),
        span: syn.at,
        c_const: false,
        c_global: None,
    })));
    let ended = syn.stmt(ast::StmtKind::If {
        cond: syn.expr(E::Unary {
            op: ast::UnaryOp::Not,
            expr: Box::new(call("next")),
        }),
        then: syn.block(vec![syn.stmt(ast::StmtKind::Break(None))]),
        els: None,
    });
    let lp = labelled(syn.stmt(ast::StmtKind::While {
        cond: flag(true),
        body: syn.block(vec![
            set_open(false),
            ended,
            set_open(true),
            decl,
            body_stmt(p),
        ]),
    }));
    let close = syn.stmt(ast::StmtKind::If {
        cond: syn.binary(ast::BinaryOp::And, syn.name(&open), syn.name(helper)),
        then: syn.block(vec![syn.expr_stmt(call("close"))]),
        els: None,
    });
    let guarded = syn.stmt(ast::StmtKind::Try {
        body: syn.block(vec![lp]),
        catch: None,
        finally: Some(syn.block(vec![close])),
    });
    syn.stmt(ast::StmtKind::Block(syn.block(vec![opened, guarded])))
}

/// `kind pattern = init` of the loop's pattern.
fn pattern_decl(p: &ForOfParts<'_>, init: ast::Expr) -> ast::Stmt {
    ast::Stmt {
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind: p.kind,
            pattern: p.pattern.clone(),
            ty: None,
            init: Some(init),
            span: p.pattern.span,
            c_const: false,
            c_global: None,
        })),
        span: p.pattern.span,
    }
}

/// The loop's body as a statement.
fn body_stmt(p: &ForOfParts<'_>) -> ast::Stmt {
    ast::Stmt {
        kind: ast::StmtKind::Block(p.body.clone()),
        span: p.body.span,
    }
}

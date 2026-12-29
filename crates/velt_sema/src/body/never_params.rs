//! Parameters declared `never` (`function assertNever(x: never)`, #5414). For the types no call
//! passes one, so the compiled call has no place for it. A call through `any` or a cast to another
//! function type passes one all the same, which JavaScript's function sees: it runs exactly when
//! data doesn't match its type, and says what it got. So such a call keeps the value
//! (std/lang/hooks/never_args.velt), and the body starts by taking it:
//!
//! ```text
//! function f(x: never) { … }   →   function f(x: never) { const x: any = neverArg(); … }
//! ```
//!
//! Callers still see a `never` parameter. In the body the `any` is a `never` where the two differ
//! for the types: a member of it is an error ([`FnCx::never_member`]), and it is an argument for
//! another `never` parameter ([`FnCx::pass_never_param`]).

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, LocalKind, Want};
use crate::ctx::Ctx;
use crate::defs::{FnInfo, FnSource};
use crate::hir::{self, DefId, ExprKind as H, LocalId, StmtKind as S, TyId, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// The start of a body whose parameters are `params` (each one's name, written type and type),
    /// appended to `out`, before their defaults, which may call another such function. A generator's
    /// body starts at the first `next()`, when what its call kept is gone: it takes none, and reading
    /// the parameter there stops the program.
    fn never_prologue<'p>(
        &mut self,
        params: impl IntoIterator<Item = (&'p ast::Ident, Option<&'p ast::TypeExpr>, TyId)>,
        out: &mut Vec<hir::Stmt>,
    ) {
        if self.f.yield_ty.is_some() || self.f.infer_yields.is_some() {
            return;
        }
        // A closure made to call a function of another type (`callback_wrap.rs`) passes them on.
        let made = self.cx.takes_never;
        for (name, written, ty) in params {
            let takes = written.is_some() || made && name.name.starts_with("#arg");
            if ty != self.cx.ty.never || !takes || self.cx.scopes[self.module].is_std {
                continue;
            }
            let Some(any) = self.any_ty() else { return };
            let module = velt_common::std_module!(lang_hooks_never_args);
            self.cx.demand_std(module);
            self.cx.takes_never = true;
            let init = hooks::never_arg().emit(self, any, name.span);
            // In place of the parameter, whose name a `let` of the body still can't take.
            let local = self.new_local(&name.name, any, false, name.span, LocalKind::Const);
            if let Some(scope) = self.f.scopes.last_mut() {
                scope.names.insert(name.name.clone(), local);
            }
            self.rec_local_decl(local);
            self.f.never_params.insert(local);
            out.push(hir::Stmt {
                kind: S::Let {
                    local,
                    init: Some(init),
                },
                span: name.span,
            });
        }
    }

    /// [`never_prologue`](Self::never_prologue) of the function `f` of source `src`.
    pub(crate) fn fn_never_prologue(&mut self, src: FnSource, f: &FnInfo) -> Vec<hir::Stmt> {
        let mut out = vec![];
        let params = &crate::body::defaults::fn_sig_ast(src).params;
        let params = params.iter().zip(&f.params);
        self.never_prologue(params.map(|(p, q)| (&p.name, Some(&p.ty), q.ty)), &mut out);
        out
    }

    /// [`never_prologue`](Self::never_prologue) of a closure with `params` of the types `tys`.
    pub(crate) fn closure_never_prologue(
        &mut self,
        params: &[ast::ArrowParam],
        tys: &[TyId],
        out: &mut Vec<hir::Stmt>,
    ) {
        let params = params.iter().zip(tys);
        self.never_prologue(params.map(|(p, t)| (&p.name, p.ty.as_deref(), *t)), out);
    }

    /// Is local `l` (of this frame, or the variable it captures) a parameter declared `never`?
    fn is_never_local(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return f.never_params.contains(&l),
            }
        }
        false
    }

    /// Does `e` read a parameter declared `never`, itself or as `x as never`, `x!` or `c ? x : y`?
    pub(crate) fn is_never_param(&mut self, e: &ast::Expr) -> bool {
        let none = |f: &super::frame::Frame| f.never_params.is_empty();
        if none(&self.f) && self.outer.iter().all(none) {
            return false;
        }
        match &e.kind {
            ast::ExprKind::Ident(id) => {
                (self.lookup_local(&id.name, id.span)).is_some_and(|l| self.is_never_local(l))
            }
            ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => self.is_never_param(x),
            ast::ExprKind::Cast { expr, ty } => is_never_type(ty) && self.is_never_param(expr),
            ast::ExprKind::Cond { then, els, .. } => {
                self.is_never_param(then) && self.is_never_param(els)
            }
            _ => false,
        }
    }

    /// Note those of a call's `args` that read one: [`pass_never_param`](Self::pass_never_param)
    /// keeps them. Those of the call around it, to put back.
    pub(crate) fn note_never_args(&mut self, args: &[ast::Expr]) -> Vec<Span> {
        let mut spans = vec![];
        for a in args {
            if self.is_never_param(a) {
                spans.push(read_span(a));
            }
        }
        std::mem::replace(&mut self.f.never_args, spans)
    }

    /// Is `h` the read of a parameter declared `never`?
    pub(crate) fn holds_never_param(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Local(l, _) => self.is_never_local(*l),
            H::If { then, els, .. } => {
                let holds = |x: &hir::Expr| match &x.kind {
                    // Each value is shared into the result.
                    H::Call { args, .. } if args.len() == 1 => self.holds_never_param(&args[0]),
                    _ => self.holds_never_param(x),
                };
                holds(then) && holds(els)
            }
            H::Block(b) => (b.value.as_deref()).is_some_and(|v| self.holds_never_param(v)),
            _ => false,
        }
    }

    /// The type of the variable `v`, annotated `ann`, and whether it is one more name of a parameter
    /// declared `never` (`const _exhaustive: never = x`), whose value it holds.
    pub(crate) fn never_param_copy(
        &mut self,
        v: &ast::VarDecl,
        ann: Option<TyId>,
    ) -> (Option<TyId>, bool) {
        let copy = ann.is_none_or(|t| t == self.cx.ty.never)
            && v.init.as_ref().is_some_and(|e| self.is_never_param(e));
        (if copy { self.any_ty() } else { ann }, copy)
    }

    /// `x = value` (`plain`) of a parameter `x` declared `never`, which takes no value.
    pub(crate) fn write_never_param(
        &mut self,
        plain: bool,
        x: &ast::Expr,
        value: &ast::Expr,
    ) -> Option<hir::Expr> {
        let never = self.cx.ty.never;
        (plain && self.is_never_param(x)).then(|| self.expr_coerce(value, never, Want::Move))
    }

    /// The error for a call `callee(…)` of a parameter declared `never` or of a member of one.
    pub(crate) fn never_callee(&mut self, callee: &ast::Expr, span: Span) -> Option<hir::Expr> {
        if self.is_never_param(callee) {
            let msg = "this expression is not callable (it has type `never`)";
            self.cx.err(msg, callee.span);
            return Some(self.error_expr(span));
        }
        match &callee.kind {
            ast::ExprKind::Member { object, prop, .. } if self.is_never_param(object) => {
                Some(self.never_member(&prop.name, prop.span))
            }
            _ => None,
        }
    }

    /// The error for a member `name` of a parameter declared `never` (TypeScript's TS2339).
    pub(crate) fn never_member(&mut self, name: &str, span: Span) -> hir::Expr {
        self.cx
            .err(format!("no field `{name}` on type `never`"), span);
        self.error_expr(span)
    }

    /// The value `h` of a parameter declared `never` where a `never` is expected: an argument for
    /// another such parameter is kept for the function called; anywhere else it is a `TypeError`
    /// when the program gets there, as no `never` holds it. `Err(h)` for any other value.
    pub(crate) fn pass_never_param(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let (true, Some(any)) = (self.holds_never_param(&h), self.any_ty()) else {
            return Err(h);
        };
        let span = h.span;
        if !self.f.never_args.contains(&span) {
            let never = self.cx.ty.never;
            self.note_cast_fault();
            return Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![h], never, span));
        }
        let h = self.share_if_place(h);
        let h = self.coerce(h, any);
        // Lowering tells which is the call's first (velt_vir `never_args.rs`).
        let first = self.bool_lit_at(true, span);
        let unit = self.cx.ty.unit;
        Ok(hooks::never_pass(ty::Any::of(h), ty::Bool::of(first)).emit(self, unit, span))
    }
}

/// Is `t` written `never`?
fn is_never_type(t: &ast::TypeExpr) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if args.is_empty() && matches!(&path[..], [p] if p.name == "never"))
}

/// Where the value of `e`, checked, is read from.
fn read_span(e: &ast::Expr) -> Span {
    match &e.kind {
        ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => read_span(x),
        ast::ExprKind::Cast { expr, .. } => read_span(expr),
        _ => e.span,
    }
}

/// The argument `param`, a parameter of a function made to call another with its own (a table's
/// entry): one of type `never` is not read, as what the caller kept is still there for the other.
pub(crate) fn forwarded(cx: &Ctx, mut param: hir::Expr) -> hir::Expr {
    if param.ty == cx.ty.never {
        param.kind = H::Block(hir::Block {
            stmts: vec![],
            value: None,
            span: param.span,
        });
    }
    param
}

/// In a function that fills in the defaults of `target` (`crate::any_defaults`), with `locals`, and
/// calls it with `args`, its own parameters: the statements that take what its caller kept, passed on
/// in `args`.
pub(crate) fn pass_on(
    cx: &mut Ctx,
    target: DefId,
    locals: &mut Vec<hir::LocalDef>,
    args: &mut [hir::Expr],
) -> Vec<hir::Stmt> {
    let f = cx.fn_info(target);
    let (module, takes) = (f.module, !f.is_generator && !f.is_async_gen);
    let mut out = vec![];
    if !takes || cx.scopes[module].is_std {
        return out;
    }
    let never = cx.ty.never;
    let Some(any) = cx.any_type() else { return out };
    for a in args.iter_mut().filter(|a| a.ty == never) {
        cx.demand_std(velt_common::std_module!(lang_hooks_never_args));
        cx.takes_never = true;
        let span = a.span;
        let local = LocalId(locals.len() as u32);
        locals.push(hir::LocalDef {
            name: "<never>".into(),
            ty: any,
            mutable: false,
            boxed: false,
            weak: false,
            cursor: false,
            span,
        });
        let mut fcx = super::driver::detached(cx, module, &[]);
        let init = hooks::never_arg().emit(&mut fcx, any, span);
        out.push(hir::Stmt {
            kind: S::Let {
                local,
                init: Some(init),
            },
            span,
        });
        let (unit, bool_) = (fcx.cx.ty.unit, fcx.cx.ty.bool_);
        let v = fcx.mk(H::Local(local, UseMode::Move), any, span);
        let first = fcx.mk(H::Lit(hir::Lit::Bool(true)), bool_, span);
        *a = hooks::never_pass(ty::Any::of(v), ty::Bool::of(first)).emit(&mut fcx, unit, span);
    }
    out
}

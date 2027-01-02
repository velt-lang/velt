//! Defaults that may throw, of an async function's parameters (#4084). JavaScript evaluates
//! them in the function, after its arguments and before its body, so an error rejects the
//! promise the call returns. Velt places a default at the call site (`defaults.rs`), so a call
//! of an async function that places one that may throw catches it there:
//!
//! ```text
//! { const <arg> = a; …                        // the arguments that run code, in order
//!   let <call>: Promise<R, E | D>;
//!   try { <call> = f(<arg>, …, d) }           // the defaults, left to right, then the call
//!   catch (<default error>) { <call> = Promise.reject(<default error>) }
//!   <call> }
//! ```
//!
//! The call of an async function throws nothing itself, so the `catch` takes only what the
//! defaults throw (`D`, the defaults' throw sources, gathered while they are placed:
//! [`FnCx::default_guard`]). A default that can't throw (a literal, a name, `[]`, `x + 1`) is
//! placed as before, and a call that places none is unchanged. A generator's defaults run at
//! the call in JavaScript too, so generators are left out.
//!
//! **The order.** An argument that is `undefined` takes its default where it is passed, before the arguments
//! after it run. Where the program can tell (`f(a(), b())`, and the default of the first calls something or
//! reads what `b` may change), a call of any function holds its arguments the same way, and the defaults come
//! after them all (#7193, [`FnCx::default_sees_args`]). So does a call where an argument
//! after it reads what the default may change (`f(a(), x)`, and the default changes `x`). A default that is a
//! literal can't tell: those calls are as they were.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use crate::body::{FnCx, LocalKind, Want};
use crate::defs::{ParamSig, ThrowSrc};
use crate::hir::{self, ExprKind as H, PassMode, StmtKind as S, TyId, TyKind, UseMode};

/// The hidden names of a guarded call's temporaries (no source name can be these).
const ARG: &str = "<async call arg>";
const CALL: &str = "<async call>";
const CAUGHT: &str = "<default error>";

/// Records what function `d` throws: `uncaught`, its body's, and, for an async function, what
/// its defaults throw, which its promise rejects with too; a generator, what the ones it
/// shares a vtable slot with throw (`throws::slot_generators::share`).
pub(crate) fn set_throw_srcs(cx: &mut crate::ctx::Ctx, d: hir::DefId, uncaught: Vec<ThrowSrc>) {
    let more = match cx.fn_info(d).is_generator {
        true => cx.slot_errors.get(&d).cloned().unwrap_or_default(),
        false => async_default_srcs(cx, d),
    };
    cx.fn_info_mut(d).throw_srcs = [uncaught, more].concat();
}

/// What the defaults of async function `d` (not a generator) may throw: its promise rejects
/// with it, as JavaScript evaluates them in the function, so its error type includes it (the
/// calls catch it where they place the defaults: [`FnCx::guarded_call`]).
fn async_default_srcs(cx: &mut crate::ctx::Ctx, d: hir::DefId) -> Vec<ThrowSrc> {
    let f = cx.fn_info(d);
    if !f.is_async || f.is_generator || f.is_async_gen {
        return vec![];
    }
    // Checked on first use (a method's, once its class is known).
    crate::body::defaults::param_defaults(cx, d);
    let f = cx.fn_info(d);

    (f.params.iter())
        .filter_map(|p| p.default.as_ref())
        .filter_map(|e| cx.default_throws.get(&e.span))
        .flatten()
        .cloned()
        .collect()
}

/// A call's arguments that run code, held in order before the call (`pre`), and what the
/// defaults placed for it may throw (`srcs`).
pub(crate) struct Guard {
    pre: Vec<hir::Stmt>,
    /// Statements that place the defaults, run in the `try` before the call (a fill entry's:
    /// `virtual_defaults.rs`).
    inside: Vec<hir::Stmt>,
    srcs: Vec<ThrowSrc>,
}

impl Guard {
    /// The guard of a call whose defaults `inside` places, which may throw `srcs`.
    pub(crate) fn placing(inside: Vec<hir::Stmt>, srcs: Vec<ThrowSrc>) -> Self {
        Guard {
            pre: vec![],
            inside,
            srcs,
        }
    }
}

impl FnCx<'_, '_> {
    /// Is the initializer of a module-level variable of an imported module being checked?
    fn awaits_in_import(&self) -> bool {
        self.detached
            && self.owner.is_none()
            && self.outer.is_empty()
            && self.module != self.cx.root
    }

    /// `await p`: only in async bodies; `p: Promise<T>` is consumed, the value is `T`.
    pub(crate) fn await_expr(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if !self.f.is_async && self.f.yield_ty.is_some() {
            self.cx.error(
                Diagnostic::error("`await` is not allowed in a generator", span)
                    .with_note("a generator (`function*`) runs synchronously, one `next()` at a time: await the promise before calling the generator, or yield the promise for the caller to await"),
            );
        } else if !self.f.is_async && self.awaits_in_import() {
            self.cx.error(
                Diagnostic::error("top-level `await` in an imported module is not supported yet", span)
                    .with_note("only the file the program starts from may `await` at the top level; put the code in an `async` function and call it from there"),
            );
        } else if !self.f.is_async {
            self.cx.error(
                Diagnostic::error("`await` is only allowed inside async functions", span)
                    .with_note("mark the enclosing function or arrow `async`"),
            );
        }
        // `await null`: the value as the result expects it (`await_value.rs`).
        let hint = match super::await_value::nothing_lit(inner) {
            true => exp,
            false => self.hint(exp).map(|t| self.cx.ty.promise(t)),
        };
        let dropped = self.discard_at == Some(span);
        if let Some(x) = self.cleared_operand(inner, dropped) {
            let h = self.top_level_operand(span, |fx| fx.as_is_expr(x, hint, Want::Move));
            let v = self.await_cleared(h, x, exp, span);
            self.note_effect();
            return v;
        }
        // A guarded call awaited where it is made is awaited directly, as lowering embeds a
        // direct call's state: its defaults' errors are thrown at the `await`, as the rejection
        // would be (`guarded_call`), and its held arguments come first.
        let at_expr = strip(inner);
        let at = at_expr.span;
        let outer = self.awaited_call.replace(at);
        let whole = exp.filter(|t| self.cx.ty.core(*t).is_some());
        self.awaited_whole = whole.map(|t| (at, self.cx.ty.promise(t)));
        // The promise of a variable just set (`p ??= open(); await p`), not its `undefined`.
        let payloads = self.payload_spans.len();
        self.mark_value(inner, false);
        let mark = self.as_is_spans.len();
        if dropped {
            self.mark_combined(at_expr);
        }
        let h = self.top_level_operand(span, |fx| fx.expr(inner, hint, Want::Move));
        self.as_is_spans.truncate(mark);
        self.payload_spans.truncate(payloads);
        self.awaited_call = outer;
        let (pre, h) = match h.kind {
            H::Block(b) if self.split_await == Some(at) && b.value.is_some() => {
                self.split_await = None;
                let value = b.value.expect("ICE: checked");
                (b.stmts, *value)
            }
            kind => (vec![], hir::Expr { kind, ..h }),
        };
        let v = self.await_checked(h, span);
        self.note_effect();
        self.with_pre(pre, v)
    }

    /// Is `d` an async function (not a generator), whose defaults that may throw are guarded?
    pub(super) fn async_fn(&self, d: hir::DefId) -> bool {
        let f = self.cx.fn_info(d);
        f.is_async && !f.is_generator && !f.is_async_gen
    }

    /// Does `c` have a parameter whose default may throw?
    pub(super) fn throwing_default(&self, c: &Callable) -> bool {
        c.params.iter().any(|p| self.default_may_throw(p))
    }

    fn default_may_throw(&self, p: &ParamSig) -> bool {
        p.default
            .as_ref()
            .and_then(|d| self.cx.default_throws.get(&d.span))
            .is_some_and(|t| !t.is_empty())
    }

    /// Is `h`, the argument for parameter `p`, one whose default may throw and may run: `h`
    /// may be `undefined`? `ordered`: any default counts.
    pub(super) fn defaulted_arg(&mut self, h: &hir::Expr, p: &ParamSig, ordered: bool) -> bool {
        self.may_be_undefined(h) && (self.default_may_throw(p) || ordered && p.default.is_some())
    }

    fn may_be_undefined(&mut self, h: &hir::Expr) -> bool {
        h.ty == self.cx.ty.undefined()
            || self.cx.dynamic(h.ty).is_some()
            || (self.cx.ty.nothing_of(h.ty)).is_some_and(|n| n.has_undefined())
    }

    /// The call about to be checked passes its guard on ([`Self::guarded_call`]); `is_async`: it is one of an
    /// async function.
    pub(super) fn holds_args(&mut self, is_async: bool) {
        self.guard_async_defaults = is_async;
        self.order_defaults = !self.cx.scopes[self.module].is_std;
    }

    /// Can the program tell that a default of the call of `c` runs before one of the arguments `args`: one
    /// that isn't constant, of an argument that may be `undefined`, with an argument after it that may change
    /// something, or that reads what the default may have changed?
    pub(super) fn default_sees_args(&mut self, c: &Callable, args: &[hir::Expr]) -> bool {
        let changes = |s: &mut Self, h: &hir::Expr| !pure(h) && s.changes_something(h);
        let last = |s: &mut Self, sees: &mut dyn FnMut(&mut Self, &hir::Expr) -> bool| {
            (0..args.len()).rev().find(|&i| sees(s, &args[i]))
        };
        let (written, read) = (
            last(self, &mut { changes }),
            last(self, &mut Self::may_differ),
        );
        (args.iter().zip(&c.params).enumerate()).any(|(i, (h, p))| {
            let Some(d) = &p.default else { return false };
            let before = |at: Option<usize>| at.is_some_and(|at| i < at);
            (before(written) || before(read))
                && self.may_be_undefined(h)
                && !constant(d)
                && (before(written) || changes(self, d))
        })
    }

    /// May the argument `h` be another value where it is read later: a variable that isn't `const`, a field?
    fn may_differ(&mut self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Local(l, _) => !matches!(
                self.f.kinds[l.0 as usize],
                LocalKind::Const | LocalKind::Using | LocalKind::This | LocalKind::Temp
            ),
            H::Global(d) => self.cx.global(*d).is_some_and(|g| g.mutable),
            _ => !constant(h),
        }
    }

    /// Argument `h` for parameter `p` of a guarded call (`pre` is `Some`), held in a temporary
    /// first when it runs code. One whose default may run (`defaulted`: [`Self::defaulted_arg`])
    /// is held as checked (`first`), before the default is put in for `undefined`, so the
    /// default reads the temporary; any other is held converted (`!first`). `ordered`: a variable that a
    /// default may change is held too.
    pub(super) fn hoist_arg(
        &mut self,
        h: hir::Expr,
        p: &ParamSig,
        (first, defaulted, ordered): (bool, bool, bool),
        pre: &mut Option<Vec<hir::Stmt>>,
    ) -> hir::Expr {
        let Some(pre) = pre else {
            return h;
        };
        let stays = pure(&h) && !(ordered && self.may_differ(&h));
        if first != defaulted || p.mode == PassMode::BorrowMut || stays {
            return h;
        }
        let (ty, span) = (h.ty, h.span);
        let l = self.bind_temp(ARG, h, pre);
        match p.mode {
            PassMode::Owned => self.read_temp(l, ty, span),
            _ => self.mk(H::Local(l, UseMode::Borrow), ty, span),
        }
    }

    /// The guard of a call whose defaults were placed (`hoist_arg`'s temporaries in `pre`):
    /// what they throw, gathered in the frame `check_call` pushed for them.
    pub(super) fn default_guard(&mut self, pre: Vec<hir::Stmt>) -> Guard {
        let srcs = self.f.tries.pop().expect("ICE: async default frame");
        Guard {
            pre,
            inside: vec![],
            srcs,
        }
    }

    /// The type `fty` of `f.bind(…)`'s forwarder, which calls the async function `f` names
    /// with its defaults: its promise also rejects with what they throw.
    pub(super) fn bound_async_type(&mut self, f: &ast::Expr, fty: hir::TyId) -> hir::TyId {
        let ast::ExprKind::Ident(id) = &f.kind else {
            return fty;
        };
        let Some(crate::ctx::Item::Def(d)) = self.lookup_item(&id.name, id.span) else {
            return fty;
        };
        if !self.async_fn(d) {
            return fty;
        }
        let srcs: Vec<ThrowSrc> = (self.cx.fn_info(d).params.iter())
            .filter_map(|p| p.default.as_ref())
            .filter_map(|d| self.cx.default_throws.get(&d.span))
            .flatten()
            .cloned()
            .collect();
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(fty).clone()
        else {
            return fty;
        };
        let TyKind::Promise(value, err) = *self.cx.ty.kind(ret) else {
            return fty;
        };
        let Some(d) = crate::body::returns::srcs_now(self.cx, &srcs) else {
            return fty;
        };
        let err = match err == self.cx.ty.never {
            true => d,
            false => self.cx.join_errors(Some(err), Some(d)).unwrap_or(err),
        };
        let ret = self.cx.ty.promise_rejecting(value, err);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// The receiver `recv` of a guarded method call, which runs before the arguments: held
    /// first when it runs code.
    pub(super) fn hoist_receiver(
        &mut self,
        recv: hir::Expr,
        guard: &mut Option<Guard>,
    ) -> hir::Expr {
        let Some(g) = guard else {
            return recv;
        };
        if pure(&recv) {
            return recv;
        }
        let (ty, span) = (recv.ty, recv.span);
        let mut front = vec![];
        let l = self.bind_temp(ARG, recv, &mut front);
        front.append(&mut g.pre);
        g.pre = front;
        self.read_temp(l, ty, span)
    }

    /// The call `call` of an async function with its guard: the defaults' errors reject the
    /// promise it returns (see the module's documentation).
    pub(super) fn guarded_call(&mut self, call: hir::Expr, guard: Option<Guard>) -> hir::Expr {
        let Some(Guard {
            mut pre,
            inside,
            srcs,
        }) = guard
        else {
            return call;
        };
        let span = call.span;
        let TyKind::Promise(value, err) = *self.cx.ty.kind(call.ty) else {
            pre.extend(inside);
            // Not a promise (an error placeholder): the defaults throw where the call is.
            self.pass_on(srcs);
            return self.with_pre(pre, call);
        };
        if srcs.is_empty() {
            pre.extend(inside);
            if !pre.is_empty() && self.awaited_call == Some(span) {
                self.split_await = Some(span);
            }
            return self.with_pre(pre, call);
        }
        if self.awaited_call == Some(span) {
            return self.awaited_guard(call, (pre, inside, srcs), value);
        }
        let caught = self.catch_type(srcs.clone(), span);
        let never = self.cx.ty.never;
        let err = match (err == never, caught == never) {
            (_, true) => err,
            (true, false) => caught,
            (false, false) => self.cx.join_errors(Some(err), Some(caught)).unwrap_or(err),
        };
        let pty = self.cx.ty.promise_rejecting(value, err);
        let res = self.new_local(CALL, pty, true, span, LocalKind::Temp);
        pre.push(stmt(
            S::Let {
                local: res,
                init: None,
            },
            span,
        ));
        let call = self.coerce(call, pty);
        let mut body = inside;
        body.push(self.assign_to(res, pty, call, span));
        self.push_scope();
        let name = ast::Ident {
            name: CAUGHT.into(),
            span,
        };
        let e = self.declare_local(&name, caught, LocalKind::Const);
        let rejected = self.rejection(name, caught, pty, span);
        let handler = vec![self.assign_to(res, pty, rejected, span)];
        self.pop_scope();
        let kind = S::Try {
            body: Box::new(super::accessor_rmw::block(body, None, span)),
            catch: Some((Some(e), super::accessor_rmw::block(handler, None, span))),
            finally: None,
        };
        pre.push(stmt(kind, span));
        let value = self.read_temp(res, pty, span);
        self.with_pre(pre, value)
    }

    /// A guarded call awaited where it is made (`await_expr` awaits the call itself, which
    /// lowering embeds): the arguments that place defaults are computed into temporaries in a
    /// `try` first, whose `catch` awaits the rejected promise, so the error is thrown at the
    /// `await` one tick later, as the rejection would be.
    fn awaited_guard(
        &mut self,
        mut call: hir::Expr,
        (mut pre, inside, srcs): (Vec<hir::Stmt>, Vec<hir::Stmt>, Vec<ThrowSrc>),
        value: TyId,
    ) -> hir::Expr {
        let span = call.span;
        let caught = self.catch_type(srcs, span);
        let mut body = inside;
        if let H::Call { args, .. } = &mut call.kind {
            for a in args.iter_mut().filter(|a| !pure(a)) {
                let (ty, at) = (a.ty, a.span);
                let l = self.new_local(ARG, ty, true, at, LocalKind::Temp);
                pre.push(stmt(
                    S::Let {
                        local: l,
                        init: None,
                    },
                    at,
                ));
                let placed = std::mem::replace(a, self.read_temp(l, ty, at));
                body.push(self.assign_to(l, ty, placed, at));
            }
        }
        self.push_scope();
        let name = ast::Ident {
            name: CAUGHT.into(),
            span,
        };
        let e = self.declare_local(&name, caught, LocalKind::Const);
        let pty = self.cx.ty.promise_rejecting(value, caught);
        let rejected = self.rejection(name.clone(), caught, pty, span);
        let awaited = self.await_checked(rejected, span);
        // The `await` throws: the `throw` after it (never reached) says so to the checks of
        // what is initialized after the `try`.
        let again = self.read_temp(e, caught, span);
        self.throw_src(ThrowSrc::Direct(caught, span));
        let never = self.cx.ty.never;
        let again = self.mk(H::Throw(Box::new(again)), never, span);
        let handler = vec![stmt(S::Expr(awaited), span), stmt(S::Expr(again), span)];
        self.pop_scope();
        let kind = S::Try {
            body: Box::new(super::accessor_rmw::block(body, None, span)),
            catch: Some((Some(e), super::accessor_rmw::block(handler, None, span))),
            finally: None,
        };
        pre.push(stmt(kind, span));
        self.split_await = Some(span);
        self.with_pre(pre, call)
    }

    /// A promise of type `pty` rejected with the caught error `name` (the local [`CAUGHT`], of
    /// type `caught`): `(async (<default error>) => { throw <default error> })(<default error>)`.
    /// The error is passed, not captured, so the arrow holds no local of the body that makes it
    /// (a default placed in its callers: `adopt_detached`). Its `throw` keeps the location the
    /// default's own throw recorded, which lowering doesn't overwrite for this name (velt_vir
    /// `errors.rs`), so an uncaught report names the default's throw site, as for a body's.
    fn rejection(&mut self, name: ast::Ident, caught: TyId, pty: TyId, span: Span) -> hir::Expr {
        let synth = super::setters::synth;
        let thrown = ast::Stmt {
            kind: ast::StmtKind::Throw(synth(ast::ExprKind::Ident(name.clone()), span)),
            span,
        };
        let param = ast::ArrowParam {
            name: name.clone(),
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let arrow = synth(
            ast::ExprKind::Arrow {
                type_params: vec![].into(),
                params: vec![param].into(),
                ret: None,
                throws: None,
                body: ast::ArrowBody::Block(Box::new(ast::Block {
                    stmts: vec![thrown],
                    span,
                })),
                is_async: true,
            },
            span,
        );
        // Typed `(e: E) => Promise<R, E>`, as its body (a `throw`) says nothing of `R`.
        let fty = self.cx.ty.fn_ptr(vec![caught], pty);
        let f = self.expr(&arrow, Some(fty), crate::body::Want::Move);
        let arg = synth(ast::ExprKind::Ident(name), span);
        let h = self.call_value(f, std::slice::from_ref(&arg), span);
        self.coerce(h, pty)
    }

    /// `pre`, then `value`.
    fn with_pre(&mut self, pre: Vec<hir::Stmt>, value: hir::Expr) -> hir::Expr {
        if pre.is_empty() {
            return value;
        }
        let (ty, span) = (value.ty, value.span);
        let b = super::accessor_rmw::block(pre, Some(value), span);
        self.mk(H::Block(b), ty, span)
    }

    /// `l = value;`.
    fn assign_to(
        &mut self,
        l: hir::LocalId,
        ty: hir::TyId,
        value: hir::Expr,
        span: Span,
    ) -> hir::Stmt {
        let place = self.mk(H::Local(l, UseMode::BorrowMut), ty, span);
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value),
        };
        let unit = self.cx.ty.unit;
        stmt(S::Expr(self.mk(assign, unit, span)), span)
    }
}

/// Does `h` read a value without running code (a literal, a variable, a field of one)?
fn pure(h: &hir::Expr) -> bool {
    match &h.kind {
        H::Lit(_) | H::Local(..) | H::Global(_) => true,
        H::Field { base, .. } => pure(base),
        _ => false,
    }
}

/// Is the default `d` a literal, or a new list of them: the same whenever it is made?
fn constant(d: &hir::Expr) -> bool {
    match &d.kind {
        H::WrapSome(x) | H::Cast(x) | H::ToDyn { expr: x, .. } => constant(x),
        H::ArrayLit(xs) => xs.iter().all(constant),
        H::Lit(_) | H::ConstArray(_) => true,
        _ => false,
    }
}

fn stmt(kind: hir::StmtKind, span: Span) -> hir::Stmt {
    super::accessor_rmw::stmt(kind, span)
}

/// `e` without parentheses.
fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip(inner),
        _ => e,
    }
}

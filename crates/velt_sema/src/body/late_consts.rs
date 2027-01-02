//! `const`s and `let`s that closures in their own initializer use (#750, #7461, https://veltlang.com/docs/reference/functions/
//! "A closure using the constant it initializes"): `const app: App = { use(p) { p(app); return
//! app; } }`, `const effectFn: Subscriber = () => { … effectFn.flags … }`.
//!
//! The closure is created before the constant has its value, so it captures the variable, not
//! a value: the constant is declared before its initializer (with the annotated type, or the
//! type a trial check of the initializer gives), left unassigned, and assigned once the
//! initializer has run. A closure that keeps the capture assigns it after the capture, so the
//! variable lives in a shared cell (`crate::ownership::cells`), which the closure reads when it
//! runs, as in JavaScript. When the initializer may run code (a call: `make(() => x)`), a hidden
//! flag (`<ready x>`, also captured) is set after the assignment; a closure reading the constant
//! checks it and throws JavaScript's `ReferenceError` (`Cannot access 'x' before
//! initialization`, which a `catch` takes) while the initializer is still running (the temporal
//! dead zone): a value read right before it, a use in place at the start of its statement (of an
//! expression-bodied arrow's body) or of the part of it that may not run (`late_arms`). An
//! initializer that only creates values (the closure itself, an object literal:
//! `forward_consts::inert`) runs none of them early, and has no flag, so the closures throw
//! nothing for it. Closures created inside such a
//! closure capture the cells by value too (`FnCx::capture_modes`, `crate::moves`), so they all
//! share them. Closures created once the constant is assigned capture its value as usual.
//! A `let` works the same way, with a `let`'s type (a literal's is widened, a function's throws
//! what is assigned later); its cell is also what makes a later assignment seen by the closure.
//!
//! An object that holds a closure capturing the object is a reference cycle, which counting
//! does not free: one object per such constant created stays allocated (documented in
//! https://veltlang.com/docs/reference/functions/).

use rustc_hash::FxHashMap;

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, TyId, UseMode};

/// A frame's part in late `const`s.
#[derive(Clone, Debug, Default)]
pub(crate) struct LateFrame {
    /// The late `const`s this frame declares whose initializer is running, with their flags
    /// (none where no closure can run before the assignment, `forward_consts`).
    pub pending: FxHashMap<LocalId, Option<LocalId>>,
    /// This frame's captures of a late `const` made while its initializer ran, with this
    /// frame's capture of the flag.
    pub caps: FxHashMap<LocalId, Option<LocalId>>,
    /// The flags the statement being checked reads a late `const` through (checked before it),
    /// with what a read before the assignment does: throw the `ReferenceError`, or stop with it.
    pub checks: Vec<(LocalId, hir::Expr)>,
    /// The constants declared before their declaration (`forward_consts`), with their flags,
    /// by name span.
    pub forward: FxHashMap<Span, (LocalId, Option<LocalId>)>,
}

/// The name of the flag of late `const` `name` (no source can spell it).
fn flag_name(name: &str) -> String {
    format!("<ready {name}>")
}

/// Does a closure (arrow, function expression, object literal method) in `e` name `name`?
pub(super) fn closure_uses(e: &ast::Expr, name: &str) -> bool {
    use crate::nested_closures::scan::{expr_takes, fn_takes};
    let found = match &e.kind {
        ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => expr_takes(e, name),
        ast::ExprKind::Object(props) | ast::ExprKind::StructLit { props, .. } => {
            props.iter().any(|p| match p {
                ast::ObjectProp::Method(d) => fn_takes(d, name),
                _ => false,
            })
        }
        _ => false,
    };
    if found {
        return true;
    }
    if matches!(
        e.kind,
        ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_)
    ) {
        return false;
    }
    let mut any = false;
    crate::ast_walk::children(e, &mut |c| any = any || closure_uses(c, name));
    any
}

impl FnCx<'_, '_> {
    /// `const name[: ann] = init;` or a `let` whose initializer has a closure using `name`:
    /// declared before the initializer and assigned after it (module docs). False when it is no
    /// such variable.
    pub(super) fn late_const_decl(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        if self.forward_const_decl(v, name, span, out) {
            return true;
        }
        let Some(e) = v.init.as_ref() else {
            return false;
        };
        let kind = match v.kind {
            ast::VarKind::Const => LocalKind::Const,
            ast::VarKind::Let => LocalKind::Let,
            ast::VarKind::Using | ast::VarKind::AwaitUsing => return false,
        };
        if !self.arrow_scans.late_const(e, &name.name) {
            return false;
        }
        let ty = match ann.or_else(|| self.late_cast_ty(e)) {
            Some(t) => t,
            None => self.late_trial_ty(v, name, e),
        };
        // `let f = () => … f …`: assigning a function that throws makes `f` throw, as for any
        // other `let` (`throws::fn_types`).
        let site = match (kind, &v.ty) {
            (LocalKind::Let, None) => {
                let t = self.cx.untyped_let_site(ty, name.span, self.module);
                Some((t, self.cx.site_in(name.span, t)))
            }
            (LocalKind::Let, Some(w)) => Some((ty, self.cx.site_in(w.span, ty).or(Some(w.span)))),
            _ => None,
        };
        let ty = site.map_or(ty, |(t, _)| t);
        // An initializer that only creates values (`() => … self …`, an object literal) runs no
        // closure before the assignment: no flag, and no check at the reads.
        let flagged = !super::forward_consts::inert(e);
        let (local, flag) = self.declare_late(name, ty, (span, kind), flagged, out);
        let h = match site {
            Some((_, at)) => self.stored_into(at, |s| s.expr_coerce(e, ty, Want::Move)),
            None => self.expr_coerce(e, ty, Want::Move),
        };
        self.f.late.pending.remove(&local);
        self.assign_late(local, flag, ty, h, name.span, span, out);
        true
    }

    /// Late `const` `name` of type `ty` (a `let` with `kind`) and its flag when `flagged`,
    /// declared unassigned (in `out`, at `span`) with its initializer running.
    pub(super) fn declare_late(
        &mut self,
        name: &ast::Ident,
        ty: TyId,
        (span, kind): (Span, LocalKind),
        flagged: bool,
        out: &mut Vec<hir::Stmt>,
    ) -> (LocalId, Option<LocalId>) {
        let bool_ = self.cx.ty.bool_;
        let flag = flagged.then(|| {
            let flag = self.new_local(
                &flag_name(&name.name),
                bool_,
                true,
                name.span,
                LocalKind::Let,
            );
            let scope = self.f.scopes.last_mut().expect("ICE: no scope");
            scope.names.insert(flag_name(&name.name), flag);
            let no = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, name.span);
            Self::push(
                out,
                S::Let {
                    local: flag,
                    init: Some(no),
                },
                span,
            );
            flag
        });
        let local = self.declare_local(name, ty, kind);
        self.cx.note_place(|p| p.late_consts.push(name.span));
        self.f.late.pending.insert(local, flag);
        self.f.unset_lets.insert(local);
        Self::push(out, S::Let { local, init: None }, span);
        (local, flag)
    }

    /// The assignments of late `const` `local` (of type `ty`) to `h` and of its flag, once its
    /// initializer ran (`at`: the name's span).
    #[allow(clippy::too_many_arguments)] // the constant, its flag, its value and the spans
    pub(super) fn assign_late(
        &mut self,
        local: LocalId,
        flag: Option<LocalId>,
        ty: TyId,
        h: hir::Expr,
        at: Span,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let bool_ = self.cx.ty.bool_;
        let unit = self.cx.ty.unit;
        let ready = flag.map(|f| (f, bool_, self.mk(H::Lit(hir::Lit::Bool(true)), bool_, at)));
        for (l, t, value) in std::iter::once((local, ty, h)).chain(ready) {
            let place = self.mk(H::Local(l, UseMode::BorrowMut), t, at);
            let assign = H::Assign {
                place: Box::new(place),
                value: Box::new(value),
            };
            let assign = self.mk(assign, unit, span);
            Self::push(out, S::Expr(assign), span);
        }
    }

    /// The type a late `const`'s initializer asserts (`const invoker = function (e) { …
    /// invoker.value(e) … } as Invoker`): its written type, as in TypeScript, without a trial of
    /// the initializer (which would report a type another error left incomplete). `None` for
    /// another initializer, `as const`, or a type that doesn't resolve (reported where the cast
    /// is checked).
    fn late_cast_ty(&mut self, e: &ast::Expr) -> Option<TyId> {
        let mut e = e;
        while let ast::ExprKind::Paren(inner) = &e.kind {
            e = inner;
        }
        let ast::ExprKind::Cast { ty, .. } = &e.kind else {
            return None;
        };
        if super::expr::member::is_as_const(ty) {
            return None;
        }
        let diags = self.cx.diags.len();
        let t = self.resolve(ty);
        let failed = self.cx.diags.len() > diags || self.cx.ty.has_error(t);
        self.cx.diags.truncate(diags);
        (!failed).then_some(t)
    }

    /// The type of late `const` `name`'s initializer `e`, checked as a trial (rolled back)
    /// with `name` of the error type; reported when it depends on `name` itself.
    fn late_trial_ty(&mut self, v: &ast::VarDecl, name: &ast::Ident, e: &ast::Expr) -> TyId {
        let mark = super::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let (err, defs) = (self.cx.ty.error, self.cx.info.len());
        self.push_scope();
        self.declare_local(name, err, LocalKind::Const);
        let h = match v.kind {
            // Wider than a constant's: `let s = pick(() => s, "a")` is a `string`.
            ast::VarKind::Let => self.untyped_init(v, e, name),
            _ => self.expr(e, None, Want::Move),
        };
        // Before the rollback: the methods of an object literal are the trial's definitions.
        let incomplete = self.incomplete_ty(h.ty, defs, 0);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        if incomplete {
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "type annotation needed for `{}`: a closure in its initializer uses it",
                        name.name
                    ),
                    name.span,
                )
                .with_note(format!(
                    "write its type, e.g. `{} {}: T = …`",
                    v.kind.keyword(),
                    name.name
                )),
            );
        }
        h.ty
    }

    /// Does `t` mention the error type, also in the fields and methods of the object types
    /// it names (an object literal method returning the constant without a result type)? Not in those
    /// of a class the trial didn't make, one before `defs`: a result there that isn't worked out yet is
    /// the class's own, and is when it is asked for.
    pub(super) fn incomplete_ty(&self, t: TyId, defs: usize, depth: u32) -> bool {
        if self.cx.ty.has_error(t) {
            return true;
        }
        if depth > 3 {
            return false;
        }
        let mut adts = vec![];
        self.cx.ty.visit(t, &mut |k| {
            if let hir::TyKind::Adt(d, _) = k {
                adts.push(*d);
            }
        });
        adts.into_iter().any(|d| {
            let Some(a) = self.cx.adt(d) else {
                return false;
            };
            if a.kind == hir::AdtKind::Class && (d.0 as usize) < defs {
                return false;
            }
            let field = (a.fields.iter()).any(|f| self.incomplete_ty(f.ty, defs, depth + 1));
            field
                || a.methods.values().any(|m| {
                    self.cx.try_fn(m.def).is_some_and(|f| {
                        self.incomplete_ty(f.ret, defs, depth + 1)
                            || (f.params.iter()).any(|p| self.incomplete_ty(p.ty, defs, depth + 1))
                    })
                })
        })
    }

    /// Local `inner` of this frame, captured from frame `j`'s `outer` (or the current frame's
    /// own local when `j` is `None`), was just looked up as `name`: when it is a late `const`
    /// whose initializer is running, its flag is captured too, and this statement checks it.
    pub(super) fn late_lookup(
        &mut self,
        j: Option<usize>,
        outer: LocalId,
        inner: LocalId,
        name: &str,
        span: Span,
    ) {
        if let Some(&flag) = self.f.late.caps.get(&inner) {
            if let Some(flag) = flag {
                self.late_check(flag, name, span);
            }
            return;
        }
        let Some(j) = j else { return };
        let fr = &self.outer[j];
        let Some(&flagged) = fr
            .late
            .pending
            .get(&outer)
            .or_else(|| fr.late.caps.get(&outer))
        else {
            return;
        };
        let fname = flag_name(name);
        let flag = match flagged {
            Some(_) => match self.lookup_local(&fname, span) {
                Some(f) => Some(f),
                None => return,
            },
            None => None,
        };
        // Every closure frame in between captured it (and the flag): their reads check too,
        // and the closures created in them share the cells (`crate::moves`, by span).
        let mut spans = vec![];
        for f in &mut self.outer[j + 1..] {
            let lookup = |n: &str| f.scopes.iter().rev().find_map(|s| s.names.get(n).copied());
            let Some(x) = lookup(name) else { continue };
            let r = flag.and_then(|_| lookup(&fname));
            if flag.is_some() && r.is_none() {
                continue;
            }
            f.late.caps.insert(x, r);
            spans.push(f.locals[x.0 as usize].span);
            spans.extend(r.map(|r| f.locals[r.0 as usize].span));
        }
        spans.push(self.f.locals[inner.0 as usize].span);
        spans.extend(flag.map(|f| self.f.locals[f.0 as usize].span));
        self.cx.note_place(|p| p.late_consts.extend(spans));
        self.f.late.caps.insert(inner, flag);
        if let Some(flag) = flag {
            self.late_check(flag, name, span);
        }
    }

    /// `e`, a read of a local whose lookup added checks from `from` on (`late_lookup`): a
    /// value read checks right before it, so a read on a path that does not run checks
    /// nothing (`ready ? x : 1`); other reads leave the checks to their statement.
    pub(crate) fn late_checked_read(&mut self, e: hir::Expr, from: usize) -> hir::Expr {
        let value = matches!(e.kind, H::Local(_, UseMode::Copy | UseMode::Move));
        if !value || self.f.late.checks.len() <= from {
            return e;
        }
        let checks = self.f.late.checks.split_off(from);
        let stmts = self.late_check_stmts(checks, e.span);
        let (ty, span) = (e.ty, e.span);
        let block = hir::Block {
            stmts,
            value: Some(Box::new(e)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// A check of `flag` for the statement being checked, which reads late `const` `name` at
    /// `span`. The `throw` is checked here, in the frame and `try` the read is in, so the
    /// function throws the `ReferenceError` and a `catch` around the read takes it. In a closure
    /// whose function type allows no `ReferenceError`, outside a `catch` of its own, the error
    /// could only be uncaught: the check stops the program with it there.
    fn late_check(&mut self, flag: LocalId, name: &str, span: Span) {
        if self.f.late.checks.iter().any(|(f, _)| *f == flag) {
            return;
        }
        let msg = format!("Cannot access '{name}' before initialization");
        // Or one checked again with the constant's reads stopping (`throws::tdz_stops`).
        let decl = self.flag_decl(flag);
        let stopped = decl.is_some_and(|d| self.cx.tdz_stops(d));
        let stop = if (self.f.tdz_kept || stopped) && self.f.catch_depth == 0 {
            let msg = self.str_lit(&format!("ReferenceError: {msg}"), span);
            let never = self.cx.ty.never;
            self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span)
        } else {
            if let Some(d) = decl {
                self.tdz_thrown.insert(d);
                self.cx.fn_sites.tdz_thrown.insert(d);
                self.cx.fn_sites.tdz_reads.insert(span, d);
            }
            self.throw_reference_error(msg, span)
        };
        self.f.late.checks.push((flag, stop));
    }

    /// Where the late `const` whose flag this frame reads as `flag` is declared (its name's
    /// span): the flag's own local in the frame declaring it, through the captures of the
    /// closures in between.
    fn flag_decl(&self, flag: LocalId) -> Option<Span> {
        let mut l = flag;
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return f.locals.get(l.0 as usize).map(|d| d.span),
            }
        }
        None
    }

    /// Does error type `t` (a closure's function type's) leave out a `ReferenceError`? Not when
    /// it is inferred from what is stored into it.
    pub(crate) fn allows_no_reference_error(&mut self, t: TyId) -> bool {
        if self.cx.mentions_err_var(t) {
            return false;
        }
        let Some(d) = self.cx.prelude_adt("ReferenceError") else {
            return false;
        };
        let re = self.cx.ty.intern(hir::TyKind::Adt(d, vec![]));
        self.cx.error_outside(Some(t), Some(re)).is_some()
    }

    /// The checks of `checks` as statements (module docs).
    pub(crate) fn late_check_stmts(
        &self,
        checks: Vec<(LocalId, hir::Expr)>,
        span: Span,
    ) -> Vec<hir::Stmt> {
        let bool_ = self.cx.ty.bool_;
        checks
            .into_iter()
            .map(|(flag, throw)| {
                let r = self.mk(H::Local(flag, UseMode::Copy), bool_, span);
                let cond = self.mk(
                    H::Unary {
                        op: hir::UnOp::Not,
                        expr: Box::new(r),
                    },
                    bool_,
                    span,
                );
                let then = hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: S::Expr(throw),
                        span,
                    }],
                    value: None,
                    span,
                };
                hir::Stmt {
                    kind: S::If {
                        cond: Box::new(cond),
                        then,
                        els: None,
                    },
                    span,
                }
            })
            .collect()
    }
}

//! Name expressions: locals (narrowed `T | null` locals read as `UnwrapSome`, union locals
//! narrowed to one member as `UnwrapVariant`, locals narrowed to a subclass by `instanceof` as
//! `Downcast`), `this`, module
//! constants (`Global`) and named functions used as values (`FnRef`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{self, DefId, ExprKind as H, LocalId, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    pub(crate) fn local_expr(&mut self, l: LocalId, want: Want, span: Span) -> hir::Expr {
        self.note_refused_read(l, span);
        if want != Want::BorrowMut {
            self.note_trusted_read(l, span);
        }
        let ty = self.local_ty(l);
        // A `weak` local reads its target, never narrowed (`body::weak_locals`).
        if self.is_weak_local(l) {
            return self.weak_local_read(l, ty, span);
        }
        if want != Want::BorrowMut && self.narrowed_to_nothing(l) {
            // No member is left (e.g. in the `default` of an exhaustive `switch`): the read
            // has type `never`, as in TS (`const _x: never = s;`).
            let msg = self.str_lit("unreachable: a value narrowed to `never` was read", span);
            let never = self.cx.ty.never;
            return self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
        }
        // A narrowed `T | null | undefined` reads as its `T` (both nothings ruled out).
        let payload = self.present_payload(ty).filter(|_| self.is_narrowed(l));
        // A variable that a closure assigns is checked again where it is used, and read as it
        // is where a test checks it (`closure_assigned`).
        let reassigned = self.closure_assignment(l).is_some() || self.is_checked_copy(l);
        if reassigned
            && want != Want::BorrowMut
            && self.raw_read != Some(span)
            && !self.is_narrowed(l)
            && self.is_late_let(l)
        {
            return self.late_let_read(l, ty, want, span);
        }
        if payload.is_some() && reassigned {
            if self.raw_read == Some(span) {
                let mode = self.use_mode(ty, want);
                return self.mk(H::Local(l, mode), ty, span);
            }
            return self.checked_narrowed_read(l, ty, want, span);
        }
        if payload.is_none()
            && !reassigned
            && self.is_three_state(ty)
            && self.excludes(l, crate::hir::Nothing::Undefined)
        {
            // `x !== undefined` on a `T | null | undefined`: its `T | null`.
            let mid = self
                .cx
                .ty
                .opt_payload(ty)
                .expect("ICE: option without a payload");
            let base = self.mk(H::Local(l, UseMode::Borrow), ty, span);
            let mode = self.use_mode(mid, want);
            return self.mk(H::UnwrapSome(Box::new(base), mode), mid, span);
        }
        if payload.is_none()
            && !reassigned
            && want != Want::BorrowMut
            && self.is_three_state(ty)
            && self.excludes(l, crate::hir::Nothing::Null)
        {
            // `x !== null` on a `T | null | undefined`: its `T | undefined` (#1218).
            let mode = self.use_mode(ty, want);
            let base = self.mk(H::Local(l, mode), ty, span);
            return self.three_state_without_null(base, want == Want::Move);
        }
        let mut member = self.narrowed_member(l, payload.unwrap_or(ty), payload.is_some());
        // The object of a member read: a union that may hold a view stays the union (narrowed),
        // whose reads give the view an arm of its own (`union_view`).
        if std::mem::take(&mut self.view_receiver)
            && member.is_some()
            && self.cx.union_view(payload.unwrap_or(ty)).is_some()
        {
            member = None;
        }
        if member.is_none() {
            if let Some(e) = self.union_narrowed_to_class(l, ty, payload, want, span) {
                return e;
            }
        }
        if payload.is_none() && member.is_none() {
            let mode = self.use_mode(ty, want);
            if mode == UseMode::Move && self.shares_in_catch(ty) {
                let e = self.mk(H::Local(l, UseMode::Borrow), ty, span);
                return self.intrinsic(hir::Intrinsic::Share, vec![e], ty, span);
            }
            let e = self.mk(H::Local(l, mode), ty, span);
            return self.downcast_narrowed(l, e);
        }
        let base_mode = if want == Want::BorrowMut {
            UseMode::BorrowMut
        } else {
            UseMode::Borrow
        };
        let mut e = self.mk(H::Local(l, base_mode), ty, span);
        if let Some(p) = payload {
            let mode = match member {
                Some(_) => base_mode,
                None => self.use_mode(p, want),
            };
            e = self.unwrap_present(e, mode, span);
            if member.is_none() {
                return self.downcast_narrowed(l, e);
            }
        }
        if let (Some((variant, m)), None) = (member, payload) {
            // A checked copy of a `typeof`-narrowed field (`checked_copies`).
            if self.is_checked_copy(l) {
                return self.checked_member_read(l, variant, m, span);
            }
        }
        if let Some((variant, m)) = member {
            if self.holds_assigned_member(l) {
                self.cx.union_view_safe(span);
            }
            let mode = self.use_mode(m, want);
            let kind = H::UnwrapVariant {
                expr: Box::new(e),
                variant,
                mode,
            };
            e = self.mk(kind, m, span);
        }
        self.downcast_narrowed(l, e)
    }

    /// Is `exp` (or its payload, for `U | null`) a union of the family of union local `l`'s
    /// (or its payload's), which may hold a view (`crate::union_views`)?
    fn view_union_expected(&mut self, l: LocalId, exp: TyId) -> bool {
        let ty = self.local_ty(l);
        let u = self.cx.ty.core(ty).unwrap_or(ty);
        let x = self.cx.ty.core(exp).unwrap_or(exp);
        self.cx.union_view(u).is_some() && self.cx.same_view_family(u, x)
    }

    /// A union local `l` (of type `ty`, `T | null` narrowed to `payload`) that `instanceof`
    /// narrowed to a class every member it can still hold is, or is a base of: read as that
    /// class (`catch (e)` on `Error | MyErr`, then `e instanceof MyErr`).
    fn union_narrowed_to_class(
        &mut self,
        l: LocalId,
        ty: TyId,
        payload: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let target = self.narrowed_class(l)?;
        if let Some(h) = self.dom_narrowed_read(target, span) {
            return Some(h);
        }
        let u = payload.unwrap_or(ty);
        self.cx.union_def(u)?;
        if payload.is_none() && self.cx.ty.opt_payload(ty).is_some() {
            return None;
        }
        let mode = self.use_mode(ty, want);
        let mut e = self.mk(H::Local(l, mode), ty, span);
        if let Some(p) = payload {
            let base = self.mk(H::Local(l, UseMode::Borrow), ty, span);
            let inner = self.use_mode(p, want);
            e = self.unwrap_present(base, inner, span);
        }
        self.union_downcast(e, target).ok()
    }

    /// The read `e` of local `l` as the subclass `l` is narrowed to by `instanceof`, when `e`
    /// is of a base class of it or an interface type (not, say, a union of several members).
    pub(crate) fn downcast_narrowed(&mut self, l: LocalId, e: hir::Expr) -> hir::Expr {
        let Some(target) = self.narrowed_class(l) else {
            return e;
        };
        if self.dynamic_raw == Some(e.span) && self.cx.dynamic(e.ty).is_some() {
            return e; // `x as T` converts the value held (`member::type_assertion`)
        }
        if let Some(h) = self.dom_narrowed_read(target, e.span) {
            return h;
        }
        if e.ty == self.cx.ty.str_ {
            // A predicate `s is "left" | "right"` (`predicates`): the literal the string is.
            let span = e.span;
            return (self.literal_union_cast(e, target, span)).unwrap_or_else(|e| e);
        }
        if self.cx.dynamic(target) == Some(crate::any::Dynamic::Any) && self.per_instance(e.ty) {
            // `Array.isArray(x)` on a value of a type parameter: the value, as an `any`.
            return self.generic_as_any(e).unwrap_or_else(|e| e);
        }
        if !self.downcast_applies(e.ty, target) {
            // `typeof x === "string"` on a `T | string` (`typeof_facts`).
            return self.open_view(l, e, target).unwrap_or_else(|e| e);
        }
        let span = e.span;
        if e.ty == target {
            // `instanceof` of a generic class on an `any`: it stays an `any`.
            return e;
        }
        if self.cx.dynamic(e.ty).is_some() && self.cx.class_of(target).is_none() {
            // `typeof x === "number"` on an `any`: the value it holds, checked (crate::any).
            let share = self.share_if_place(e);
            return self.intrinsic(hir::Intrinsic::AnyTo, vec![share], target, span);
        }
        self.mk(H::Downcast(Box::new(e)), target, span)
    }

    /// Does a value of type `from` read as the subclass `to` it is narrowed to (`from` is a
    /// base class of `to`, or an interface type)?
    pub(crate) fn downcast_applies(&self, from: TyId, to: TyId) -> bool {
        match (self.cx.class_of(from), self.cx.class_of(to)) {
            (Some((f, _)), Some((t, _))) => f != t && self.cx.class_extends(t, f),
            _ => matches!(self.cx.ty.kind(from), TyKind::Dyn(..)),
        }
    }

    /// Has flow narrowing ruled out every member of union local `l` (and `null`)?
    pub(super) fn narrowed_to_nothing(&self, l: LocalId) -> bool {
        let nullable = self.cx.ty.opt_payload(self.local_ty(l)).is_some();
        self.allowed_members(l).is_some_and(|vs| vs.is_empty())
            && (!nullable || self.is_narrowed(l))
    }

    /// The one member (variant, type) union local `l` is narrowed to, if any (`u`: the union,
    /// the payload of `l`'s type when `unwrapped`).
    fn narrowed_member(&mut self, l: LocalId, u: TyId, unwrapped: bool) -> Option<(u32, TyId)> {
        let nullable = self.cx.ty.opt_payload(self.local_ty(l)).is_some();
        if nullable && !unwrapped {
            return None;
        }
        let members = self.cx.union_members(u)?;
        match self.allowed_members(l)?.as_slice() {
            [v] => Some((*v, members[*v as usize])),
            _ => None,
        }
    }

    pub(crate) fn this_expr(&mut self, want: Want, span: Span) -> hir::Expr {
        if self.this_before_super() {
            self.cx.err(
                "'super' must be called before accessing 'this' in the constructor of a derived class",
                span,
            );
            return self.error_expr(span);
        }
        if self.static_this.is_some() && self.lookup_local("this", span).is_none() {
            self.cx.error(
                Diagnostic::error(
                    "`this` in a static method can only be used to call or read its class's static members",
                    span,
                )
                .with_note("`this` is the class the method was called on: use `this.f()` or `this.NAME`"),
            );
            return self.error_expr(span);
        }
        match self.lookup_local("this", span) {
            Some(l) => {
                self.rec_local(span, l);
                self.local_expr(l, want, span)
            }
            None if self.generic_arrow => {
                self.cx.error(
                    Diagnostic::error("`this` cannot be used in a generic arrow function", span)
                        .with_note("a local generic arrow function is a generic function nested in this one: it cannot use `this` or the local variables of enclosing functions")
                        .with_note("pass the value it needs as a parameter, or drop the type parameters to make it a closure"),
                );
                self.error_expr(span)
            }
            None => {
                if let Some((t, _)) = self.this_primitive {
                    // In a static of `extend f64`: only `this.f()` / `this.f` (`primitive_statics`).
                    self.cx.error(
                        Diagnostic::error(
                            format!("`this` in a static method of `extend {t}` can only call or read its statics"),
                            span,
                        )
                        .with_note(format!("write `this.f()` or `{t}.f()`")),
                    );
                    return self.error_expr(span);
                }
                self.cx.err(
                    "`this` is only available inside methods and constructors",
                    span,
                );
                self.error_expr(span)
            }
        }
    }

    pub(crate) fn ident_expr(
        &mut self,
        id: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
    ) -> hir::Expr {
        if self.untyped_use(id, false) {
            return self.error_expr(id.span);
        }
        let checks = self.f.late.checks.len();
        if let Some(l) = self.lookup_local(&id.name, id.span) {
            self.rec_local(id.span, l);
            // A narrowed union that may hold a view, where a union of its family is expected:
            // the union itself, as for the object of a member read (no member view).
            if exp.is_some_and(|x| self.view_union_expected(l, x)) {
                self.view_receiver = true;
            }
            let e = match self.checked_copy_read(l, exp, want, id.span) {
                Some(e) => e,
                None => self.local_expr(l, want, id.span),
            };
            let e = match exp {
                Some(x) if want != Want::BorrowMut => self.literal_read(l, e, x),
                _ => e,
            };
            self.view_receiver = false;
            return self.late_checked_read(e, checks);
        }
        if let Some(h) = self.browser_global_read(id) {
            // A `lib.dom` value whose type the prelude has (`Node.ELEMENT_NODE`).
            return h;
        }
        match self.lookup_item(&id.name, id.span) {
            Some(Item::Def(d)) => return self.def_value(d, id, exp, want),
            Some(Item::Alias(_)) => {
                self.cx
                    .err(format!("`{}` is a type, not a value", id.name), id.span);
                return self.error_expr(id.span);
            }
            None => {}
        }
        if self.is_namespace(&id.name) {
            self.cx.err(
                format!(
                    "`{}` is a namespace import: use its exported members, like `{}.name`",
                    id.name, id.name
                ),
                id.span,
            );
            return self.error_expr(id.span);
        }
        match crate::global_this::global_spelling(&id.name) {
            "console" | "process" | "panic" | "Math" | "spawn" | "sleep" | "yieldNow"
            | "Promise" | "performance" | "Date" => {
                self.cx.err(
                    format!(
                        "`{}` can only be used in a call like `console.log(...)`",
                        id.name
                    ),
                    id.span,
                );
            }
            "globalThis" => {
                self.cx.error(
                    velt_common::Diagnostic::error(
                        "`globalThis` as a value is not supported yet",
                        id.span,
                    )
                    .with_note("Velt has `globalThis` as a bag of typed properties: read and write one with a type assertion, `(globalThis as { K?: T }).K`, or `Object.defineProperty(globalThis, \"K\", { value })`"),
                );
            }
            _ => match self.browser_global_read(id) {
                Some(h) => return h,
                None => self.unknown_name(id),
            },
        }
        self.error_expr(id.span)
    }

    /// "cannot find `x`", or — inside a nested declaration — that `x` is a local of an
    /// enclosing function (nested functions do not capture).
    pub(crate) fn unknown_name(&mut self, id: &ast::Ident) {
        if self.early_reads.contains(&id.span) {
            return; // a read before the name's later declaration, reported as such
        }
        if id.name.starts_with(crate::global_this::PREFIX) {
            return; // a property of `globalThis` no site gives a type: reported by the rewrite
        }
        if self.hidden_global_unsupported(id) {
            return;
        }
        if self.unknown_namespace_member(&id.name, id.span) {
            return;
        }
        if self.fn_expr_self_ref(&id.name, id.span) {
            return;
        }
        if !self.enclosing_locals.contains(&id.name) {
            let msg = format!("cannot find `{}` in this scope", id.name);
            self.cx.not_found(msg, &id.name, id.span);
            return;
        }
        if self.in_kept_nested() {
            return; // reported by `nested_closures` (recursion, or a use before a local)
        }
        if self.generic_arrow {
            self.cx.error(
                Diagnostic::error(
                    format!("`{}` cannot be captured by a generic arrow function", id.name),
                    id.span,
                )
                .with_note("a local generic arrow function is a generic function nested in this one: it cannot use the local variables of enclosing functions")
                .with_note(format!("pass `{}` as a parameter, or drop the type parameters to make it a closure", id.name)),
            );
            return;
        }
        self.cx.error(
            Diagnostic::error(
                format!("`{}` cannot be captured by a nested function", id.name),
                id.span,
            )
            .with_note("nested declarations cannot use the local variables of enclosing functions")
            .with_note("use an arrow function instead: `const f = (...) => { ... };`"),
        );
    }

    /// Checking a capturing nested function `nested_closures` reported and left a declaration.
    fn in_kept_nested(&self) -> bool {
        !self.cx.kept_nested.is_empty()
            && self
                .body_def
                .is_some_and(|d| self.cx.kept_nested.contains(&self.cx.fn_info(d).name_span))
    }

    pub(super) fn def_value(
        &mut self,
        d: DefId,
        id: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
    ) -> hir::Expr {
        let span = id.span;
        match &self.cx.info[d.0 as usize] {
            DefInfo::Fn(_) => {
                if self.cx.has_overloads {
                    if let Some(h) = self.overload_set_value(id, exp, want) {
                        return h;
                    }
                    if let Some(h) = self.overloaded_fn_value(id, exp) {
                        return h;
                    }
                }
                if let Some(h) = self.this_fn_value(d, &id.name, exp, span) {
                    return h;
                }
                self.fn_ref(d, id, exp)
            }
            // `const N = 4;` stands for its literal, as TS types it `4`: `i < N` with `i: i64`
            // compares integers, `N / 3` divides numbers.
            DefInfo::Global(g)
                if !g.mutable
                    && g.src.ann.is_none()
                    && g.src.init.is_some_and(super::member::untyped_int) =>
            {
                let stored = g.stored;
                let init = g.src.init.expect("ICE: checked above");
                let h = self.expr(init, exp, want);
                let lit = self.literal_at(h, span);
                match stored {
                    true => self.after_slot_check(d, lit, span),
                    false => lit,
                }
            }
            // A C variable: read from C memory at each use, so never narrowed.
            DefInfo::Global(g) if g.src.c_global.is_some() => self.global_read(d, want, span),
            DefInfo::Global(_) => match self
                .named_generic_instance(d, id, exp)
                .or_else(|| self.narrowed_global(d, exp, want, span))
            {
                Some(h) => h,
                None => self.global_read(d, want, span),
            },
            DefInfo::Adt(_)
                if self
                    .cx
                    .adt(d)
                    .is_some_and(|a| a.kind == hir::AdtKind::Class) =>
            {
                self.class_value(d, id, exp, want)
                    .unwrap_or_else(|| self.error_expr(span))
            }
            _ => {
                self.cx
                    .err(format!("`{}` is a type, not a value", id.name), span);
                self.error_expr(span)
            }
        }
    }

    /// `lit`, the value of module constant `d` that a function made above its declaration reads
    /// (a module state slot, #1438), after a read of the slot: before the declaration ran, that
    /// read throws Node's `ReferenceError`.
    fn after_slot_check(&mut self, d: DefId, lit: hir::Expr, span: Span) -> hir::Expr {
        crate::body::driver::ensure_global(self.cx, d);
        let ty = self.cx.global(d).map_or(self.cx.ty.error, |g| g.ty);
        let read = self.mk(H::Global(d), ty, span);
        let ty = lit.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(read),
                span,
            }],
            value: Some(Box::new(lit)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    pub(crate) fn global_read(&mut self, d: DefId, want: Want, span: Span) -> hir::Expr {
        crate::body::driver::ensure_global(self.cx, d);
        let g = self.cx.global(d).expect("ICE: global");
        if g.src.c_global.is_some() {
            let name = g.name.clone();
            self.check_unsafe_c_global(&name, span);
            return self.mk(H::Global(d), g_ty(self.cx, d), span);
        }
        let g = self.cx.global(d).expect("ICE: global");
        let (ty, mutable) = (g.ty, g.stored);
        if g.weak {
            return self.weak_global_read(d, ty, span);
        }
        // A constant whose value is taken over is the one object Node evaluates once.
        // A tuple is one too, though a tuple of primitives is Copy (#5033).
        let tuple = matches!(self.cx.ty.kind(ty), TyKind::Tuple(_));
        let taken = want == Want::Move && (!self.cx.is_copy(ty) || tuple) && ty != self.cx.ty.str_;
        let shared_fn = taken && crate::body::pure_init::shares_on_move(self.cx, d);
        if mutable || (taken && !shared_fn && crate::kept_consts::keep(self.cx, d)) {
            let read = self.mk(H::Global(d), ty, span);
            if want == Want::Move && !self.cx.is_copy(ty) {
                // Another reference to the value the module state keeps, as JS aliases it.
                return self.intrinsic(hir::Intrinsic::Share, vec![read], ty, span);
            }
            return read;
        }
        if want == Want::Move && crate::body::pure_init::shares_on_move(self.cx, d) {
            // A function computed at each use: another reference to it is owned.
            let read = self.mk(H::Global(d), ty, span);
            return self.intrinsic(hir::Intrinsic::Share, vec![read], ty, span);
        }
        if want == Want::Move {
            let name = self.cx.global(d).map(|g| g.name.clone());
            self.moved_out_of_const(d, ty, span, name);
        }
        self.mk(H::Global(d), ty, span)
    }

    /// Module constant `d`, evaluated at each use, taken over by value (`const v = K`, and
    /// through `!` or `??`: `const v = K!`, `let v = K ?? d`, or a part: `const a = N.a`), when
    /// its value is not copied, as a string or a number is (`ty`: the type of the value taken;
    /// `part`: its source form, for the note): kept in the module state, as TypeScript aliases
    /// the one object, or an error when it can't be kept.
    pub(crate) fn moved_out_of_const(
        &mut self,
        d: DefId,
        ty: TyId,
        span: Span,
        part: Option<String>,
    ) {
        use crate::body::moved_const as mc;
        let Some(g) = self.cx.global(d) else { return };
        let name = g.name.clone();
        if g.stored || crate::body::pure_init::shares_on_move(self.cx, d) {
            return;
        }
        let table = crate::body::pure_init::is_table(self.cx, d);
        if !table && self.copied_value(ty) {
            return;
        }
        // Taken over, the constant is the one object the module state keeps, as in Node; the
        // ones that can't be kept (`kept_consts::keep`) are errors.
        if crate::kept_consts::keep(self.cx, d) {
            return;
        }
        if table {
            let msg = format!("cannot move out of module constant `{name}`");
            let err = crate::body::pure_init::table_escapes(&name, msg, span);
            mc::report(self.cx, d, span, err);
        } else {
            let err = mc::error(&name, part.as_deref(), span);
            mc::report(self.cx, d, span, err);
        }
    }

    /// A named function used as a value; generic ones take their type args from `exp`.
    pub(super) fn fn_ref(&mut self, d: DefId, id: &ast::Ident, exp: Option<TyId>) -> hir::Expr {
        let span = id.span;
        let f = self.cx.fn_info(d);
        if f.intrinsic.is_some() {
            let what = format!("intrinsic `{}` cannot be used as a value", f.name);
            self.cx.error(
                Diagnostic::error(what, span)
                    .with_note("the compiler emits each call of it in place: call it directly"),
            );
            return self.error_expr(span);
        }
        if crate::decorators::decl_of(f).is_some() {
            self.reject_decorator_value(&id.name, span);
            return self.error_expr(span);
        }
        if f.kind == FnKind::Extern {
            self.cx.err(
                format!("external function `{}` cannot be used as a value", id.name),
                span,
            );
            return self.error_expr(span);
        }
        if self.gated_value(d, &id.name, span)
            || self.type_test_value(d, &id.name, span)
            || self.reject_unsafe_value(d, &id.name, span)
        {
            return self.error_expr(span);
        }
        let f = self.cx.fn_info(d);
        let slots = vec![None; f.generics.len()];
        // A generic function where a generic function value is expected, or where no function
        // type to instantiate it at is: the value of its own generic function type (#943).
        // Where an `any` is expected it is instantiated at `any` (`fn_ref_slots`).
        let to_any =
            self.hint(exp).and_then(|t| self.cx.dynamic(t)) == Some(crate::any::Dynamic::Any);
        if !slots.is_empty() && !to_any {
            let want = self.hint(exp).filter(|t| self.cx.is_generic_fn(*t));
            // Without an expected type, an overloaded function is its implementation (and has
            // no one generic type of its own).
            let own = |s: &mut Self| match s.overloaded(d) {
                true => None,
                false => s.own_generic_type(d, exp, span),
            };
            if let Some(g) = want.or_else(|| own(self)) {
                return self.generic_fn_value(d, id, g);
            }
        }
        if let Some(h) = self.generator_value(d, None, &slots, exp, span) {
            return h;
        }
        self.fn_ref_slots(d, &id.name, slots, exp, span)
    }

    /// The function named function `d` is as a value, with its result and whether it is async:
    /// `d`'s entry that fills in its defaults (`any_defaults::value_entry`), or `d`. An async
    /// function's entry returns the promise its call does, and is no async function itself.
    pub(crate) fn fn_value_def(&mut self, d: DefId, span: Span) -> (DefId, TyId, bool) {
        let ret = crate::body::returns::ret_of(self.cx, d, span);
        let is_async = self.cx.fn_info(d).is_async;
        let promise = match is_async {
            true => self.async_call_ret(d, ret),
            // A generator's errors are its result's `E`, as `fn_value_type` gives them.
            false if self.is_generator_fn(d) => {
                let at = self.cx.fn_info(d).name_span;
                let never = self.cx.ty.never;
                let e = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
                self.cx.with_generator_error(ret, e)
            }
            false => ret,
        };
        let entry = crate::any_defaults::value_entry(self.cx, d, promise);
        match entry == d {
            true => (d, ret, is_async),
            false => (entry, promise, false),
        }
    }

    /// Function `d` (named `name` in messages) used as a value: the type arguments in `slots`,
    /// the others from `exp`.
    pub(crate) fn fn_ref_slots(
        &mut self,
        d: DefId,
        name: &str,
        mut slots: Vec<Option<TyId>>,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.reject_unsafe_value(d, name, span);
        let (entry, ret, is_async) = self.fn_value_def(d, span);
        let params = (self.cx.fn_info(entry).params.iter())
            .map(|p| p.ty)
            .collect::<Vec<_>>();
        // What the value throws: the function's errors and its defaults' (the entry's).
        let fn_ty = self.fn_value_type(entry, params, ret, is_async);
        if let Some(e) = self.hint(exp) {
            self.cx.match_ty(fn_ty, e, &mut slots);
            // Called through an `any`, each call passes `any`s: the type parameters are `any`.
            if self.cx.dynamic(e) == Some(crate::any::Dynamic::Any) {
                slots.iter_mut().for_each(|s| *s = s.or(Some(e)));
            }
        }
        let args: Vec<TyId> = slots
            .iter()
            .map(|s| s.unwrap_or(self.cx.ty.error))
            .collect();
        if slots.iter().any(Option::is_none) {
            self.cx.error(
                Diagnostic::error(
                    format!("cannot infer the type arguments of generic function `{name}`"),
                    span,
                )
                .with_note("use it where a function type is expected, e.g. `const f: (x: i64) => i64 = ...`"),
            );
        }
        let ty = self.cx.subst(fn_ty, &args);
        let ty = self.fn_value_errors(d, &args, ty, exp, span);
        crate::any_defaults::note_fn_value(self.cx, entry, &args, span);
        self.mk(H::FnRef(entry, args), ty, span)
    }

    /// The function type of named function `d` used as a value, with what it is known to throw
    /// (an async function's promise rejects with it).
    pub(super) fn fn_value_type(
        &mut self,
        d: DefId,
        params: Vec<TyId>,
        ret: TyId,
        is_async: bool,
    ) -> TyId {
        let never = self.cx.ty.never;
        let (ret, throws) = if is_async {
            (self.async_call_ret(d, ret), never)
        } else if self.is_generator_fn(d) {
            // Calling a generator only creates it: its errors are the result's `E`.
            let at = self.cx.fn_info(d).name_span;
            let e = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
            (self.cx.with_generator_error(ret, e), never)
        } else {
            let at = self.cx.fn_info(d).name_span;
            let throws = crate::body::returns::throws_now(self.cx, d, &[], at).unwrap_or(never);
            (ret, throws)
        };
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: crate::body::defaults::has_rest(self.cx, d),
        })
    }

    /// A synchronous function value takes the error type the context expects when it throws
    /// less (lowering's function-value thunk converts its errors); the final error type of `d`
    /// is checked against the one used here.
    pub(super) fn fn_value_errors(
        &mut self,
        d: DefId,
        args: &[TyId],
        ty: TyId,
        exp: Option<TyId>,
        span: Span,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(ty).clone()
        else {
            return ty;
        };
        let wanted = match self.hint(exp).map(|e| self.cx.ty.kind(e).clone()) {
            Some(TyKind::FnPtr { throws: t, .. }) if !self.cx.ty.has_error(t) => Some(t),
            _ => None,
        };
        let never = self.cx.ty.never;
        let fits = |s: &mut Self, w: TyId| {
            let (w, t) = (s.cx.canon_error(Some(w)), s.cx.canon_error(Some(throws)));
            s.cx.error_outside(w, t).is_none()
        };
        let is_generator = self.is_generator_fn(d);
        let is_async = self.cx.fn_info(d).is_async || is_generator;
        let throws = match wanted {
            Some(w) if !is_async && fits(self, w) => w,
            _ => throws,
        };
        let observed = if is_generator {
            self.cx
                .generator_result(ret)
                .and_then(|(_, a)| a.get(1).copied())
        } else if is_async {
            self.cx.ty.promise_error(ret)
        } else {
            Some(throws)
        };
        self.cx.throw_checks.push(crate::throws::ThrowCheck {
            srcs: vec![crate::defs::ThrowSrc::Call(d, args.to_vec(), span)],
            observed: observed.filter(|t| *t != never),
            exact: is_async,
            span,
        });
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }
}

/// The type of global `d`, once checked.
fn g_ty(cx: &crate::ctx::Ctx, d: DefId) -> TyId {
    cx.global(d).map_or(cx.ty.error, |g| g.ty)
}

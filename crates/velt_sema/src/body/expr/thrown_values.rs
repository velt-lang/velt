//! Thrown values that are not errors (#7066): in a program every error is an `Error`.
//!
//! - `throw x` of a type that is no `Error` is refused in a `.velt` file, with the way to write it.
//!   In a `.ts` file, and where the type is `any` or `unknown`, it throws `thrownError(x)`
//!   (std/lang/hooks/thrown.velt): `x` when it is an `Error`, else a `ThrownValue` that holds it.
//! - A plain `catch (e)` in a `.velt` file gives `e` the type `Error`. With `e: unknown` or `e: any`,
//!   and in a `.ts` file, `e` is the thrown value: `const e: unknown = <caught>`.
//! - An `Error` that becomes an `unknown` or `any` is the value it holds (`thrownInside`), so a
//!   promise's handler or a function that takes an `unknown` gets the value too.
//! - `e.message` of an `Error` is `thrownMessage(e)`: the value is asked for its text when somebody
//!   reads it, not when it is thrown.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::recheck::Mark;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// Do these rules hold for the code being checked? Std's own code writes what it throws.
    pub(super) fn error_rules(&self) -> bool {
        crate::throws::common::common().rules && !self.cx.scopes[self.module].is_std
    }

    /// The type `Error`.
    fn error_ty(&mut self) -> Option<TyId> {
        let d = self.cx.prelude_adt("Error")?;
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// The value `throw h` throws: `h` when it is an error, else the error that carries it.
    pub(super) fn thrown_value(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        if !self.error_rules() || h.ty == self.cx.ty.never || self.is_error(h.ty) {
            return h;
        }
        // An operand with an error of its own says what is wrong there.
        if self.cx.ty.has_error(h.ty) {
            return h;
        }
        let dynamic = self.cx.dynamic(h.ty).is_some();
        let ts = self.cx.modules[self.module].ast.typescript;
        // A type parameter, or a union with a dynamic member, says no more than `unknown` does.
        if !dynamic && !ts && !self.cx.mentions_params(h.ty) {
            let t = self.cx.display(h.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("only an `Error` can be thrown, not a `{t}`"),
                    h.span,
                )
                .with_note(
                    "write `throw new Error(...)`, or a class of your own that extends `Error`",
                ),
            );
            return h;
        }
        let Some(any) = self.cx.any_type() else {
            return h;
        };
        // Its text, which a plain `catch` may read, calls its `toString` through an `any`.
        if !self.is_primitive(h.ty) {
            self.note_dyn_members();
        }
        let h = self.coerce(h, any);
        self.std_call(&HOOKS[ix::thrown_error], h, span)
    }

    /// Is `t` the class `Error`, in a `.ts` file? TypeScript lets any value be one there, unchecked
    /// (`e as Error` of what a `catch` took, `(e: Error) => …`), and so nothing thrown is lost: the
    /// value travels in the error as a thrown one does.
    pub(super) fn takes_any_thrown(&mut self, t: TyId) -> bool {
        self.cx.modules[self.module].ast.typescript && self.is_plain_error(t)
    }

    /// The dynamic value `h` as an `Error` in a `.ts` file ([`Self::takes_any_thrown`]): itself, or the
    /// error that carries it. A `null` or `undefined` is none, as `if (err)` tests: only what a `catch`
    /// took may be one that was thrown. `Err` gives `h` back for any other type `exp`.
    pub(super) fn dynamic_as_error(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let boxed = crate::weak_threads::peel(&h);
        if matches!(boxed.kind, H::Lit(hir::Lit::Null)) || !self.takes_any_thrown(exp) {
            return Err(h);
        }
        let (span, ty) = (h.span, h.ty);
        let thrown = self.holds_thrown(&h);
        let h = self.share_if_place(h);
        if thrown {
            return Ok(self.thrown_value(h, span));
        }
        let tmp = self.new_local("<any>", ty, false, span, LocalKind::Temp);
        let read = |s: &mut Self| s.mk(H::Local(tmp, hir::UseMode::Borrow), ty, span);
        let x = read(self);
        let nil = self.dynamic_null_compare(x, "null", false, true, span);
        // A `TypeError`, as in a `.velt` file.
        self.note_cast_fault();
        let x = read(self);
        let x = self.share_if_place(x);
        let none = self.any_to_kept(x, exp, span);
        let x = read(self);
        let x = self.share_if_place(x);
        let some = self.thrown_value(x, span);
        let kind = H::If {
            cond: Box::new(nil),
            then: Box::new(none),
            els: Box::new(some),
        };
        let value = self.mk(kind, exp, span);
        let init = hir::StmtKind::Let {
            local: tmp,
            init: Some(h),
        };
        Ok(self.with_temps_value(vec![hir::Stmt { kind: init, span }], value))
    }

    /// Is `h` the variable of a `catch` or of a rejection's handler that holds the thrown value, or an
    /// `any` that was tested for `null` (`dynamic_to_optional`)?
    fn holds_thrown(&self, h: &hir::Expr) -> bool {
        let H::Local(l, _) = crate::weak_threads::peel(h).kind else {
            return false;
        };
        let local = &self.f.locals[l.0 as usize];
        let frames = self.outer.iter().chain([&self.f]);
        local.name == "<any>"
            || frames
                .into_iter()
                .any(|f| f.value_catch.contains(&local.span))
    }

    /// The `catch` variable `p` holds the thrown value, unless its block `blk` assigns it.
    pub(super) fn note_value_catch(&mut self, p: &ast::Pattern, blk: &ast::Block) {
        struct Assigned<'n>(&'n str, bool);
        impl<'a> velt_syntax::visit::Visit<'a> for Assigned<'_> {
            fn expr(&mut self, e: &'a ast::Expr) {
                if let ast::ExprKind::Assign { target, .. } = &e.kind {
                    self.1 |= matches!(&target.kind, ast::ExprKind::Ident(n) if n.name == self.0);
                }
            }
        }
        if let ast::PatternKind::Ident(n) = &p.kind {
            let mut found = Assigned(&n.name, false);
            velt_syntax::visit::walk_block(blk, &mut found);
            if !found.1 {
                self.f.value_catch.push(n.span);
            }
        }
    }

    /// `h as MyError` of a dynamic value in a `.ts` file: a `TypeError` with the value as its `cause`
    /// where it is none, so what was thrown first isn't lost. `Err` gives any other `h` back.
    pub(super) fn dynamic_as_class(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let class = self.cx.class_of(target).map(|(d, _)| d);
        if !self.cx.modules[self.module].ast.typescript
            || !self.error_rules()
            || !class.is_some_and(|d| self.extends_error(d))
        {
            return Err(h);
        }
        let mut h = h;
        if crate::body::places::is_place(&h) {
            crate::body::places::set_place_mode(&mut h, hir::UseMode::Borrow);
        }
        self.cx.hidden_throws.insert(span);
        let typed = hooks::reason_as([target], ty::Any::of(h));
        Ok(typed.emit(self, target, span))
    }

    /// `obj.message` of an `Error`, which may stand for a thrown value. `Err` gives any other `obj`
    /// back.
    pub(super) fn thrown_message(
        &mut self,
        obj: hir::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if want == Want::BorrowMut || !self.is_plain_error(obj.ty) {
            return Err(obj);
        }
        Ok(self.std_call(&HOOKS[ix::thrown_message], obj, span))
    }

    /// The note of a member `name` that `Error` (`t`) doesn't have: a caught error is an `Error`, whose
    /// class a test tells.
    pub(super) fn error_member_note(&mut self, t: TyId, name: &str, at: Span) -> Option<String> {
        if !self.error_rules() || Some(t) != self.error_ty() {
            return None;
        }
        let classes = self.error_classes_with(name, at);
        let test = |class: &str| {
            format!("a caught error is an `Error`: test its class before reading more, `if (e instanceof {class}) {{ e.{name} }}`")
        };
        Some(match classes.as_slice() {
            [] => test("MyError"),
            [one] => test(one),
            [first, others @ ..] => {
                let others: Vec<String> = others.iter().map(|c| format!("`{c}`")).collect();
                let have = if others.len() == 1 { "has" } else { "have" };
                format!("{}; {} {have} `{name}` too", test(first), others.join(", "))
            }
        })
    }

    /// The error classes of the program that have a field `name`, three at most: its own before std's,
    /// and of those the ones this file can name, not all that are loaded.
    fn error_classes_with(&mut self, name: &str, at: Span) -> Vec<String> {
        let has = |a: &crate::defs::AdtInfo| a.fields.iter().any(|f| f.name == name);
        let mut found: Vec<(bool, DefId)> = (self.cx.adt_defs().iter().copied())
            .filter(|&d| self.cx.adt(d).is_some_and(has) && self.extends_error(d))
            .map(|d| (self.cx.declared_in_std(d), d))
            .collect();
        found.sort();
        let class = |(std, d): (bool, DefId)| {
            let name = &self.cx.adt(d)?.name;
            let name = name.rsplit("::").next().unwrap_or(name);
            let named = |i| matches!(i, crate::ctx::Item::Def(x) if x == d);
            let named = || (self.cx.lookup_type_item_at(self.module, name, at)).is_some_and(named);
            (!std || named()).then(|| name.to_string())
        };
        found.into_iter().filter_map(class).take(3).collect()
    }

    /// Is `t` the class `Error` itself, where a caught error is one?
    pub(crate) fn is_plain_error(&mut self, t: TyId) -> bool {
        self.error_rules() && Some(t) == self.error_ty()
    }

    /// Is `t` the class `Error`, or it or `null` or `undefined`?
    pub(super) fn may_be_caught(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        self.is_plain_error(t)
    }

    /// Is `h` the variable of a plain `catch (e)`, read here or in a closure, or a value whose type
    /// was taken from one: a variable declared with it, what a function without a written result
    /// returns?
    pub(crate) fn is_plain_catch(&self, h: &hir::Expr) -> bool {
        let l = match &h.kind {
            H::Local(l, _) => *l,
            H::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => return self.cx.returns_caught.contains(d),
            _ => return false,
        };
        let (mut l, mut frame) = (l, &self.f);
        let mut outer = self.outer.iter().rev();
        while let Some(c) = frame.captures.iter().find(|c| c.inner == l) {
            let Some(up) = outer.next() else {
                return false;
            };
            (l, frame) = (c.outer, up);
        }
        frame.plain_catch.contains(&l)
    }

    /// The handler `a` of a rejection whose parameter has a type of its own (`(e: MyError) => …`, or
    /// the name of such a function), as TypeScript takes it: `(r) => a(reasonAs<MyError>(r))`, which
    /// rejects with a `TypeError` when the `reason` is another value.
    pub(super) fn typed_handler(&mut self, a: &ast::Expr, reason: TyId) -> Option<ast::Expr> {
        if !self.is_plain_error(reason) {
            return None;
        }
        let (written, ty) = self.handler_param(a)?;
        let takes = |cx: &mut Self, t: TyId| cx.cx.dynamic(t).is_some() || cx.is_plain_error(t);
        let members = self.cx.union_members(ty).unwrap_or_else(|| vec![ty]);
        if self.cx.ty.has_error(ty) || members.into_iter().any(|t| takes(self, t)) {
            return None;
        }
        let span = a.span;
        let name = ast::Ident {
            name: "<reason>".into(),
            span,
        };
        let synth = super::callback::synth;
        let read = synth(ast::ExprKind::Ident(name.clone()), span);
        let call = |callee: ast::Expr, type_args, arg| ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args,
            args: vec![arg],
            optional: false,
        };
        let hook = ast::Ident {
            name: HOOKS[ix::reason_as].qualified().to_string(),
            span,
        };
        let hook = synth(ast::ExprKind::Ident(hook), span);
        let typed = synth(call(hook, written, read), span);
        let param = ast::ArrowParam {
            name,
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![param].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(synth(call(a.clone(), vec![], typed), span))),
            is_async: false,
        };
        Some(synth(arrow, span))
    }

    /// The type of the name `e`, which is checked for real afterwards. A function it names stays
    /// checked: checked again, it would meet the result inferred for it the first time, in which an
    /// object literal with accessors is a type of that check's own.
    fn type_of_name(&mut self, e: &ast::Expr) -> Option<TyId> {
        self.trial_undone_by(Mark::rollback_keeping_bodies, |cx| {
            cx.expr(e, None, Want::Borrow).ty
        })
    }

    /// The type the handler `a` of a rejection writes for its parameter, or that of the function it
    /// names (which has nothing written here).
    fn handler_param(&mut self, a: &ast::Expr) -> Option<(Vec<ast::TypeExpr>, TyId)> {
        let param = match super::args::as_arrow(a).map(|e| &e.kind) {
            Some(ast::ExprKind::Arrow { params, .. }) => {
                let written = params.first().filter(|p| !p.rest)?.ty.as_ref()?;
                // Its errors are the arrow's own to report.
                let before = self.cx.diags.len();
                let ty = self.resolve(written);
                self.cx.diags.truncate(before);
                (vec![(**written).clone()], ty)
            }
            _ if super::callback::is_name(a) => {
                let t = self.type_of_name(a)?;
                let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) else {
                    return None;
                };
                (vec![], *params.first().filter(|_| !rest)?)
            }
            _ => return None,
        };
        Some(param)
    }

    /// What a handler of a rejection gets for `reason` where its parameter has no type: an `any` in
    /// a `.ts` file, as a `catch` does. The `Error` itself where it takes one (`(e: Error) => …`).
    pub(super) fn handled(&mut self, reason: TyId, a: &ast::Expr) -> Vec<TyId> {
        let ts = self.cx.modules[self.module].ast.typescript;
        if ts && self.is_plain_error(reason) {
            let param = self.handler_param(a).map(|(_, t)| t);
            if param.is_some_and(|t| self.may_be_caught(t)) {
                return vec![reason];
            }
        }
        let any = (ts && self.is_plain_error(reason)).then(|| self.cx.any_type());
        vec![any.flatten().unwrap_or(reason)]
    }

    /// The member `name`, read as `h`, of a caught error `obj` tested for a generic class, which is an
    /// `any` there: an `unknown` where its type is one of the class's parameters, which the test
    /// doesn't tell.
    pub(super) fn generic_member(&mut self, h: hir::Expr, name: &str) -> hir::Expr {
        let of_parameter = |cx: &crate::ctx::Ctx, d: hir::DefId| {
            let field = (cx.adt(d)).and_then(|a| a.fields.iter().find(|f| f.name == name));
            field.is_some_and(|f| cx.mentions_params(f.ty))
        };
        let defs = self.cx.adt_defs().to_vec();
        let open = defs
            .into_iter()
            .any(|d| of_parameter(self.cx, d) && self.extends_error(d));
        let unknown = self.cx.any.map(|a| a.unknown).filter(|_| open);
        match unknown.map(|d| self.cx.ty.intern(TyKind::Dyn(d, vec![]))) {
            Some(unknown) => self.coerce(h, unknown),
            None => h,
        }
    }

    /// Is `obj` a caught error tested for a generic class (`caught_generic`)?
    pub(super) fn is_generic_instance(&self, obj: &hir::Expr) -> bool {
        // `(e as any).k` is asked of the thrown value, whatever its class. (Every member read asks
        // this of its object: first what few are.)
        if !self.f.generic_tested.contains(&obj.span) {
            return false;
        }
        let inside = match crate::throws::common::common().rules {
            true => self.cx.prelude_fn(HOOKS[ix::thrown_inside].qualified()),
            false => return false,
        };
        // The caught error is shared into the call.
        let shared = |a: &hir::Expr| match &a.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } => args.iter().any(|a| self.is_plain_catch(a)),
            _ => self.is_plain_catch(a),
        };
        match &obj.kind {
            H::Call {
                callee: hir::Callee::Def(d, _),
                args,
            } => Some(*d) == inside && args.iter().any(shared),
            _ => false,
        }
    }

    /// The caught error that `obj`, tested for a generic class ([`Self::is_generic_instance`]), is.
    pub(super) fn error_tested(&mut self, obj: &hir::Expr) -> Option<hir::Expr> {
        let H::Call { args, .. } = &obj.kind else {
            return None;
        };
        let error = match args.as_slice() {
            _ if !self.is_generic_instance(obj) => return None,
            [hir::Expr {
                kind:
                    H::Call {
                        callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                        args,
                    },
                ..
            }] => args.first()?,
            [e] => e,
            _ => return None,
        };
        self.is_plain_error(error.ty).then(|| error.clone())
    }

    /// Has the class `Error` (`t`) a field or a getter `name` that code outside it may read?
    pub(super) fn error_has(&mut self, t: TyId, name: &str) -> bool {
        self.has_getter(t, name) || self.cx.public_fields(t).iter().any(|f| f.name == name)
    }

    /// Is `h` what a plain `catch (e)` gave as one of several values (what a function returns that
    /// returns `e` or an object)?
    pub(super) fn part_caught(&mut self, h: &hir::Expr) -> bool {
        self.is_plain_catch(h) && self.cx.union_members(h.ty).is_some() && self.any_ty().is_some()
    }

    /// The caught error `h`, or a value that may be one, as the `any` JavaScript has there.
    pub(super) fn maybe_caught_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return h;
        };
        let h = self.share_if_place(h);
        self.coerce(h, any)
    }

    /// [`Self::maybe_caught_as_any`] of `h` if it is what a plain `catch` gave, whose test `what` only a
    /// thrown value that is no `Error` could pass: a warning.
    pub(super) fn value_of_caught(&mut self, h: hir::Expr, what: &str, span: Span) -> hir::Expr {
        if !self.is_plain_catch(&h) {
            return h;
        }
        self.cx.error(warned(told_nothing(what, span)));
        self.maybe_caught_as_any(h)
    }

    /// The variable `l` takes its type from its first value `h`.
    pub(crate) fn note_caught_copy(&mut self, l: hir::LocalId, h: &hir::Expr) {
        if self.is_plain_catch(h) {
            self.f.plain_catch.push(l);
        }
    }

    /// A function whose result isn't written returns `h`.
    pub(crate) fn note_caught_return(&mut self, h: &hir::Expr) {
        if let (Some(d), true) = (self.body_def, self.outer.is_empty()) {
            if self.is_plain_catch(h) {
                self.cx.returns_caught.insert(d);
            }
        }
    }

    /// The operand `e` of `op` (`||`, `&&`, `??`) or `switch` where it is a caught error, or the
    /// `typeof` of one: `e as any`, with a warning.
    pub(crate) fn decided_by_caught(
        &mut self,
        e: &ast::Expr,
        op: &str,
        span: Span,
    ) -> Option<ast::Expr> {
        let e = super::object_builtins::strip_parens(e);
        let what = format!("`{op}`");
        if let (
            ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            },
            "switch",
        ) = (&e.kind, op)
        {
            let of = super::object_builtins::strip_parens(expr);
            let tag = ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr: Box::new(self.caught_named(of, &what, span)?),
            };
            return Some(super::setters::synth(tag, e.span));
        }
        self.caught_named(e, &what, span)
    }

    /// `e as any` where the operand `e`, not checked yet, names a caught error, with a warning that
    /// the test `what` of it tells nothing.
    pub(super) fn caught_named(
        &mut self,
        e: &ast::Expr,
        what: &str,
        span: Span,
    ) -> Option<ast::Expr> {
        let none =
            self.f.plain_catch.is_empty() && self.outer.iter().all(|f| f.plain_catch.is_empty());
        if none
            || !self.error_rules()
            || !matches!(e.kind, ast::ExprKind::Ident(_))
            || self.any_ty().is_none()
        {
            return None;
        }
        let h = self.expr(e, None, Want::Borrow);
        if !self.is_plain_catch(&h) {
            return None;
        }
        self.cx.error(warned(told_nothing(what, span)));
        Some(as_any(e))
    }

    /// `h`, or the thrown value it stands for where it is an `Error` that becomes part of an `any`.
    pub(super) fn caught_as_any(&mut self, h: hir::Expr) -> hir::Expr {
        match self.cx.any_type() {
            Some(any) if self.may_be_caught(h.ty) && !matches!(h.kind, H::New { .. }) => {
                self.coerce(h, any)
            }
            _ => h,
        }
    }

    /// The element type `any` of an array literal that becomes an `any` and lists a caught error.
    pub(super) fn caught_elems(&mut self, exp: Option<TyId>, elems: &[ast::Expr]) -> Option<TyId> {
        let dynamic = exp.is_some_and(|t| self.cx.dynamic(t).is_some());
        if !dynamic || !self.error_rules() {
            return None;
        }
        let caught = elems.iter().any(|e| self.lists_caught(e));
        caught.then(|| self.cx.any_type()).flatten()
    }

    /// Is `e`, part of a literal that becomes an `any`, an `Error` that may stand for a thrown value,
    /// or a literal with one in it? It becomes an `any` by itself then, not as part of the literal's
    /// type.
    pub(super) fn lists_caught(&mut self, e: &ast::Expr) -> bool {
        if !self.error_rules() {
            return false;
        }
        let e = super::object_builtins::strip_parens(e);
        match &e.kind {
            ast::ExprKind::Ident(_) => self.type_of_name(e).is_some_and(|t| self.may_be_caught(t)),
            ast::ExprKind::Array(xs) => xs.iter().any(|x| self.lists_caught(x)),
            ast::ExprKind::Object(props) => props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(_, v) => self.lists_caught(v),
                ast::ObjectProp::Shorthand(id) => self.names_caught(id),
                _ => false,
            }),
            _ => false,
        }
    }

    fn names_caught(&mut self, id: &ast::Ident) -> bool {
        let e = ast::Expr {
            kind: ast::ExprKind::Ident(id.clone()),
            span: id.span,
            id: ast::NodeId(u32::MAX),
        };
        self.lists_caught(&e)
    }

    /// Does class `d` extend `Error`?
    fn extends_error(&self, d: hir::DefId) -> bool {
        let error = self.cx.prelude_adt("Error");
        error.is_some_and(|e| d != e && self.cx.class_extends(d, e))
    }

    /// Is every value of type `t` an `Error`?
    fn is_error(&mut self, t: TyId) -> bool {
        match self.cx.union_members(t) {
            Some(ms) => ms.into_iter().all(|m| self.is_error_class(m)),
            None => self.is_error_class(t),
        }
    }

    /// How a plain `Error` becomes one of the classes where `expected` names them (`which(e)` with a
    /// parameter of the type `A | B`): what a `catch` gives says nothing of the class.
    pub(super) fn error_class_note(&mut self, expected: TyId, found: TyId) -> Option<String> {
        if !self.is_plain_error(found) || !self.is_error(expected) {
            return None;
        }
        let to = self.cx.display(expected);
        let first = match self.cx.union_members(expected) {
            Some(ms) => self.cx.display(*ms.first()?),
            None => to.clone(),
        };
        Some(format!(
            "an `Error` can be of any class: test it first (`if (e instanceof {first})`), or write `e as {to}`, which is checked when it runs"
        ))
    }

    /// The type a `catch` clause gives its variable when it isn't `Error`: `any` or `unknown`. A plain
    /// `catch (e)` with a `switch (typeof e)` or a `typeof e === "string"` asks for the thrown value, as
    /// JavaScript has it: an `any`, with a warning.
    pub(super) fn catches_value(
        &mut self,
        pat: &ast::Pattern,
        blk: &ast::Block,
    ) -> Option<ast::TypeExpr> {
        let name = match self.cx.modules[self.module].ast.value_catch(pat.span) {
            Some(true) => "any",
            Some(false) => "unknown",
            None => {
                let (what, at) = asks_typeof(pat, blk)?;
                self.cx.error(warned(told_nothing(&what, at)));
                "any"
            }
        };
        // Its name stands nowhere: at the variable's place an editor would take it for that one.
        let mut ty = named(name, pat.span);
        if let ast::TypeExprKind::Named { path, .. } = &mut ty.kind {
            path[0].span = Span::DUMMY;
        }
        Some(ty)
    }

    /// `h`, an `Error` that is expected as the `any` or `unknown` type `exp`: the value it stands
    /// for. `Err` gives any other `h` back.
    pub(super) fn thrown_inside(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.error_rules() || self.cx.dynamic(exp).is_none() || Some(h.ty) != self.error_ty() {
            return Err(h);
        }
        // `new Error(...)` is none.
        if matches!(h.kind, H::New { .. }) {
            return Err(h);
        }
        let span = h.span;
        let v = self.std_call(&HOOKS[ix::thrown_inside], h, span);
        match v.ty == exp {
            true => Ok(v),
            false => self.try_coerce(v, exp),
        }
    }
}

/// A test, `what`, that no `Error` passes.
fn told_nothing(what: &str, span: Span) -> Diagnostic {
    Diagnostic::error(
        format!("{what} tells nothing here: a caught error is always an `Error`"),
        span,
    )
    .with_note("to see a thrown value that is no `Error`, write `catch (e: unknown)`")
}

fn warned(d: Diagnostic) -> Diagnostic {
    Diagnostic {
        severity: velt_common::Severity::Warning,
        ..d
    }
}

/// The type `name`, written at `span`.
fn named(name: &str, span: Span) -> ast::TypeExpr {
    let name = ast::Ident {
        name: name.into(),
        span,
    };
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![name],
            args: vec![],
        },
        span,
    }
}

/// `e as any`.
pub(super) fn as_any(e: &ast::Expr) -> ast::Expr {
    let cast = ast::ExprKind::Cast {
        expr: Box::new(e.clone()),
        ty: Box::new(named("any", e.span)),
    };
    super::setters::synth(cast, e.span)
}

/// The first `switch (typeof e)` or `typeof e === "string"` (any type's name no `Error` has) in `blk`
/// of the variable `e` that `pat` is, and where it is.
fn asks_typeof(pat: &ast::Pattern, blk: &ast::Block) -> Option<(String, Span)> {
    struct Asks<'n> {
        name: &'n str,
        found: Option<(String, Span)>,
    }
    impl Asks<'_> {
        /// Is `e` the `typeof` of the variable?
        fn typeof_it(&self, e: &ast::Expr) -> bool {
            let ast::ExprKind::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            } = &super::object_builtins::strip_parens(e).kind
            else {
                return false;
            };
            let of = super::object_builtins::strip_parens(expr);
            matches!(&of.kind, ast::ExprKind::Ident(i) if i.name == self.name)
        }
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Asks<'_> {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            let ast::StmtKind::Switch { discriminant, .. } = &s.kind else {
                return;
            };
            if self.typeof_it(discriminant) {
                let what = || ("a `switch` on its `typeof`".to_string(), discriminant.span);
                self.found.get_or_insert_with(what);
            }
        }

        fn expr(&mut self, e: &'a ast::Expr) {
            let ast::ExprKind::Binary { op, lhs, rhs } = &e.kind else {
                return;
            };
            use ast::BinaryOp as B;
            if !matches!(op, B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq) {
                return;
            }
            for (of, tag) in [(lhs, rhs), (rhs, lhs)] {
                let tag = super::object_builtins::strip_parens(tag);
                let ast::ExprKind::Lit(ast::Lit::Str(tag)) = &tag.kind else {
                    continue;
                };
                if tag.as_str() != "object" && self.typeof_it(of) {
                    let what = || (typeof_compared(tag.as_str()), e.span);
                    self.found.get_or_insert_with(what);
                }
            }
        }
    }
    let ast::PatternKind::Ident(n) = &pat.kind else {
        return None;
    };
    let mut s = Asks {
        name: &n.name,
        found: None,
    };
    velt_syntax::visit::walk_block(blk, &mut s);
    s.found
}

/// The test `typeof e === tag`, for [`told_nothing`].
pub(super) fn typeof_compared(tag: &str) -> String {
    format!("`typeof` compared with \"{tag}\"")
}

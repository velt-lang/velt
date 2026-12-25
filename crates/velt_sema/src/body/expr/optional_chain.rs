//! Optional chains, `a?.b`, `a?.m()`, `a?.[i]`, `f?.()`, desugared into matches on `T | null`
//! (`matching.rs` has the other null-handling operators).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::chain_eq_facts::without_optional;
use crate::body::narrow::Fact;
use crate::body::places::{place_root, set_place_mode};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// `object?.<rest>`: apply `f` to the present payload; `null` or `undefined` short-circuits
    /// to `undefined`.
    pub(crate) fn optional_chain(
        &mut self,
        object: &ast::Expr,
        span: Span,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let nothing = std::mem::take(&mut self.chain_nothing);
        let missing = std::mem::take(&mut self.index_reads.chain);
        let past_end = std::mem::take(&mut self.index_reads.chain_past_end);
        if let Some((inner, prop)) = self.nothing_link_parts(object, nothing) {
            return self.nothing_link(inner, prop, span, f);
        }
        if past_end {
            if let Some((present, read)) = self.present_element(object) {
                let s = self.link_object(&read, nothing, |s| {
                    s.test_operand(&read, None, Want::Borrow)
                });
                self.open_element(span);
                let r = self.optional_chain_rest(s, Some(&read), nothing, span, f);
                return self.where_present(present, r, span);
            }
            self.asks_for_element(object);
        }
        let s = self.link_object(object, nothing, |s| s.chain_operand_of(object, missing));
        let s = match missing {
            true => self.missing_option(s),
            false => s,
        };
        if past_end {
            self.open_element(span);
        }
        self.optional_chain_rest(s, Some(object), nothing, span, f)
    }

    /// The object of a chain, as it is. A copy of a tested element (`moved_elements`) is what the
    /// test left, checked, where the chain's reader takes no `undefined` (`takes`): TypeScript
    /// gives the chain no `undefined` there.
    pub(super) fn chain_operand_of(&mut self, object: &ast::Expr, takes: bool) -> hir::Expr {
        let copy = self.names_element_copy(object) || self.is_awaited_copy(object);
        if !takes && copy && self.narrowed_copy(object) {
            return self.payload_expr(object, None, Want::Borrow);
        }
        self.test_operand(object, None, Want::Borrow)
    }

    /// `optional_chain` once its object is checked (`s`; `object` its syntax, when it has one).
    fn optional_chain_rest(
        &mut self,
        s: hir::Expr,
        object: Option<&ast::Expr>,
        nothing: bool,
        span: Span,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let s = self.flatten_chain(s);
        if self.always_nothing(&s, None) {
            return self.error_expr(span);
        }
        // `any`, and `object` / `Function`, which hold `null` / `undefined` too (issue #926).
        if self
            .cx
            .dynamic(s.ty)
            .is_some_and(|d| d != crate::any::Dynamic::Unknown)
        {
            let (l, mode) = self.option_binding(&s, s.ty, "<chain>", false);
            let text = self.callee_text(&s);
            self.f.chain_texts.push((l, text));
            let use_mode = match mode {
                UseMode::Move => UseMode::Borrow,
                m => m,
            };
            let v = self.mk(H::Local(l, use_mode), s.ty, span);
            let r = f(self, v);
            return self.dynamic_chain_match(s, l, mode, r, span);
        }
        // A `T | null` narrowed to its `T`, which may hold a view of a nothing (`null!`): the
        // option itself, whose pattern sees that nothing (velt_vir `option_present`).
        let s = match s.kind {
            H::UnwrapSome(base, _) if nothing && self.may_hold_nothing(s.ty) => *base,
            _ => s,
        };
        // `null` where `== null` is true: a `JsonValue` that holds JSON's too.
        let s = self.json_value_or_null(s);
        let Some(payload) = self.present_payload(s.ty) else {
            if nothing && self.may_hold_nothing(s.ty) {
                return self.nothing_chain(s, span, f);
            }
            return f(self, s);
        };
        let (l, mode) = self.option_binding(&s, payload, "<chain>", false);
        if let Some(object) = object {
            self.note_readonly_binding(l, object, &s);
        }
        // A moved-in payload (the object was a temporary) is owned by the binding, which drops
        // it after the rest: the rest uses it as a place, moving out of it only if it consumes it.
        let use_mode = match mode {
            UseMode::Move => UseMode::Borrow,
            m => m,
        };
        let v = self.mk(H::Local(l, use_mode), payload, span);
        // What tests found of the members `object` may hold, the binding may.
        if let Some((held, value)) = object.and_then(|o| self.checked_link(o, l, payload, span)) {
            let bound = mode;
            let mode = self.use_mode(value.ty, Want::Borrow);
            let v = self.mk(H::Local(held, mode), value.ty, span);
            (self.index_reads.open, self.index_reads.asked) = (Some(span), false);
            let r = f(self, v);
            let r = self.link_block(held, value, r);
            return self.chain_match(s, l, bound, payload, r, span);
        }
        let live = object.and_then(|o| self.chain_members(o, payload));
        self.push_scope();
        let v = match live {
            Some(live) => self.as_live(v, l, live),
            None => v,
        };
        (self.index_reads.open, self.index_reads.asked) = (Some(span), false);
        let mut r = f(self, v);
        self.pop_scope();
        // A binding that borrows the object (a place) does not own the payload: the rest reads
        // through it without moving out of it, so a consumer shares what it reads
        // (`const s = rec?.state` moved the string out of `rec`, which released it again).
        if mode == UseMode::Borrow && place_root(&r) == Some(l) && moves_out(&r) {
            set_place_mode(&mut r, UseMode::Borrow);
        }
        self.chain_match(s, l, mode, payload, r, span)
    }

    /// `rest`, what comes after `object?.`: `object` has a value there, for the arguments and
    /// indexes that read it again (`s?.slice(0, s.length - 1)`), if there are any (`reads`).
    pub(super) fn past_link(
        &mut self,
        object: &ast::Expr,
        reads: bool,
        rest: impl FnOnce(&mut Self) -> hir::Expr,
    ) -> hir::Expr {
        if !reads {
            return rest(self);
        }
        self.push_scope();
        let mut facts = self.chain_facts(object);
        facts.extend(self.truthy_facts(&without_optional(object)));
        facts.iter().for_each(|f| self.narrow(f));
        let r = rest(self);
        self.pop_scope();
        r
    }

    /// The members of the union `payload` that `object`, a local of the type
    /// `payload | undefined`, is narrowed to (`typeof x === "number" ? x : x?.name`): some.
    pub(super) fn chain_members(&mut self, object: &ast::Expr, payload: TyId) -> Option<Vec<u32>> {
        self.cx.union_def(payload)?;
        let local = self.named_local(object)?;
        let live = self.allowed_members(local)?;
        (!live.is_empty()).then_some(live)
    }

    /// `chain_members` of a module variable or a field: a call since the test may have set it to
    /// another member, so the value that `l` (of type `payload`) binds is checked, as `g.name` is
    /// (`global_narrow`), and kept in the local that comes with it.
    pub(super) fn checked_link(
        &mut self,
        object: &ast::Expr,
        l: hir::LocalId,
        payload: TyId,
        span: Span,
    ) -> Option<(hir::LocalId, hir::Expr)> {
        self.cx.union_def(payload)?;
        if self.named_local(object).is_some() {
            return None;
        }
        let token = match self.known_token(object) {
            Some(t) => t,
            None => self.existing_global_token(object)?,
        };
        let mode = self.use_mode(payload, Want::Borrow);
        let read = self.mk(H::Local(l, mode), payload, span);
        let value = self.checked_left(token, read, &path_text(object))?;
        let held = self.new_local(
            "<chain>",
            value.ty,
            false,
            span,
            crate::body::LocalKind::Temp,
        );
        Some((held, value))
    }

    /// `rest`, what a chain makes of the `value` that `held` keeps for it (`checked_link`).
    pub(super) fn link_block(
        &mut self,
        held: hir::LocalId,
        value: hir::Expr,
        rest: hir::Expr,
    ) -> hir::Expr {
        // `g?.name[9]`, which the block would hide from `chain_match`.
        let rest = self.missing_option(rest);
        let rest = match self.cx.is_copy(rest.ty) {
            true => rest,
            false => self.share_if_place(rest),
        };
        let (ty, span) = (rest.ty, rest.span);
        self.block_with(vec![(held, value)], rest, ty, span)
    }

    /// `v`, the local `l` of a union type, which holds one of the members `live`: as the member
    /// when it is the only one.
    fn as_live(&mut self, v: hir::Expr, l: hir::LocalId, live: Vec<u32>) -> hir::Expr {
        let only = match live.as_slice() {
            // A view is none of the members (`crate::union_views`).
            [only] if self.cx.union_view(v.ty).is_none() => Some(*only),
            _ => None,
        };
        self.narrow(&Fact::Members(l, live));
        let members = self.cx.union_members(v.ty).unwrap_or_default();
        let Some((variant, m)) = only.and_then(|k| Some((k, *members.get(k as usize)?))) else {
            return v;
        };
        let span = v.span;
        let mode = self.use_mode(m, Want::Borrow);
        let kind = H::UnwrapVariant {
            expr: Box::new(v),
            variant,
            mode,
        };
        self.mk(kind, m, span)
    }

    /// The object `inner` and member `prop` of a link `object` (`f?.inner` in `f?.inner?.v`) that
    /// `nothing_link` checks: a chain that takes `undefined` on an `inner` of a type with no
    /// nothing that may hold a view of one.
    fn nothing_link_parts<'a>(
        &mut self,
        object: &'a ast::Expr,
        nothing: bool,
    ) -> Option<(&'a ast::Expr, &'a ast::Ident)> {
        if !nothing {
            return None;
        }
        let ast::ExprKind::Member {
            object: inner,
            prop,
            optional: true,
        } = &super::assign_paths::strip_parens(object).kind
        else {
            return None;
        };
        let t = self.peek_ty(inner)?;
        let fits = self.cx.dynamic(t).is_none()
            && self.present_payload(t).is_none()
            && self.may_hold_nothing(t);
        fits.then_some((inner, prop))
    }

    /// `inner?.prop?.<rest>` taking `undefined`, where `inner` may be a view of a nothing:
    /// `undefined` when `inner` is one, else `inner.prop?.<rest>` on the field itself, read in
    /// place. The chain tests `inner` once, and the field's own option once.
    fn nothing_link(
        &mut self,
        inner: &ast::Expr,
        prop: &ast::Ident,
        span: Span,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let mut s = self.link_object(inner, true, |s| s.test_operand(inner, None, Want::Borrow));
        let ty = s.ty;
        // A variable is read where it is; anything else is bound once.
        let (l, mode) = match s.kind {
            H::Local(x, m) => (x, m),
            _ => self.option_binding(&s, ty, "<chain>", false),
        };
        if mode == UseMode::Move && !matches!(s.kind, H::Local(..)) {
            self.force_move(&mut s);
        }
        let read = match mode {
            UseMode::Move => UseMode::Borrow,
            m => m,
        };
        let v = self.mk(H::Local(l, read), ty, span);
        let field = self.member_of(v, prop, Want::Borrow, span);
        let r = self.optional_chain_rest(field, None, true, span, f);
        self.nothing_chain_match(s, (l, mode), r, span)
    }

    /// The guard on the present arm of a match on `sty` (payload `payload` bound to `l`), and
    /// the pattern of the other arm. An option of a type parameter that allows `undefined`
    /// (`x?: T`), or a union with one (`T | Mod<T> | undefined`): at `T = X | null` or
    /// `T = unknown` the present value may be a nothing, which `??` and `?.` take as one, as
    /// in JavaScript. The payload is tested at run time (`Intrinsic::IsNullish`). So is that of
    /// a `T | null` in the program's own code, for the `undefined` of a `T = void`.
    pub(super) fn present_guard(
        &mut self,
        sty: TyId,
        l: hir::LocalId,
        payload: TyId,
        span: Span,
    ) -> (Option<hir::Expr>, hir::Pat) {
        let generic = self.param_payload(sty)
            && (self.param_union(sty)
                || self.void_is_nothing()
                || (self.cx.ty.nothing_of(sty)).is_some_and(|n| n.has_undefined()));
        if !generic {
            return (None, self.nothing_pat(sty, span));
        }
        let b = self.cx.ty.bool_;
        let bound = self.mk(H::Local(l, UseMode::Borrow), payload, span);
        let test = self.intrinsic(hir::Intrinsic::IsNullish, vec![bound], b, span);
        let guard = self.negated(test, true, span);
        (Some(guard), self.pat(P::Wildcard, sty, span))
    }

    /// Does `== null`, `??` or `?.` on a `T | null` here take a `void` in it (`T = void`) as the
    /// `undefined` it is? Not in std, whose `T | null` says whether there is a value
    /// (`Channel<void>.receive()`).
    pub(super) fn void_is_nothing(&self) -> bool {
        !self.cx.scopes[self.module].is_std
    }

    /// `match (s) { l => r (wrapped as `T | undefined`), nothing => undefined }`: the short-circuit of
    /// an optional chain whose rest `r` was checked on the payload bound to `l`.
    pub(super) fn chain_match(
        &mut self,
        s: hir::Expr,
        l: hir::LocalId,
        mode: UseMode,
        payload: TyId,
        r: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        if self.cx.ty.is_bottom(r.ty) && r.ty != self.cx.ty.never {
            return r;
        }
        let (ty, body) = self.chain_value(r, span);
        self.link_match(s, (l, mode, payload), body, ty, span)
    }

    /// The value `r` of a chain that may give `undefined` instead, and the chain's type.
    pub(super) fn chain_value(&mut self, r: hir::Expr, span: Span) -> (TyId, hir::Expr) {
        // A rest that never returns (`hook?.()` of a `() => never`): the chain gives `undefined`
        // where it stops.
        if r.ty == self.cx.ty.never {
            return (self.cx.ty.unit, r);
        }
        // `a?.name[9]`: the chain may give `undefined` anyway.
        let r = self.missing_option(r);
        // The short-circuit gives `undefined`, on a `T | null` object too, as in JavaScript
        // (issue #930). A `T | null` rest: the chain gives `T | null | undefined`.
        let null = self.cx.ty.nothing_of(r.ty) == Some(Nothing::Null);
        if !null && (r.ty == self.cx.ty.unit || self.cx.ty.opt_payload(r.ty).is_some()) {
            return (r.ty, r);
        }
        let t = self.cx.ty.option_of(r.ty, Nothing::Undefined);
        (t, self.mk(H::WrapSome(Box::new(r)), t, span))
    }

    /// The `undefined` of a chain of type `ty` that stops.
    pub(super) fn missing_value(&mut self, ty: TyId, span: Span) -> hir::Expr {
        if ty == self.cx.ty.unit {
            self.unit_expr(span)
        } else {
            self.mk(H::Lit(hir::Lit::Null), ty, span)
        }
    }

    /// `body` (of type `ty`) where `s` holds the value that `l` binds, else `undefined`.
    fn link_match(
        &mut self,
        s: hir::Expr,
        (l, mode, payload): (hir::LocalId, UseMode, TyId),
        body: hir::Expr,
        ty: TyId,
        span: Span,
    ) -> hir::Expr {
        let none_body = self.missing_value(ty, span);
        let sty = s.ty;
        let some = self.pat(P::Binding(l, mode), payload, span);
        let (guard, rest) = self.present_guard(sty, l, payload, span);
        let arms = vec![
            hir::Arm {
                pat: self.present_pat(some, sty, span),
                guard,
                body,
            },
            hir::Arm {
                pat: rest,
                guard: None,
                body: none_body,
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, ty, span)
    }
}

/// `g` or `a.b.c` as written, for a message.
fn path_text(e: &ast::Expr) -> String {
    match &e.kind {
        ast::ExprKind::Ident(id) => id.name.clone(),
        ast::ExprKind::This => "this".to_string(),
        ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => path_text(x),
        ast::ExprKind::Member { object, prop, .. } => {
            format!("{}.{}", path_text(object), prop.name)
        }
        ast::ExprKind::Index { object, .. } => format!("{}[…]", path_text(object)),
        _ => "the value".to_string(),
    }
}

/// Does the place `e` move its value out (its outermost use is `Move`)?
fn moves_out(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Field { mode, .. } | H::Index { mode, .. } | H::UnwrapSome(_, mode) => {
            *mode == UseMode::Move
        }
        H::UnwrapVariant { mode, .. } => *mode == UseMode::Move,
        H::Downcast(x) => moves_out(x),
        _ => false,
    }
}

/// Is `e` (the object of a member read) inside an optional chain: does a link of it, before any
/// parentheses, have a `?.`? The read is then the chain's (`x?.a.b`), checked as one.
pub(crate) fn in_optional_chain(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Member {
            object, optional, ..
        }
        | ast::ExprKind::Index {
            object, optional, ..
        } => *optional || in_optional_chain(object),
        ast::ExprKind::Call {
            callee, optional, ..
        } => *optional || in_optional_chain(callee),
        ast::ExprKind::NonNull(inner) => in_optional_chain(inner),
        _ => false,
    }
}

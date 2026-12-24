//! A property every member of a narrowed union field or element has, read from the value as it
//! is: `while (queue[0].kind === "a") { queue.shift(); console.log(queue[0].kind); }`. A narrowed
//! field or element is checked again where it is read as the members a test left, and stops the
//! program when a call or a write changed it to another; a property each of the union's members
//! has needs no such check, and JavaScript reads the new value's.
//!
//! Only where nothing depends on the type the property has for the narrowed members: where the
//! read is used as it is (`FnCx::as_is_spans`: a log argument, a template), where a `string`, a
//! number, a `boolean` or an `any` is expected, and as the receiver of a string's or a number's
//! member (`xs[0].kind.length`). `const k = xs[0].kind` has the narrowed type, and is checked.

use velt_common::Span;
use velt_syntax::ast;

use super::super::switch::cases::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, LocalId, TyId};

/// What a narrowed value holds ([`FnCx::held_union`]).
struct HeldUnion {
    union: TyId,
    /// It may be a nothing too.
    nullable: bool,
    /// Only a test through an assertion narrowed it ([`FnCx::is_asserted`]).
    asserted: bool,
}

impl FnCx<'_, '_> {
    /// `object`, whose `prop` is read at `span`, from the value as it is (module docs); `None`
    /// when the read needs what a test narrowed `object` to.
    pub(super) fn shared_prop_object(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || !self.has_breakable_narrowing() {
            return None;
        }
        let held = self.held_union(object)?;
        let as_is = self.raw_read == Some(span) || self.as_is_spans.contains(&span);
        let receiver = self.payload_spans.contains(&span);
        let known = exp.is_some_and(|t| self.is_plain(t) || self.cx.dynamic(t).is_some());
        if !(as_is || known || receiver && exp.is_none() || held.asserted) {
            return None;
        }
        if held.nullable {
            return None;
        }
        let mut tys = vec![];
        for m in self.cx.union_members(held.union)? {
            let field = self.cx.field_seen_from(m, &prop.name, None);
            // An interface's, read through its getter (`union_field`).
            let ty = field.map(|(_, t)| t);
            tys.push(ty.or_else(|| self.cx.member_field_ty(m, &prop.name))?);
        }
        let shared = as_is
            || match exp {
                Some(t) => tys.iter().all(|&f| self.converts_to(f, t)),
                // `const { n } = o.a.payload`: the member's where the program needs that.
                None if held.asserted && !receiver => !self.cx.note_guard_call(span, None),
                None => {
                    let one = self.cx.widened(*tys.first()?);
                    self.is_plain(one) && tys.iter().all(|&t| self.cx.widened(t) == one)
                }
            };
        if !shared {
            return None;
        }
        Some(self.unnarrowed(object))
    }

    /// The union that `object` holds, a path, `x!` of one or a checked copy, when a test narrowed
    /// it to some of its members.
    fn held_union(&mut self, object: &ast::Expr) -> Option<HeldUnion> {
        let object = strip_parens(object);
        if let ast::ExprKind::Ident(_) = &object.kind {
            let l = self
                .named_local(object)
                .filter(|l| self.is_checked_copy(*l))?;
            let (union, left) = (self.local_ty(l), self.allowed_members(l)?);
            let some = left.len() < self.cx.union_members(union)?.len();
            return some.then(|| HeldUnion {
                union,
                nullable: false,
                asserted: self.is_asserted(l),
            });
        }
        let (path, present) = match &object.kind {
            ast::ExprKind::NonNull(x) => (strip_parens(x), true),
            _ => (object, false),
        };
        let (union, nullable) = self.narrowed_union_path(path)?;
        let token = self.existing_field_token(path)?;
        Some(HeldUnion {
            union,
            nullable: nullable && !present,
            asserted: self.is_asserted(token),
        })
    }

    /// Was `l`, the token of a path or a copy of one (or the variable it captures), only narrowed
    /// by a test through an assertion (`xs[0]!.kind === "a"`)?
    pub(crate) fn is_asserted(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if f.asserted_paths.contains(&l) {
                return true;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return false,
            }
        }
        false
    }

    /// The members of the union `object` holds, when only a test through an assertion narrowed it.
    fn asserted_members(&mut self, object: &ast::Expr) -> Option<Vec<TyId>> {
        if !self.has_breakable_narrowing() {
            return None;
        }
        let held = self
            .held_union(object)
            .filter(|h| h.asserted && !h.nullable)?;
        self.cx.union_members(held.union)
    }

    /// The object of an assignment to `object.name`, from the value as it is when each member of
    /// its union has the property ([`Self::asserted_members`]).
    pub(super) fn member_assign_receiver(&mut self, object: &ast::Expr, name: &str) -> hir::Expr {
        // Of a variable (`union_field` writes no element of a union), and not `w.id += 1`, which
        // reads it too.
        let shared = matches!(strip_parens(object).kind, ast::ExprKind::Ident(_))
            && !self.f.update_target
            && self.asserted_members(object).is_some_and(|ms| {
                (ms.iter()).all(|&m| self.cx.field_seen_from(m, name, None).is_some())
            });
        match shared {
            true => self.unnarrowed(object),
            false => self.assign_receiver(object),
        }
    }

    /// `object`, whose method `name` is called, from the value as it is, when each member of its
    /// union has the method ([`Self::asserted_members`]: `xs[0]!.hi()` after `xs[0]! instanceof C`).
    pub(in crate::body) fn shared_method_object(
        &mut self,
        object: &ast::Expr,
        name: &str,
    ) -> Option<hir::Expr> {
        let members = self.asserted_members(object)?;
        let all = members.iter().all(|&m| self.is_method_value(m, name));
        all.then(|| self.unnarrowed(object))
    }

    /// `e`, which pattern `p` takes apart, from the value as it is, when each member of its union
    /// has the properties taken ([`Self::asserted_members`]: `const { kind } = xs[0]!`).
    pub(super) fn shared_pattern_object(
        &mut self,
        e: &ast::Expr,
        p: &ast::Pattern,
    ) -> Option<hir::Expr> {
        let ast::PatternKind::Object { fields, rest: None } = &p.kind else {
            return None;
        };
        let members = self.asserted_members(e)?;
        let all = (fields.iter()).all(|(name, _)| {
            let has = |&m: &TyId| self.cx.field_seen_from(m, &name.name, None).is_some();
            members.iter().all(has)
        });
        all.then(|| self.unnarrowed(e))
    }

    /// The operand `inner` of the assertion `inner!` at `span`, borrowed. A path that a test
    /// narrowed to some members of its union is read as them where that type is needed
    /// (`xs[0]!.n`), and as the value that is there where the union will do: an argument, and any
    /// use without a type when the test was one of `inner!` too.
    pub(super) fn asserted_read(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let narrowed = match self.f.field_tokens.is_empty() {
            true => None,
            false => self.narrowed_union_path(strip_parens(inner)),
        };
        let (Some((u, _)), Some(token)) = (narrowed, self.existing_field_token(inner)) else {
            return self.expr(inner, None, Want::Borrow);
        };
        let soft = self.cast_narrowed(token);
        // A type parameter this argument is still to give (`JSON.stringify(xs[0]!)`) asks for none.
        let exp = exp.filter(|t| !self.cx.ty.has_error(*t));
        if !self.needs_payload(span, exp, want, !soft, u) {
            return self.unnarrowed(inner);
        }
        self.payload_expr(inner, None, Want::Borrow)
    }

    /// Path `e` (or `e!`) read as the union it is declared as, whatever a test left of it.
    pub(in crate::body) fn unnarrowed(&mut self, e: &ast::Expr) -> hir::Expr {
        let test = self.field_test.replace(strip_parens(e).span);
        let h = self.as_is_expr(e, None, Want::Borrow);
        self.field_test = test;
        h
    }

    /// Is `t` a string, a number or a `boolean`, not a literal type of one?
    fn is_plain(&self, t: TyId) -> bool {
        let ty = &self.cx.ty;
        t == ty.str_ || t == ty.f64 || t == ty.bool_
    }
}

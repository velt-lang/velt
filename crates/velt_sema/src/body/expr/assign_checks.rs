//! Checks of assignment targets split out of `assign.rs`: writes to static fields,
//! the field writes `crate::object_copies` needs to know about, `a ??= b` on a place, and the
//! literal a plain assignment's value is.

use velt_syntax::ast;

use velt_common::{Diagnostic, Span};

use super::accessor_rmw::{block, stmt};
use super::assign::AssignTarget;
use super::assign_paths::is_pure_place;
use crate::body::narrow::nothing_word;
use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// What `assign_as` checks first: `a ??= b` (likewise `&&=`, `||=`) on a target whose object
    /// or index has an effect, and a field write of a constructor (`ctor_logical`).
    pub(super) fn logical_prelude(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<(hir::Expr, bool)> {
        if let Some(r) = self.cast_null_assign(op, target, value, as_value, span) {
            return Some(r);
        }
        self.hoisted_logical(op, target, value, as_value, span)
            .or_else(|| self.ctor_logical(op, target, value, as_value, span))
    }

    /// `q[i++] ??= v` (likewise `&&=`, `||=`, and `f().a ??= v`): the object, then the index,
    /// evaluated once into temporaries, as JavaScript evaluates them, and the assignment made on
    /// `#target[#key]`, which reading twice has no effect (#2296).
    fn hoisted_logical(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<(hir::Expr, bool)> {
        use ast::ExprKind as E;
        let Some(ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish) = op else {
            return None;
        };
        self.push_scope();
        let mut stmts = vec![];
        let bound = self.read_twice(target, &mut stmts);
        let r = bound.map(|t| self.assign_as(op, &t, value, as_value, span));
        self.pop_scope();
        if let Some((h, valued)) = r {
            return Some((self.with_temps_value(stmts, h), valued));
        }
        if is_pure_place(target) {
            return None;
        }
        let t = super::object_builtins::strip_parens(target);
        let (object, index, prop) = match &t.kind {
            E::Index {
                object,
                index,
                more,
                optional: false,
            } if more.is_empty() => (object, Some(index), None),
            E::Member {
                object,
                prop,
                optional: false,
            } => (object, None, Some(prop)),
            _ => return None,
        };
        self.push_scope();
        let mut stmts = vec![];
        let object = match is_pure_place(object) {
            true => (**object).clone(),
            false => {
                let h = self.expr(object, None, Want::Borrow);
                self.temp_ident("#target", h, &mut stmts)
            }
        };
        let kind = match (index, prop) {
            (Some(index), _) => E::Index {
                object: Box::new(object),
                index: Box::new(match super::assign_paths::is_pure_value(index) {
                    true => (**index).clone(),
                    false => {
                        let h = self.expr(index, None, Want::Move);
                        self.temp_ident("#key", h, &mut stmts)
                    }
                }),
                more: vec![],
                optional: false,
            },
            (None, prop) => E::Member {
                object: Box::new(object),
                prop: prop.expect("ICE: a member target without its name").clone(),
                optional: false,
            },
        };
        let target = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: t.span,
        };
        let (h, valued) = self.assign_as(op, &target, value, as_value, span);
        self.pop_scope();
        Some((self.with_temps_value(stmts, h), valued))
    }

    /// `Type.NAME = v` (or `this.NAME = v` in a static method) on a static field: its slot when
    /// it is a `static` of that class (module state, as a module-level `let`), `Some(None)`
    /// after reporting a write to a `static readonly` one or to one the class inherits; `None`
    /// when `Type.NAME` is no static field of `Type`.
    pub(super) fn static_field_target(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
    ) -> Option<Option<hir::Expr>> {
        let d = match (&object.kind, self.static_this) {
            (ast::ExprKind::This, Some((this, _))) => this,
            (ast::ExprKind::Ident(id), _) if !self.is_local_name(&id.name) => {
                let Some(crate::ctx::Item::Def(d)) = self.lookup_item(&id.name, id.span) else {
                    return None;
                };
                d
            }
            _ => return None,
        };
        let cname = self.cx.adt(d)?.name.clone();
        let Some(&g) = self.cx.adt(d)?.statics.get(&prop.name) else {
            return self.inherited_static_write(d, &cname, object, prop);
        };
        if self.cx.global(g).is_some_and(|g| g.mutable) {
            let place = self.static_field(d, prop, Want::BorrowMut, object.span.to(prop.span))?;
            return Some(Some(place));
        }
        self.cx.err(
            format!(
                "cannot assign to `{cname}.{}`: it is a `static readonly` field",
                prop.name
            ),
            prop.span,
        );
        Some(None)
    }

    /// A write to static field `prop` that class `d` (named `cname`) inherits: in JavaScript it
    /// creates a static field of `d` itself, which Velt does not support yet (reported).
    fn inherited_static_write(
        &mut self,
        d: DefId,
        cname: &str,
        object: &ast::Expr,
        prop: &ast::Ident,
    ) -> Option<Option<hir::Expr>> {
        let mut cur = self.cx.class_of(self.cx.adt(d)?.base?)?.0;
        for _ in 0..64 {
            if self.cx.adt(cur)?.statics.contains_key(&prop.name) {
                break;
            }
            cur = self.cx.class_of(self.cx.adt(cur)?.base?)?.0;
        }
        let owner = self.cx.adt(cur)?.name.clone();
        let p = &prop.name;
        let g = *self.cx.adt(cur)?.statics.get(p)?;
        if !self.cx.global(g).is_some_and(|g| g.mutable) {
            // TypeScript's TS2540 comes first: the field can't be assigned anywhere.
            self.cx.err(
                format!("cannot assign to `{cname}.{p}`: it is a `static readonly` field (of `{owner}`)"),
                prop.span,
            );
            return Some(None);
        }
        let via = match object.kind {
            ast::ExprKind::This => format!(
                "`this` in a static method is the class it is called on, here `{cname}`, so "
            ),
            _ => String::new(),
        };
        let d = Diagnostic::error(
                format!("cannot assign to `{cname}.{p}`: `{p}` is a static field of `{owner}`, which `{cname}` inherits"),
                prop.span,
            )
            .with_note(format!("{via}in JavaScript this assignment creates a static field `{p}` of `{cname}` itself and leaves `{owner}.{p}` as it is; Velt does not support that yet"))
            .with_note(format!("assign `{owner}.{p}`, or declare `static {p}` in `{cname}`"));
        // In a subclass's copy of a static method (`collect::static_this`), the write happens
        // only if the copy runs: reported once the program calls or names it
        // (`body::static_copy_uses`). Until then the copy writes `owner`'s field, which keeps
        // its body well formed.
        if let (ast::ExprKind::This, Some(copy)) = (&object.kind, self.body_def) {
            if self.cx.static_copy_of.contains_key(&copy) {
                self.cx.copy_diags.push((copy, d));
                let span = object.span.to(prop.span);
                return Some(self.static_field(cur, prop, Want::BorrowMut, span));
            }
        }
        self.cx.error(d);
        Some(None)
    }

    /// Remember an assignment to field `prop` of an object type (or of a type parameter, which
    /// may be one) for the copies of `crate::object_copies`, and of a type parameter, which may
    /// be a struct, for `struct_tuples::check_field_writes`.
    pub(super) fn note_field_write(&mut self, ty: TyId, prop: &ast::Ident) {
        let ty = match self.cx.ty.kind(ty) {
            TyKind::Param(_) => {
                if let Some(f) = self.body_def {
                    self.cx.param_field_writes.push((f, ty));
                }
                None
            }
            _ if self.cx.is_object_type(ty) => Some(ty),
            _ => return,
        };
        self.cx
            .object_copies
            .writes
            .push(crate::object_copies::Write {
                ty,
                name: prop.name.clone(),
                span: prop.span,
                dynamic: false,
                checkable: true,
                view: false,
                iface: None,
                holder: None,
            });
    }

    /// `a ??= b` (likewise `&&=`, `||=`) on a `weak` field, as JavaScript defines it:
    /// `a ?? (a = b)`. The inner assignment checks `b` as a borrow (`weak_field_place`), so a
    /// local at its last use keeps its object, which `a = a ?? b` would move into the field and
    /// free at once. Its value is the field's.
    pub(super) fn weak_logical_assign(
        &mut self,
        op: ast::BinaryOp,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let write = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Assign {
                op: None,
                target: Box::new(target.clone()),
                value: Box::new(value.clone()),
            },
            span,
        };
        let e = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Binary {
                op,
                lhs: Box::new(target.clone()),
                rhs: Box::new(write),
            },
            span,
        };
        self.expr(&e, None, Want::Move)
    }

    /// `a ??= b` on a place (`checked` is the target as resolved; not a record key).
    pub(super) fn logical_assign(
        &mut self,
        op: ast::BinaryOp,
        checked: Option<AssignTarget>,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        // `a ??= b` is `a = a ?? b` (likewise `&&=`, `||=`), and the assignment narrows `a`
        // as usual. That reads the target twice, which is only right when reading it has no
        // effect (JS evaluates `xs[f()]` once).
        // A target in error (`o?.x ??= 1`, an invalid left-hand side) is reported once, below.
        if checked.is_some() && !is_pure_place(target) {
            self.cx.error(
                Diagnostic::error(
                    "`??=`, `||=` and `&&=` are not supported yet on this target: reading it again has an effect",
                    target.span,
                )
                .with_note("store the object or index in a variable first: `const k = f(); m[k] ??= v;` (an optional chain or an index list counts too)"),
            );
            self.expr(value, None, Want::Borrow);
            return self.error_expr(span);
        }
        // A target in error is reported once, here.
        match checked {
            None => {
                self.expr(value, None, Want::Borrow);
                return self.error_expr(span);
            }
            Some(
                AssignTarget::Place(_)
                | AssignTarget::Record(_)
                | AssignTarget::Setter(_)
                | AssignTarget::Indexer(_)
                | AssignTarget::Dynamic(..)
                | AssignTarget::Keyed(..),
            ) => {}
        }
        // `b[i] ||= v` on an integer array: `if (!b[i]) b[i] = v`, whose store converts an `any`
        // `v` (element_store.rs).
        // A freezable type's field (`frozen_write.rs`): the same, so that only a write tests the
        // frozen mark, inside the branch.
        if let Some(AssignTarget::Place(p)) = &checked {
            // The write tests the mark again, after its value (`frozen_after_value`).
            let frozen = self.take_frozen_guard(target.span).is_some();
            if frozen || self.logical_element_store(p) {
                let cond = self.decides(op, target.clone(), span);
                let write = self.assign(None, target, value, span);
                let stmts = vec![stmt(hir::StmtKind::Expr(write), span)];
                let unit = self.cx.ty.unit;
                let then = self.mk(H::Block(block(stmts, None, span)), unit, span);
                let els = self.mk(H::Block(block(vec![], None, span)), unit, span);
                let kind = H::If {
                    cond: Box::new(cond),
                    then: Box::new(then),
                    els: Box::new(els),
                };
                return self.mk(kind, unit, span);
            }
        }
        let rhs = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Binary {
                op,
                lhs: Box::new(target.clone()),
                rhs: Box::new(value.clone()),
            },
            span: value.span,
        };
        // The write checks the target again: what it reports twice (a readonly field) once.
        let mark = self.cx.diags.len();
        let h = self.assign(None, target, &rhs, span);
        let (before, after) = self.cx.diags.split_at(mark);
        let again = |d: &velt_common::Diagnostic| {
            before.iter().any(|b| {
                b.message == d.message
                    && b.labels.first().map(|l| l.span) == d.labels.first().map(|l| l.span)
            })
        };
        let kept: Vec<_> = after.iter().filter(|d| !again(d)).cloned().collect();
        self.cx.diags.truncate(mark);
        self.cx.diags.extend(kept);
        h
    }
}

/// The literal a plain assignment's value `value` is (`b = null`, `b = c = 0`, through
/// parentheses), which the assignment's own value then is.
pub(super) fn assigned_literal(op: Option<ast::BinaryOp>, value: &ast::Expr) -> Option<&ast::Expr> {
    if op.is_some() {
        return None;
    }
    match &value.kind {
        ast::ExprKind::Paren(inner) => assigned_literal(None, inner),
        ast::ExprKind::Assign { op, value, .. } => assigned_literal(*op, value),
        ast::ExprKind::Lit(_) => Some(value),
        _ => nothing_word(value).map(|_| value),
    }
}

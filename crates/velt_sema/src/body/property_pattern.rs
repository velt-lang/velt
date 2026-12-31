//! Object patterns that read properties rather than fields (`const { length } = xs;`, a getter
//! of a class): JavaScript's destructuring reads each key as a property, so a value whose type
//! lacks one of the pattern's keys as a field is taken apart key by key, each binding declared
//! from `value.key` as a property read would produce it.
//!
//! A value that is a variable or a field path of one is read in place for each key; any other
//! value is first held in a hidden temporary, so it is evaluated once, as in JS.

use velt_syntax::ast;

use super::pattern::BindCtx;
use super::places::{is_path, is_place};
use super::{FnCx, Want};
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, UseMode};

impl FnCx<'_, '_> {
    /// Does destructuring a value of type `ty` with the object pattern `fields` need property
    /// reads (a key that is not a field: `length`, a getter)?
    pub(super) fn reads_properties(
        &mut self,
        ty: hir::TyId,
        fields: &[(ast::Ident, ast::Pattern)],
    ) -> bool {
        if self.cx.ty.is_bottom(ty) || self.cx.ty.opt_payload(ty).is_some() {
            return false;
        }
        fields.iter().any(|(key, _)| {
            self.field_of(ty, &key.name).is_none()
                || (key.name == "message"
                    && (self.message_is_property(ty) || self.is_plain_error(ty)))
        })
    }

    /// Does it where a pattern has no such reads: on a member of a union, by a getter, or of a
    /// `length`?
    pub(super) fn read_by_getters(
        &mut self,
        ty: hir::TyId,
        fields: &[(ast::Ident, ast::Pattern)],
    ) -> bool {
        let union = self.cx.union_def(ty).is_some();
        let long = ty == self.cx.ty.str_ || self.cx.ty.array_elem(ty).is_some();
        let read = |s: &mut Self, key: &str| long && key == "length" || s.has_getter(ty, key);
        self.reads_properties(ty, fields)
            && (union || (fields.iter()).any(|(key, _)| read(self, &key.name)))
    }

    /// When the object pattern `fields` takes a method or a key of a record out of `init`, or takes
    /// a part of it apart in turn (checked from `e`; `const { insert } = options;`), the value to
    /// take it apart from by member expressions (`pattern_defaults.rs` `object_decls`), so that a
    /// method is read as a function value (`method_value.rs`): `e` itself when it is a variable or a
    /// path of fields (read in place, and named so in notes), else a hidden temporary holding `init`.
    pub(super) fn method_source(
        &mut self,
        fields: &[(ast::Ident, ast::Pattern)],
        e: &ast::Expr,
        init: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> Option<ast::Expr> {
        let ty = init.ty;
        // A record's too: each is declared as `const id = r.id` is, whose reads and tests know a
        // value that may be missing (`record_present.rs`).
        if self.record_args(ty).is_none()
            && !fields
                .iter()
                .any(|(key, sub)| apart(sub) || self.is_method_value(ty, &key.name))
        {
            return None;
        }
        Some(self.held_source(e, init, false, out))
    }

    /// `init`, checked from `e`, as an expression to read parts of: `e` itself when it is a variable
    /// or a path of fields, else a hidden temporary holding it. One too for a variable or a field that
    /// may get another value meanwhile, where a read may run code (`runs`): the parts are the
    /// object's that was there at the start.
    pub(super) fn held_source(
        &mut self,
        e: &ast::Expr,
        init: hir::Expr,
        runs: bool,
        out: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        if is_path(&init) {
            let held = self.keeps_value(&init) || self.one_owner(init.ty);
            return match runs && !held {
                true => self.temp_with(e.clone(), None, out),
                false => e.clone(),
            };
        }
        let span = init.span;
        let name = ast::Ident {
            name: format!("#d{}", self.f.locals.len()),
            span,
        };
        self.hidden_local(name.clone(), init, false, out);
        ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Ident(name),
            span,
        }
    }

    /// Has a value of type `ty` one owner, as it holds a promise? Not an object of a class, or an
    /// interface's: it is counted.
    fn one_owner(&mut self, ty: hir::TyId) -> bool {
        let members = self.cx.union_members(ty).unwrap_or_else(|| vec![ty]);
        members.into_iter().any(|m| {
            let counted = self.cx.class_of(m).is_some() || self.cx.iface_member(m).is_some();
            !counted && self.cx.owns_resource(m)
        })
    }

    /// Is `e` a constant, or `this`, which holds one value for good?
    fn keeps_value(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::Local(l, _) => {
                use super::LocalKind::{Bind, Const, Elem, This, Using};
                let mutable = self.f.locals[l.0 as usize].mutable;
                !mutable && matches!(self.local_kind(*l), Const | Using | This | Bind | Elem)
            }
            H::Global(d) => self.cx.global(*d).is_some_and(|g| !g.mutable),
            _ => false,
        }
    }

    /// Of a pattern of several names: may reading `fields` of a value of type `ty`, or what is taken
    /// apart further in them, run a getter: a class's, one of a union's member's, or an interface's?
    pub(super) fn runs_getters(
        &mut self,
        ty: hir::TyId,
        fields: &[(ast::Ident, ast::Pattern)],
    ) -> bool {
        let several = fields.len() > 1 || fields.iter().any(|(_, sub)| apart(sub));
        several
            && fields
                .iter()
                .any(|(key, sub)| match self.field_of(ty, &key.name) {
                    Some((_, t)) => self.calls_getters(sub, t),
                    None => {
                        self.record_args(ty).is_none()
                            && key.name != "length"
                            && !self.is_method_value(ty, &key.name)
                    }
                })
    }

    /// `kind { k1: p1, k2: p2 } = init;` as `kind p1 = init.k1; kind p2 = init.k2;`.
    pub(super) fn property_decls(
        &mut self,
        kind: ast::VarKind,
        fields: &[(ast::Ident, ast::Pattern)],
        init: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) {
        let obj = if is_path(&init) {
            init
        } else {
            let span = init.span;
            let name = ast::Ident {
                name: format!("#d{}", self.f.locals.len()),
                span,
            };
            let ty = init.ty;
            let l = self.hidden_local(name, init, false, out);
            self.mk(H::Local(l, UseMode::Borrow), ty, span)
        };
        let mutable = kind == ast::VarKind::Let;
        let union_ty = obj.ty;
        let mut bound = vec![];
        for (key, sub) in fields {
            let value = self.member_of(obj.clone(), key, Want::Borrow, key.span);
            let ctx = BindCtx::Let {
                mutable,
                place: is_place(&value),
            };
            let pat = self.pattern(sub, value.ty, ctx);
            if let hir::PatKind::Binding(l, _) = pat.kind {
                bound.push((key.name.clone(), l));
            }
            out.push(hir::Stmt {
                kind: S::LetPat {
                    pat: Box::new(pat),
                    init: Box::new(value),
                },
                span: sub.span,
            });
        }
        if kind == ast::VarKind::Const {
            self.note_destructured_discriminants(union_ty, &bound);
        }
    }

    /// [`Self::note_destructured_discriminants`] of the names that `kind fields = …;` of a `ty`
    /// declared one by one.
    pub(super) fn note_names_apart(
        &mut self,
        kind: ast::VarKind,
        fields: &[(ast::Ident, ast::Pattern)],
        ty: hir::TyId,
    ) {
        if kind != ast::VarKind::Const || self.cx.union_def(ty).is_none() {
            return;
        }
        let mut bound = vec![];
        for (key, sub) in fields {
            if let ast::PatternKind::Ident(name) = &sub.kind {
                let local = self.declared_local(&name.name);
                bound.extend(local.map(|l| (key.name.clone(), l)));
            }
        }
        self.note_destructured_discriminants(ty, &bound);
    }

    /// `const { value, done } = r` with `r` of a union discriminated by the `bool` field `done`:
    /// records which other bindings a test of `done` shows to be not null, as TypeScript
    /// narrows destructured discriminated unions (issue #1114). A binding is recorded for a
    /// value of `done` when every member with that value has its field with exactly the
    /// binding's payload type (so a `T` that is itself nullable is never narrowed).
    fn note_destructured_discriminants(&mut self, u: hir::TyId, bound: &[(String, LocalId)]) {
        let Some(members) = self.cx.union_members(u) else {
            return;
        };
        for (dkey, dl) in bound {
            let Some(values) = self.cx.discriminant_values(u, dkey) else {
                continue;
            };
            let bools: Option<Vec<bool>> = values
                .iter()
                .map(|v| match v {
                    hir::LitValue::Bool(b) => Some(*b),
                    _ => None,
                })
                .collect();
            let Some(bools) = bools else {
                continue;
            };
            let mut facts = vec![];
            for (key, l) in bound.iter().filter(|(k, _)| k != dkey) {
                let Some(payload) = self.cx.ty.opt_payload(self.local_ty(*l)) else {
                    continue;
                };
                for b in [true, false] {
                    let mut with = members.iter().zip(&bools).filter(|(_, v)| **v == b);
                    let mut any = false;
                    let all = with.all(|(m, _)| {
                        any = true;
                        self.cx.field_of(*m, key).is_some_and(|(_, t)| t == payload)
                    });
                    if any && all {
                        facts.push((b, *l));
                    }
                }
            }
            if !facts.is_empty() {
                self.f.destructured_discriminants.insert(*dl, facts);
            }
        }
    }
}

/// Is what `p` stands for taken apart in turn?
fn apart(p: &ast::Pattern) -> bool {
    matches!(
        p.kind,
        ast::PatternKind::Object { .. } | ast::PatternKind::Array { .. }
    )
}

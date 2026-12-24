//! Type guards held by a constant: `const isFile = (e: Entry): e is File => e.kind === "file"`,
//! or a constant declared with a guard's type (`const isFile: (e: Entry) => e is File = …`). A
//! function type doesn't keep the predicate its result was written with, so it is read from the
//! constant's declaration. A call of the constant narrows as a call of a function declared with
//! the predicate does (`predicates`), and it guards as a callback (`expr/guard_callback.rs`).

use velt_syntax::ast;

use super::locals::frame_lookup;
use super::recheck::Mark;
use super::{FnCx, LocalKind};
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{self, LocalId, TyId};
use crate::resolve::TyEnv;

impl FnCx<'_, '_> {
    /// Notes what the constant `local`, declared as `v` with the value `h`, holds, for its reads.
    pub(super) fn note_const_init(&mut self, local: LocalId, v: &ast::VarDecl, h: &hir::Expr) {
        if let Some(e) = &v.init {
            self.note_held_iter(local, e, h);
            self.note_const_strings(local, e);
        }
        self.note_guard_const(local, v);
    }

    /// Records that the constant `local`, declared as `v`, holds a type guard.
    fn note_guard_const(&mut self, local: LocalId, v: &ast::VarDecl) {
        let Some((ty, index)) = written_guard(v.ty.as_ref(), v.init.as_ref()) else {
            return;
        };
        if let Some(t) = self.resolve_quiet(ty) {
            self.f.guard_consts.insert(local, (t, index));
        }
    }

    /// The type and the parameter's index of the predicate of the constant `callee` names, when
    /// it holds a guard.
    pub(super) fn guard_const(&mut self, callee: &ast::Expr) -> Option<(TyId, usize)> {
        let ast::ExprKind::Ident(id) = &callee.kind else {
            return None;
        };
        if self.is_local_name(&id.name) {
            // The constant's own frame, looking through the captures of closures.
            let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
            return (frames.filter_map(|f| Some((f, frame_lookup(f, &id.name)?))))
                .find(|(f, l)| f.kinds[l.0 as usize] != LocalKind::Capture)
                .and_then(|(f, l)| f.guard_consts.get(&l).copied());
        }
        let Some(Item::Def(d)) = self.cx.lookup_item_at(self.module, &id.name, id.span) else {
            return None;
        };
        let DefInfo::Global(g) = &self.cx.info[d.0 as usize] else {
            return None;
        };
        if g.mutable {
            return None;
        }
        let (module, (ty, index)) = (g.module, written_guard(g.src.ann, g.src.init)?);
        // Resolved again here (its errors were reported with the constant), quietly.
        let mark = Mark::here(self.cx);
        let t = self.cx.resolve_type(ty, &TyEnv::new(module, &[]));
        mark.rollback(self.cx);
        (!self.cx.ty.has_error(t)).then_some((t, index))
    }
}

/// The type and the parameter's index of the predicate written on a constant with the type
/// `ann` and the value `init`.
fn written_guard<'a>(
    ann: Option<&'a ast::TypeExpr>,
    init: Option<&'a ast::Expr>,
) -> Option<(&'a ast::TypeExpr, usize)> {
    match (ann.map(|t| &t.kind), init) {
        // A function type doesn't keep its parameters' names: with one, it is that one.
        (Some(ast::TypeExprKind::Function { params, ret, .. }), _) => match &ret.kind {
            ast::TypeExprKind::Predicate {
                ty: Some(ty),
                asserts: false,
                ..
            } if params.len() == 1 => Some((ty, 0)),
            _ => None,
        },
        (Some(_), _) => None,
        (None, Some(e)) => arrow_guard(e),
        (None, None) => None,
    }
}

/// The type and the parameter's index of the predicate `x is T` the arrow `e` is written with.
pub(super) fn arrow_guard(e: &ast::Expr) -> Option<(&ast::TypeExpr, usize)> {
    match &e.kind {
        ast::ExprKind::Paren(inner) => arrow_guard(inner),
        ast::ExprKind::Arrow {
            type_params,
            params,
            ret: Some(ret),
            is_async: false,
            ..
        } if type_params.is_empty() => {
            let ast::TypeExprKind::Predicate {
                param,
                ty: Some(ty),
                asserts: false,
            } = &ret.kind
            else {
                return None;
            };
            let index = params.iter().position(|p| p.name.name == param.name)?;
            Some((ty, index))
        }
        _ => None,
    }
}

//! Type guards held by a constant: `const isFile = (e: Entry): e is File => e.kind === "file"`,
//! or a constant declared with a guard's type (`const isFile: (e: Entry) => e is File = …`). A
//! function type doesn't keep the predicate its result was written with, so it is read from the
//! constant's declaration. So is one that a constant object holds (`const checks = { isFile }`,
//! called as `checks.isFile(e)`), and one under another name (`const isDoc = isFile`). A call of the constant narrows as a call of a function declared with
//! the predicate does (`predicates`), and it guards as a callback (`expr/guard_callback.rs`).

use velt_syntax::ast;

use super::locals::frame_lookup;
use super::recheck::Mark;
use super::{FnCx, LocalKind};
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::extra_keys::named::Constant;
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

    /// Notes what object the variable `local`, declared with the value `h`, is made of
    /// (`crate::extra_keys::named`).
    pub(super) fn note_local_made_of(&mut self, local: LocalId, h: &hir::Expr) {
        if !self.cx.scopes[self.module].is_std {
            if let Some(span) = super::locals::declared(&self.f, local) {
                let at = self.made_of_local(h);
                self.cx.note_made_of(Constant::Local(span), h, at);
            }
        }
    }

    /// Records the type guards that the constant `local`, declared as `v`, holds.
    fn note_guard_const(&mut self, local: LocalId, v: &ast::VarDecl) {
        if let Some((ty, index)) = written_guard(v.ty.as_deref(), v.init.as_ref()) {
            if let Some(t) = self.resolve_quiet(ty) {
                let own = (local, String::new());
                self.f.guard_consts.insert(own, (t, index));
            }
            return;
        }
        let (None, Some(e)) = (&v.ty, &v.init) else {
            return;
        };
        for (key, value) in held(e) {
            let found = match value {
                Held::Arrow(ty, index) => self.resolve_quiet(ty).map(|t| (t, index)),
                Held::Name(id) => self.named_guard(id, 0),
            };
            if let Some(found) = found {
                self.f.guard_consts.insert((local, key.into()), found);
            }
        }
    }

    /// The type and the parameter's index of the predicate of the constant `callee` names, or
    /// of the property of a constant object it names (`checks.isFile`), when that is a guard.
    pub(super) fn guard_const(&mut self, callee: &ast::Expr) -> Option<(TyId, usize)> {
        match &callee.kind {
            ast::ExprKind::Ident(id) => self.held_guard(id, "", 0),
            ast::ExprKind::Member {
                object,
                prop,
                optional: false,
            } => match &object.kind {
                ast::ExprKind::Ident(id) => self.held_guard(id, &prop.name, 0),
                _ => None,
            },
            _ => None,
        }
    }

    /// The predicate of the guard `id` names, a constant's or a function's ([`Self::guard_const`]),
    /// `depth` names after the first.
    fn named_guard(&mut self, id: &ast::Ident, depth: u32) -> Option<(TyId, usize)> {
        if let Some(found) = self.held_guard(id, "", depth) {
            return Some(found);
        }
        let name = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Ident(id.clone()),
            span: id.span,
        };
        let (ty, index) = self.predicate_of(&name, false)?;
        Some((ty?, index))
    }

    /// The predicate of the guard the constant `id` is (`key` empty) or holds as its property
    /// `key`.
    fn held_guard(&mut self, id: &ast::Ident, key: &str, depth: u32) -> Option<(TyId, usize)> {
        if self.is_local_name(&id.name) {
            // The constant's own frame, looking through the captures of closures.
            let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
            return (frames.filter_map(|f| Some((f, frame_lookup(f, &id.name)?))))
                .find(|(f, l)| f.kinds[l.0 as usize] != LocalKind::Capture)
                .and_then(|(f, l)| f.guard_consts.get(&(l, key.to_string())).copied());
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
        let (module, ann, init) = (g.module, g.src.ann, g.src.init);
        let own = written_guard(ann, init).filter(|_| key.is_empty());
        let (ty, index) = match own {
            Some(w) => w,
            None if ann.is_some() => return None,
            None => match held(init?).into_iter().rfind(|(k, _)| *k == key)?.1 {
                Held::Arrow(ty, index) => (ty, index),
                // Names of its own module are looked up here; constants may name each other in
                // a circle.
                Held::Name(n) if module == self.module && depth < 8 => {
                    return self.named_guard(n, depth + 1);
                }
                Held::Name(_) => return None,
            },
        };
        // Resolved again here (its errors were reported with the constant), quietly.
        let mark = Mark::here(self.cx);
        let t = self.cx.resolve_type(ty, &TyEnv::new(module, &[]));
        mark.rollback(self.cx);
        (!self.cx.ty.has_error(t)).then_some((t, index))
    }
}

/// A value that may be a guard: an arrow written with a predicate (its type and its parameter's
/// index), or a name.
enum Held<'a> {
    Arrow(&'a ast::TypeExpr, usize),
    Name(&'a ast::Ident),
}

/// The values that may be guards in a constant's value `e`: itself, by the empty key, or the
/// properties of an object literal.
fn held(e: &ast::Expr) -> Vec<(&str, Held<'_>)> {
    fn value(e: &ast::Expr) -> Option<Held<'_>> {
        match &e.kind {
            ast::ExprKind::Ident(id) => Some(Held::Name(id)),
            _ => arrow_guard(e).map(|(ty, index)| Held::Arrow(ty, index)),
        }
    }
    let ast::ExprKind::Object(props) = &e.kind else {
        return value(e).map(|v| ("", v)).into_iter().collect();
    };
    // What a spread or a computed key after a property puts there isn't known.
    let known = (props.iter()).rposition(|p| {
        !matches!(
            p,
            ast::ObjectProp::KeyValue(..)
                | ast::ObjectProp::Shorthand(_)
                | ast::ObjectProp::Method(_)
        )
    });
    (props.iter().skip(known.map_or(0, |k| k + 1)))
        .filter_map(|p| match p {
            ast::ObjectProp::KeyValue(k, v) => Some((k.name.as_str(), value(v)?)),
            ast::ObjectProp::Shorthand(k) => Some((k.name.as_str(), Held::Name(k))),
            _ => None,
        })
        .collect()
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

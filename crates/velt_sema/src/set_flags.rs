//! Fields a constructor assigns with `??=` or `||=` where they may be unassigned (#4157, #4191).
//!
//! JavaScript reads `undefined` from a field nothing assigned yet, so `this.n ??= 3` assigns it
//! after `if (c) this.n = 1` or `this.init(c)` left it out. A slot of a pointer type tells by
//! itself (`Intrinsic::FieldUnset`); a `number`, a `string`, a `boolean`, an enum, a union or a
//! plain object has no value left to say so. A class whose constructor has such an operator, other
//! than one that is the field's first write (`body/ctor_first_write.rs`), gets a private `boolean`
//! field beside the field: `false` in a new object, set by every store of the field through a
//! variable (`this.n = …` in the class's code and its closures, `c.n = …` elsewhere), and read by
//! the operator alone. No other class changes.
//!
//! A store through any other expression (`o.c.n = …`) or through `any` doesn't set it: that takes
//! code that got hold of the object while its constructor runs, by other means than a variable.

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::FieldInfo;
use crate::hir::{self, DefId, ExprKind as E, TyKind};
use crate::visit;

/// The name of the field that tells whether field `f` is assigned: no program can write it, and
/// everything that lists an object's fields leaves private names out.
pub fn flag_name(f: &str) -> String {
    format!("{}{f} is set", ast::PRIVATE_NAME_PREFIX)
}

/// Is `name` one of [`flag_name`]?
pub(crate) fn is_flag(name: &str) -> bool {
    name.starts_with(ast::PRIVATE_NAME_PREFIX) && name.ends_with(" is set")
}

/// The flags of class `d` (declared by `decl`), whose own fields are `fields`: one for each field a
/// `??=` or `||=` of its constructor may find unassigned.
pub(crate) fn flags(
    cx: &Ctx,
    d: DefId,
    decl: &ast::TypeDecl,
    fields: &[FieldInfo],
) -> Vec<FieldInfo> {
    let std = cx.adt(d).is_some_and(|a| cx.scopes[a.module].is_std);
    let Some(ctor) = decl.constructor.as_ref().filter(|_| !std) else {
        return vec![];
    };
    let own: Vec<String> = (fields.iter().filter(|f| !f.has_default))
        .map(|f| f.name.clone())
        .collect();
    let all: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
    let (first, logical) = crate::body::ctor_first_writes(&ctor.body, &own, &all);
    let mut out: Vec<FieldInfo> = vec![];
    for (at, name, and) in logical {
        let flag = flag_name(&name);
        if and || first.contains(&at) || out.iter().any(|f| f.name == flag) {
            continue;
        }
        let Some(f) = fields.iter().find(|f| f.name == name && !f.has_default) else {
            continue;
        };
        out.push(FieldInfo {
            name: flag,
            ty: cx.ty.bool_,
            declared: cx.ty.bool_,
            readonly: false,
            private_to: Some(d),
            weak: false,
            ..f.clone()
        });
    }
    out
}

/// The flag of the field a store to `place` writes, as a place.
pub(crate) fn flag_of(cx: &Ctx, place: &hir::Expr) -> Option<hir::Expr> {
    let E::Field { base, index, .. } = &place.kind else {
        return None;
    };
    let (E::Local(..), TyKind::Adt(d, _)) = (&base.kind, cx.ty.kind(base.ty)) else {
        return None;
    };
    let fields = &cx.adt(*d)?.fields;
    let flag = flag_name(&fields.get(*index as usize)?.name);
    let k = fields.iter().position(|f| f.name == flag)?;
    let mut to = place.clone();
    to.ty = cx.ty.bool_;
    if let E::Field { index, .. } = &mut to.kind {
        *index = k as u32;
    }
    Some(to)
}

/// Makes each store of a field with a flag in the checked body `block` set the flag after it.
pub(crate) fn mark_stores(cx: &Ctx, block: &mut hir::Block) {
    // The visit goes on into the block a store is put in, where the store comes first.
    let mut marked = false;
    visit::exprs_mut(block, &mut |e| {
        if std::mem::take(&mut marked) {
            return;
        }
        let (E::Assign { place, .. } | E::CompoundAssign { place, .. }) = &e.kind else {
            return;
        };
        let Some(flag) = flag_of(cx, place) else {
            return;
        };
        let (span, unit) = (e.span, cx.ty.unit);
        let mk = |kind, ty| hir::Expr { kind, ty, span };
        let set = E::Assign {
            place: Box::new(flag),
            value: Box::new(mk(E::Lit(hir::Lit::Bool(true)), cx.ty.bool_)),
        };
        let none = hir::Block {
            stmts: vec![],
            value: None,
            span,
        };
        let store = std::mem::replace(e, mk(E::Block(none), unit));
        let stmts = [store, mk(set, unit)]
            .map(|e| hir::Stmt {
                kind: hir::StmtKind::Expr(e),
                span,
            })
            .into();
        *e = mk(
            E::Block(hir::Block {
                stmts,
                value: None,
                span,
            }),
            unit,
        );
        marked = true;
    });
}

//! Fields a constructor assigns with `??=` or `||=` where they may be unassigned (#4157, #4191).
//!
//! JavaScript reads `undefined` from a field nothing assigned yet, so `this.n ??= 3` assigns it
//! after `if (c) this.n = 1` or `this.init(c)` left it out. A slot of a pointer type tells by
//! itself (`Intrinsic::FieldUnset`); a `number`, a `string`, a `boolean`, an enum, a union or a
//! plain object has no value left to say so. A class whose constructor has such an operator, other
//! than one that is the field's first write (`body/ctor_first_write.rs`), gets a private `boolean`
//! field beside the field: `false` in a new object, set where lowering stores the field (velt_vir
//! `Cx::written_slot`: an assignment through any expression, an interface's setter, a type
//! parameter's instance, a write through `any`), and read by the operator alone. No other class
//! changes.

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::FieldInfo;
use crate::hir::set_flags::flag_name;
use crate::hir::{self, DefId, ExprKind as E, TyKind};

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

/// Has the field that `place` reads a flag?
pub(crate) fn has_flag(cx: &Ctx, place: &hir::Expr) -> bool {
    let E::Field { base, index, .. } = &place.kind else {
        return false;
    };
    let TyKind::Adt(d, _) = cx.ty.kind(base.ty) else {
        return false;
    };
    let fields = cx.adt(*d).map_or(&[][..], |a| &a.fields);
    let flag = fields.get(*index as usize).map(|f| flag_name(&f.name));
    flag.is_some_and(|n| fields.iter().any(|f| f.name == n))
}

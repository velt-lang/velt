//! Constants: module-level `const` declarations and `static` fields of structs and
//! classes. Both become `Def::Global`s, checked on first use (`body::driver::ensure_global`);
//! a static field is named `Type.NAME` and keeps its declaring type for `private` checks. A
//! `static` field that is not `readonly` is module state, as a module-level `let` is: evaluated
//! once, where the class is declared, and assignable (`Type.count = 5`).

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, GlobalInfo, GlobalSrc};
use crate::hir::DefId;

/// `static [readonly] NAME: T = e;` fields: a module constant (or `let`) each, named `Type.NAME`.
pub(super) fn declare_statics<'m>(cx: &mut Ctx<'m>, m: usize, owner: DefId, t: &'m ast::TypeDecl) {
    for f in t.fields.iter().filter(|f| f.is_static) {
        if f.is_protected {
            cx.protected_names.insert(f.name.name.clone());
        }
        let owner_qual = cx
            .adt(owner)
            .map(|a| a.qual_name.clone())
            .unwrap_or_default();
        let qual = format!("{owner_qual}.{}", f.name.name);
        let info = GlobalInfo {
            weak: false,
            name: format!("{}.{}", t.name.name, f.name.name),
            qual_name: qual,
            module: m,
            span: f.name.span,
            ty: cx.ty.error,
            init: None,
            state: BodyState::Unchecked,
            src: GlobalSrc {
                // Without a type its initializer states, it is the checked initializer's.
                ann: (!crate::field_inference::unstated(f)).then_some(&f.ty),
                init: f.default.as_ref(),
                span: f.span,
                owner: Some(owner),
                is_private: f.is_private,
                c_const: false,
                c_global: None,
            },
            mutable: !f.readonly,
            stored: !f.readonly,
            c_const: None,
            c_global: None,
        };
        let g = cx.alloc_def(f.name.span, DefInfo::Global(Box::new(info)));
        if cx
            .adt_mut(owner)
            .statics
            .insert(f.name.name.clone(), g)
            .is_some()
        {
            cx.err(
                format!("static field `{}` is declared more than once", f.name.name),
                f.name.span,
            );
        }
    }
}

/// Is the constant `g` kept in the module state before its initializer is checked, which may add
/// reasons to? A `let` is, and a `const` moved out of an imported module's statements, as they
/// would keep it (`module_chunks`); so is `export default expr;` (the constant `default`),
/// evaluated once, in module order, as in Node, whatever its initializer (#1916); and one that awaits.
pub(crate) fn stored_from_start(cx: &Ctx, g: &GlobalInfo) -> bool {
    g.mutable
        || (g.src.owner.is_none()
            && ((cx.promoted_consts.contains(&g.src.span)
                && !g.src.c_const
                && g.src.c_global.is_none())
                || g.name == "default"
                || crate::module_scripts::awaits(cx, g)))
}

pub(super) fn global_info<'m>(
    cx: &mut Ctx<'m>,
    m: usize,
    v: &'m ast::VarDecl,
) -> Option<(&'m ast::Ident, DefInfo<'m>)> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        cx.err(
            "destructuring is not supported in module-level constants",
            v.pattern.span,
        );
        return None;
    };
    let info = GlobalInfo {
        weak: false,
        name: name.name.clone(),
        qual_name: cx.qualify(m, &name.name),
        module: m,
        span: name.span,
        ty: cx.ty.error,
        init: None,
        state: BodyState::Unchecked,
        src: GlobalSrc {
            ann: v.ty.as_deref(),
            init: v.init.as_ref(),
            span: v.span,
            owner: None,
            is_private: false,
            c_const: v.c_const,
            c_global: (v.c_global.as_deref()).map(|c| (c, v.kind == ast::VarKind::Let)),
        },
        // A C variable is read from C memory at each use and assigned there: no slot of the
        // module state (`c_sig.rs` `c_const_init`).
        mutable: v.kind == ast::VarKind::Let && v.c_global.is_none(),
        stored: false,
        c_const: None,
        c_global: None,
    };
    let stored = stored_from_start(cx, &info);
    let info = GlobalInfo { stored, ..info };
    Some((name, DefInfo::Global(Box::new(info))))
}

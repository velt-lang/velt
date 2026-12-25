//! Class fields without an initializer: one whose type takes `undefined` holds that until it is
//! assigned, as in JavaScript (#6834); any other needs a constructor that assigns it.

use rustc_hash::FxHashSet;

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId};

/// Fields without a default need a constructor of this class to initialize them, but for those
/// that are `undefined` until assigned.
pub(super) fn check_field_inits(cx: &mut Ctx, d: DefId) {
    let a = cx.adt(d).expect("ICE: adt");
    if a.kind != AdtKind::Class {
        return;
    }
    // What its constructor assigns, `body::ctor` looks at.
    let set = (a.own_ctor.is_some()).then(|| a.decl.get().map(own_members_named));
    let (class, start) = (a.name.clone(), a.own_fields_start);
    let unset: Vec<usize> = (start..a.fields.len())
        .filter(|&i| !a.fields[i].has_default)
        .collect();
    let mut missing = vec![];
    for i in unset {
        // One whose type takes `undefined` holds that, as `x?: T` does (#6834).
        let f = &cx.adt(d).expect("ICE: adt").fields[i];
        let (ty, name, span) = (f.ty, f.name.clone(), f.span);
        if let Some(set) = &set {
            // An `any` its constructor doesn't name: the zero of another type is its `undefined`.
            let left = set.as_ref().is_some_and(|s| !s.contains(&name));
            if left && cx.dynamic(ty).is_some() {
                cx.adt_mut(d).fields[i].has_default = true;
            }
            continue;
        }
        match cx.takes_undefined(ty) {
            true => cx.adt_mut(d).fields[i].has_default = true,
            false => missing.push((name, span)),
        }
    }
    for (name, span) in missing {
        cx.error(
            Diagnostic::error(
                format!("field `{name}` of class `{class}` has no default value"),
                span,
            )
            .with_note("give it a default (`= value`) or initialize it in a `constructor`"),
        );
    }
}

/// The `x` of each `this.x` in the constructor of `decl`.
fn own_members_named(decl: &ast::TypeDecl) -> FxHashSet<String> {
    struct Named(FxHashSet<String>);
    impl<'a> velt_syntax::visit::Visit<'a> for Named {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Member { object, prop, .. } = &e.kind {
                if matches!(object.kind, ast::ExprKind::This) {
                    self.0.insert(prop.name.clone());
                }
            }
        }
    }
    let mut named = Named(Default::default());
    if let Some(c) = &decl.constructor {
        velt_syntax::visit::walk_fn(c, &mut named);
    }
    named.0
}

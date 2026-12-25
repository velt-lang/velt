//! Uses of `protected` members (https://veltlang.com/docs/reference/classes/), by TypeScript's
//! rules: only in the bodies of the declaring class and its subclasses (TS2445), and in a
//! subclass `B` only through an instance of `B` or of its subclasses (TS2446), so that `B` can't
//! reach into the instances of a class beside it. `super.x`, and statics, are of no instance.
//!
//! The checks are of the source: a `protected` member compiles as a public one. So an object spread,
//! `Object.assign` and an object rest copy it, as in JavaScript; TypeScript leaves it out of the
//! copy's type, where it can be read here.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::method::Resolved;
use crate::body::FnCx;
use crate::hir::{DefId, TyId};

impl FnCx<'_, '_> {
    /// `protected` check for field `name` of a value of type `t`.
    pub(crate) fn check_field_protected(&mut self, t: TyId, name: &ast::Ident) {
        if let Some((d, _)) = self.cx.class_of(t) {
            let owner = self.cx.protected_field(d, &name.name);
            self.check_protected(owner, Some(t), &name.name, name.span);
        }
    }

    /// `protected` check for method or accessor `r` of a value of type `t`.
    pub(crate) fn check_method_protected(&mut self, t: TyId, r: &Resolved, name: &ast::Ident) {
        if let Resolved::Def { def, .. } | Resolved::Virtual { def, .. } = r {
            let owner = self.cx.protected_fn(*def);
            let shown = crate::defs::key_member_name(&name.name).to_string();
            self.check_protected(owner, Some(t), &shown, name.span);
        }
    }

    /// The innermost class whose body this is that may use the `protected` members of `owner`.
    fn protected_from(&self, owner: DefId) -> Option<DefId> {
        if self.private_allowed(owner) {
            return Some(owner);
        }
        let this = || {
            // `function f(this: A)` is not in a class: the type of its `this` counts instead.
            let l = *self.f.scopes.first()?.names.get("this")?;
            Some(self.cx.class_of(self.local_ty(l))?.0)
        };
        (self.lexical_classes().into_iter())
            .chain(this())
            .find(|&c| self.cx.class_extends(c, owner))
    }

    /// Report a use, on an instance of type `on` if any, of member `name`, `protected` in class
    /// `owner` (`None`: it isn't), that TypeScript doesn't allow here.
    pub(crate) fn check_protected(
        &mut self,
        owner: Option<DefId>,
        on: Option<TyId>,
        name: &str,
        span: Span,
    ) {
        let Some(owner) = owner.filter(|_| self.whole_copy != Some(span)) else {
            return;
        };
        let class = |s: &Self, d: DefId| s.cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
        let Some(from) = self.protected_from(owner) else {
            let tn = class(self, owner);
            self.cx.error(
                Diagnostic::error(format!("`{name}` is protected (TypeScript's TS2445)"), span)
                    .with_note(format!(
                        "it can only be used inside the bodies of `{tn}` and its subclasses"
                    )),
            );
            return;
        };
        let Some((d, _)) = on.and_then(|t| self.cx.class_of(t)) else {
            return;
        };
        if from != owner && !self.cx.class_extends(d, from) {
            let (tn, fname) = (class(self, d), class(self, from));
            self.cx.error(
                Diagnostic::error(
                    format!("`{name}` is protected, and `{tn}` is not `{fname}` or a subclass of it (TypeScript's TS2446)"),
                    span,
                )
                .with_note(format!(
                    "the body of `{fname}` can only use it through an instance of `{fname}`"
                )),
            );
        }
    }
}

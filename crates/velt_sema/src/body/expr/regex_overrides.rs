//! A regex argument of the string methods (`regex_args.rs`) whose class may declare its own
//! `[Symbol.replace]` or `[Symbol.search]` (#3823): a program's class, of the regex's type, above
//! it or, for a regex that is not `new C(…)` (a variable, a field, a call, which may hold any
//! class below its type), below it.
//!
//! - A replacer function passed with such a regex is refused: JavaScript would call that
//!   `[Symbol.replace]` with the function, and it takes a string replacement in Velt (no
//!   overloads), so the call is refused rather than answered without it.
//! - `s.search(re)` is an `i64`, as std's positions are, unless `re` may have its own
//!   `[Symbol.search]`: then it is that method's `number`, as it returns it.

use velt_common::Diagnostic;
use velt_syntax::ast::{self, ExprKind as E};

use super::method_value::strip_parens;
use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// The note of a replacer function refused for a class's own `[Symbol.replace]`.
const OWN_REPLACE_NOTE: &str = "JavaScript passes the function to the class's `[Symbol.replace]`; Velt has no overloads, so it takes a string replacement: pass a string, or call the method yourself (velt-lang/velt#3823)";

/// A program's class that declares its own method for a regex argument.
pub(super) enum OwnMethod {
    /// The regex's class (`held`) or, when it inherits the method, the class above it that
    /// declares it.
    Of { held: String, class: String },
    /// A class below the regex's type (`held`), which the regex may be of.
    Below { held: String, class: String },
}

impl FnCx<'_, '_> {
    /// The program's class that declares its own instance method `method` (`"[Symbol.search]"`)
    /// for regex argument `e`, if one may.
    pub(super) fn own_regex_method(&mut self, e: &ast::Expr, method: &str) -> Option<OwnMethod> {
        let name = ast::Ident {
            name: method.to_string(),
            span: e.span,
        };
        let key = self.cx.method_key(self.module, &name, false);
        let exact = self.exact_regex_class(e);
        let held = match exact {
            Some(t) => t,
            None => self.regexp_arg_ty(e)?,
        };
        let mut ty = Some(held);
        while let Some(t) = ty {
            let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
                return None;
            };
            if self.cx.declared_in_std(d) {
                break;
            }
            if self.declares_own(d, &key) {
                let class = self.cx.display(t);
                return Some(OwnMethod::Of {
                    held: self.cx.display(held),
                    class,
                });
            }
            ty = self.cx.base_of(t);
        }
        if exact.is_some() {
            return None;
        }
        let TyKind::Adt(sup, _) = *self.cx.ty.kind(held) else {
            return None;
        };
        let below = (self.cx.unit_base..self.cx.info.len() as u32)
            .map(DefId)
            .find(|&c| {
                c != sup
                    && self.cx.adt(c).is_some()
                    && !self.cx.declared_in_std(c)
                    && self.cx.class_extends(c, sup)
                    && self.declares_own(c, &key)
            })?;
        Some(OwnMethod::Below {
            held: self.cx.display(held),
            class: self
                .cx
                .adt(below)
                .map(|a| a.name.clone())
                .unwrap_or_default(),
        })
    }

    /// A replacer function passed with regex `e`: refused when its class may declare its own
    /// `[Symbol.replace]`.
    pub(super) fn replacer_for_own_replace(&mut self, e: &ast::Expr) {
        let message = match self.own_regex_method(e, "[Symbol.replace]") {
            None => return,
            Some(OwnMethod::Of { held, class }) if held == class => format!(
                "a replacer function with a regex of class `{class}`, whose `[Symbol.replace]` takes a string"
            ),
            Some(OwnMethod::Of { held, class }) => format!(
                "a replacer function with a regex of class `{held}`, whose `[Symbol.replace]` (declared by `{class}`) takes a string"
            ),
            Some(OwnMethod::Below { held, class }) => format!(
                "a replacer function with a regex typed `{held}`, which may be of class `{class}`, whose `[Symbol.replace]` takes a string"
            ),
        };
        self.cx
            .error(Diagnostic::error(message, e.span).with_note(OWN_REPLACE_NOTE));
    }

    /// The class of the regex `e` when it is known exactly, so that no class below it can be the
    /// one: `new C(…)` (a regex literal is `new RegExp(…)`), a `const` local initialized with one
    /// (`Frame::new_consts`), a module-level `const` initialized with one, or a `readonly` field
    /// initialized with a regex literal or `new RegExp(…)` that its class's constructor does not
    /// assign. A `let`, a parameter or any other expression may hold a class below its type.
    fn exact_regex_class(&mut self, e: &ast::Expr) -> Option<TyId> {
        match &strip_parens(e).kind {
            E::New { .. } => self.regexp_arg_ty(e),
            E::Ident(id) if self.peek_local(&id.name).is_some() => self.peek_new_const(&id.name),
            E::Ident(id) => {
                if !self.module_const_of_new(id) {
                    return None;
                }
                self.peek_ty(e)
            }
            E::Member {
                object,
                prop,
                optional: false,
            } => {
                if !self.field_holds_new_regexp(object, prop) {
                    return None;
                }
                let t = self.peek_ty(e)?;
                let regexp = velt_common::std_item!(text_regex_regexp, "RegExp");
                self.is_std_class(t, regexp).then_some(t)
            }
            _ => None,
        }
    }

    /// The class `C` of `const x = new C(…)`'s initializer `init` (of type `ty`), or of another
    /// such local's (`Frame::new_consts`), when it is a regex: `RegExp` or a class below it.
    pub(in crate::body) fn new_const_class(&mut self, init: &ast::Expr, ty: TyId) -> Option<TyId> {
        let regexp = velt_common::std_item!(text_regex_regexp, "RegExp");
        let mut t = Some(ty);
        while let Some(x) = t.filter(|&x| !self.is_std_class(x, regexp)) {
            t = self.cx.base_of(x);
        }
        t?;
        match &strip_parens(init).kind {
            E::New { .. } => self.regexp_arg_ty(init),
            E::Ident(id) => self.peek_new_const(&id.name),
            _ => None,
        }
    }

    /// Is `id` a module-level `const` initialized with `new C(…)` (a regex literal too), whose
    /// type is that class: no annotation, or the class is `RegExp`?
    fn module_const_of_new(&self, id: &ast::Ident) -> bool {
        let Some(Item::Def(d)) = self.cx.lookup_item_at(self.module, &id.name, id.span) else {
            return false;
        };
        let DefInfo::Global(g) = &self.cx.info[d.0 as usize] else {
            return false;
        };
        if g.mutable || g.src.owner.is_some() {
            return false;
        }
        match g.src.init.map(|x| &strip_parens(x).kind) {
            Some(E::New { class, .. }) => {
                g.src.ann.is_none() || super::regex_args::is_named_regexp(class)
            }
            _ => false,
        }
    }

    /// Is the field `object.prop` `readonly`, initialized with a regex literal or
    /// `new RegExp(…)`, and not assigned by its class's constructor?
    fn field_holds_new_regexp(&mut self, object: &ast::Expr, prop: &ast::Ident) -> bool {
        let Some(ty) = self.peek_ty(object) else {
            return false;
        };
        let TyKind::Adt(mut d, _) = *self.cx.ty.kind(ty) else {
            return false;
        };
        // The object may be of a class below its type, which may declare the field again (or
        // assign it in its constructor) with a regex of another class.
        if self.field_redeclared_below(d, &prop.name) {
            return false;
        }
        loop {
            let Some(decl) = self.cx.adt(d).and_then(|a| a.decl.get()) else {
                return false;
            };
            let field = (decl.fields.iter()).find(|f| !f.is_static && f.name.name == prop.name);
            if let Some(f) = field {
                let assigned = decl.constructor.as_ref().is_some_and(|c| {
                    crate::body::assigned::this_fields_assigned(&c.body.stmts)
                        .contains_key(prop.name.as_str())
                });
                return f.readonly
                    && !assigned
                    && f.default
                        .as_ref()
                        .is_some_and(|x| match &strip_parens(x).kind {
                            E::New { class, .. } => super::regex_args::is_named_regexp(class),
                            _ => false,
                        });
            }
            let base = self.cx.adt(d).and_then(|a| a.base);
            d = match base.map(|b| self.cx.ty.kind(b)) {
                Some(TyKind::Adt(b, _)) => *b,
                _ => return false,
            };
        }
    }

    /// Does a program class below class `sup` declare the instance field `name`, or assign it
    /// in its constructor?
    fn field_redeclared_below(&self, sup: DefId, name: &str) -> bool {
        (self.cx.unit_base..self.cx.info.len() as u32)
            .map(DefId)
            .any(|c| {
                c != sup
                    && !self.cx.declared_in_std(c)
                    && self.cx.class_extends(c, sup)
                    && self
                        .cx
                        .adt(c)
                        .and_then(|a| a.decl.get())
                        .is_some_and(|decl| {
                            decl.fields
                                .iter()
                                .any(|f| !f.is_static && f.name.name == name)
                                || decl.constructor.as_ref().is_some_and(|k| {
                                    crate::body::assigned::this_fields_assigned(&k.body.stmts)
                                        .contains_key(name)
                                })
                        })
            })
    }

    /// Does class `d` declare its own instance method under `key`?
    fn declares_own(&self, d: DefId, key: &str) -> bool {
        (self.cx.adt(d).and_then(|a| a.methods.get(key)))
            .is_some_and(|m| !m.is_static && self.cx.fn_info(m.def).owner == Some(d))
    }
}

//! `x.constructor.name` and `x.constructor?.name` of an `any`, `object` or `Function` `x`
//! (issues #924, #926): the name of the constructor of the value held, as JavaScript gives it.
//! A class instance gives its class's name (a subclass's when it was converted through its
//! base); an object literal or a record `"Object"`, an array `"Array"`, a primitive its
//! wrapper's name (`"Number"`); the hook `anyCtorName` answers what is not a class
//! instance. A class instance reads it the same way, as `(x as object).constructor.name`
//! (#4120): a value of a class type, a cast to one or a type parameter bounded by one, as a path
//! or any other expression (`new C()`, a call, an element). `x.constructor` as a value (a class
//! object) is not supported yet, nor on a union of classes or an interface's value.

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The standard library's classes whose instances JavaScript gives a constructor of the same
/// name.
const STD_CTORS: &[&str] = &[
    "Map",
    "Set",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "Date",
    "RegExp",
    "Promise",
    "URL",
    "URLSearchParams",
    "TextEncoder",
    "TextDecoder",
    "ArrayBuffer",
    "DataView",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float32Array",
    "Float64Array",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "EvalError",
    "URIError",
    "AggregateError",
];

impl FnCx<'_, '_> {
    /// `X.constructor.name` / `X.constructor?.name` where `X` is an `any`, `object`,
    /// `Function` or class instance (`None`: another member read, checked as usual).
    pub(crate) fn ctor_name_read(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "name" {
            return None;
        }
        let ast::ExprKind::Member {
            object: inner,
            prop: ctor,
            optional: false,
        } = &strip(object).kind
        else {
            return None;
        };
        if ctor.name != "constructor" {
            return None;
        }
        // A class instance reads its constructor's name as an `object` does (`x as object`):
        // its class's, a subclass's when it holds one (a type parameter's by its class bound).
        let as_object;
        let inner = match self.ctor_receiver(inner) {
            true => inner,
            false if self.class_instance(inner) => {
                as_object = as_object_expr(inner);
                &as_object
            }
            false => return None,
        };
        let s = self.expr(inner, None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return Some(self.error_expr(span));
        }
        Some(self.dynamic_ctor_name(s, span))
    }

    /// Is `e` (checked an extra time when it is a path) an `any`, `object` or `Function`? A
    /// cast is answered by its written type.
    fn ctor_receiver(&mut self, e: &ast::Expr) -> bool {
        let e = strip(e);
        let t = match &e.kind {
            ast::ExprKind::Cast { ty, .. } => {
                // Resolved again where the cast is checked: its errors are reported there.
                let mark = self.cx.diags.len();
                let t = self.resolve(ty);
                self.cx.diags.truncate(mark);
                Some(t)
            }
            _ => self.peek_ty(e),
        };
        t.is_some_and(|t| {
            matches!(
                self.cx.dynamic(t),
                Some(Dynamic::Any | Dynamic::Object | Dynamic::Function)
            )
        })
    }

    /// Is `e` an instance of a class: of a class type, a cast to one, or of a type parameter
    /// bounded by one? A path is peeked at, another expression checked once more and rolled back
    /// (`trial_type`), a cast answered by its written type.
    fn class_instance(&mut self, e: &ast::Expr) -> bool {
        let e = strip(e);
        let t = match &e.kind {
            ast::ExprKind::Cast { ty, .. } => {
                // Resolved again where the cast is checked: its errors are reported there.
                let mark = self.cx.diags.len();
                let t = self.resolve(ty);
                self.cx.diags.truncate(mark);
                Some(t)
            }
            _ => match self.peek_ty(e) {
                Some(t) => Some(t),
                None => self.trial_type(e),
            },
        };
        let Some(t) = t else {
            return false;
        };
        let t = self.class_bound(t).unwrap_or(t);
        match self.cx.ty.kind(t) {
            hir::TyKind::Adt(d, _) => {
                let d = *d;
                self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
            }
            _ => false,
        }
    }

    /// The constructor's name of the value of the dynamic `s`, by its class.
    fn dynamic_ctor_name(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        self.dynamic_class_match(
            s,
            str_,
            |v| hooks::any_ctor_name(ty::Any::of(v)),
            |lw, c, _| match lw.class_ctor_name(c) {
                Some(n) => lw.str_lit(&n, span),
                None => {
                    let name = lw.cx.adt(c).map_or(String::new(), |a| a.name.clone());
                    let lit = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span);
                    hooks::any_ctor_name_unsupported(ty::Str::of(lit)).check(lw, span)
                }
            },
            span,
        )
    }

    /// The name JavaScript gives the constructor of class `c`'s instances (`None`: a class of
    /// the standard library Velt has no JavaScript name for).
    pub(super) fn class_ctor_name(&mut self, c: DefId) -> Option<String> {
        let a = self.cx.adt(c)?;
        if a.kind != AdtKind::Class {
            return None;
        }
        let name = a.name.clone();
        if !self.cx.scopes[a.module].is_std {
            return Some(name.rsplit('.').next().unwrap_or(&name).to_string());
        }
        if self.record_def(c) {
            return Some("Object".to_string());
        }
        STD_CTORS.contains(&name.as_str()).then_some(name)
    }

    /// Is `c` the prelude's `Record`?
    fn record_def(&self, c: DefId) -> bool {
        self.cx.prelude_adt("Record") == Some(c)
    }
}

/// `(e as object)`.
fn as_object_expr(e: &ast::Expr) -> ast::Expr {
    let ty = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "object".into(),
                span: e.span,
            }],
            args: vec![],
        },
        span: e.span,
    };
    let kind = ast::ExprKind::Cast {
        expr: Box::new(e.clone()),
        ty,
    };
    synth(kind, e.span)
}

/// `e` without parentheses.
fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip(inner),
        _ => e,
    }
}

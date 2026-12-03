//! An object pattern taking apart an object literal that holds `this` (`const { r } = { r: this
//! }`, #3805): as in TypeScript, each binding has the type of its property's value, so `r` is
//! `this` and a method returning `this` may return it. The values are evaluated in order into
//! hidden temporaries, as JavaScript evaluates the whole literal before taking it apart, then
//! each binding takes its property's temporary, as `literal_patterns` does for arrays:
//!
//! ```text
//! const { r, n: m } = { r: this, n: 1 };   →   const #d1 = this; const #d2 = 1; const r = #d1; const m = #d2;
//! ```
//!
//! Only a literal of plain `key: value` and shorthand properties with distinct keys, one of
//! them `this`, naming each key of a pattern without a rest. Any other literal is built and
//! taken apart as before.
//!
//! An array of `this` held in a `const` (`const xs = [this]; const [r] = xs;`) is `this[]` in
//! TypeScript, so `r` is `this` too. Velt types the array as one of the class, which code could
//! fill with another instance; so only an array whose name the method uses nowhere but as the
//! value array patterns take apart (`destructured_only`) is one of `this`, and only the
//! bindings within its length are.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, Expr, ExprKind as E, ObjectProp, PatternKind as P, VarDecl, VarKind};
use velt_syntax::visit::{self, Visit};

use super::pattern_defaults::{ident, mk, pat};
use super::FnCx;
use crate::hir;

/// The names `body` uses only as the value an array pattern takes apart (`const [r] = xs`), not
/// in any other way (also in closures, and in defaults of patterns and parameters).
pub(crate) fn destructured_only(body: &ast::Block) -> FxHashSet<String> {
    #[derive(Default)]
    struct Uses<'a> {
        taken: FxHashSet<Span>,
        only: FxHashMap<&'a str, bool>,
    }
    impl<'a> Visit<'a> for Uses<'a> {
        fn var_decl(&mut self, v: &'a VarDecl) {
            if let (P::Array { rest: None, .. }, Some(e)) = (&v.pattern.kind, &v.init) {
                if matches!(e.kind, E::Ident(_)) {
                    self.taken.insert(e.span);
                }
            }
            visit::walk_pattern(&v.pattern, self);
        }
        fn expr(&mut self, e: &'a Expr) {
            match &e.kind {
                E::Ident(id) => {
                    let taken = self.taken.contains(&e.span);
                    let only = self.only.entry(id.name.as_str()).or_insert(true);
                    *only &= taken;
                }
                E::Object(props) => {
                    for p in props {
                        if let ObjectProp::Shorthand(id) = p {
                            self.only.insert(id.name.as_str(), false);
                        }
                    }
                }
                E::Arrow { params, .. } => {
                    for p in params {
                        if let Some(d) = &p.default {
                            visit::walk_expr(d, self);
                        }
                        if let Some(pat) = &p.pattern {
                            visit::walk_pattern(pat, self);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut uses = Uses::default();
    visit::walk_block(body, &mut uses);
    (uses.only.into_iter())
        .filter(|(_, only)| *only)
        .map(|(n, _)| n.to_string())
        .collect()
}

/// The properties of the object literal `e` (in parentheses) as `(key, value)`, when the
/// module docs' rule takes it apart property by property.
fn this_props(e: &Expr) -> Option<Vec<(&ast::Ident, Expr)>> {
    let props = match &e.kind {
        E::Paren(inner) => return this_props(inner),
        E::Object(props) => props,
        _ => return None,
    };
    let mut out: Vec<(&ast::Ident, Expr)> = Vec::with_capacity(props.len());
    for p in props {
        let (k, v) = match p {
            ObjectProp::KeyValue(k, v) if !is_accessor(v) => (k, v.clone()),
            ObjectProp::Shorthand(k) => (k, mk(E::Ident(k.clone()), k.span)),
            _ => return None,
        };
        let plain = k
            .name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if !plain || out.iter().any(|(o, _)| o.name == k.name) {
            return None;
        }
        out.push((k, v));
    }
    out.iter().any(|(_, v)| is_this(v)).then_some(out)
}

/// Is `v` a getter or setter of the literal (`get k() {…}`, parsed as a call of a hook)?
fn is_accessor(v: &Expr) -> bool {
    let E::Call { callee, .. } = &v.kind else {
        return false;
    };
    matches!(&callee.kind, E::Ident(f) if f.name == ast::OBJECT_GET_FN || f.name == ast::OBJECT_SET_FN)
}

fn is_this(v: &Expr) -> bool {
    match &v.kind {
        E::Paren(x) => is_this(x),
        E::This => true,
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// `const [r1, r2] = xs` just declared (`v`), with `xs` an array of `this` (module docs):
    /// each binding within its length is `this`.
    pub(super) fn note_this_array_pattern(&mut self, v: &VarDecl) {
        let (VarKind::Const, P::Array { elems, rest: None }, None, Some(init)) =
            (v.kind, &v.pattern.kind, &v.ty, &v.init)
        else {
            return;
        };
        let E::Ident(xs) = &init.kind else {
            return;
        };
        let found = self.declared_local(&xs.name);
        let Some(len) = found.and_then(|l| self.f.this_arrays.get(&l)).copied() else {
            return;
        };
        for p in elems.iter().take(len) {
            if let P::Ident(id) = &p.kind {
                if let Some(l) = self.declared_local(&id.name) {
                    self.this_aliases.insert(l);
                }
            }
        }
    }

    /// `kind { k1: p1, … } = { k1: e1, … }` without a type annotation, property by property
    /// (module docs); `false` (nothing done) for any other declaration.
    pub(super) fn this_object_pattern_decl(
        &mut self,
        v: &VarDecl,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let (P::Object { fields, rest: None }, None, Some(init)) =
            (&v.pattern.kind, &v.ty, &v.init)
        else {
            return false;
        };
        let Some(props) = this_props(init) else {
            return false;
        };
        if !fields
            .iter()
            .all(|(k, _)| props.iter().any(|(p, _)| p.name == k.name))
        {
            return false;
        }
        let mut temps: Vec<(&str, ast::Ident)> = Vec::with_capacity(props.len());
        for (k, x) in &props {
            let span = x.span;
            let name = ident(&format!("#d{}", self.f.locals.len()), span);
            let d = VarDecl {
                kind: VarKind::Const,
                pattern: pat(P::Ident(name.clone()), span),
                ty: None,
                init: Some(x.clone()),
                span,
                c_const: false,
                c_global: None,
            };
            self.var_decl(&d, span, out);
            temps.push((k.name.as_str(), name));
        }
        for (k, p) in fields {
            let Some((_, t)) = temps.iter().find(|(n, _)| *n == k.name) else {
                continue;
            };
            // Left out below or not, a default types the bindings under it as TypeScript does.
            self.note_defaulted_bindings(p);
            self.decl_with_defaults(v.kind, p, mk(E::Ident(t.clone()), t.span), out);
        }
        true
    }
}

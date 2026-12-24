//! The methods a program reads as values (`const f = g.greet`, `xs.forEach(o.log)`), by name:
//! what a function stored in an object literal may be a renamed one of
//! (`crate::iface_method_values`). A method that is only called (`s.push(1)`) never becomes a
//! function value, so a callback of its type is not it.
//!
//! The program's source is scanned, once there is a stored function to decide about. A name
//! counts wherever a member of that name is read and not called there: `o.f` (also in JSX and as
//! `o.f.bind(o)`), `o["f"]`, `{ f } = o` in a declaration, a parameter, a loop or an assignment;
//! and a decorated method, which its decorator gets. Any name may be read by a key that isn't
//! written (`o[k]`, noted where it is checked: `MethodValues::read_computed`), and by
//! `Object.values`, `Object.entries`, the property descriptors and `Reflect`. Such a read of a
//! record gives an object literal's method at most: a class's are no properties of its objects.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ObjectProp, PatternKind as P, StmtKind as S};
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;
use crate::iface_method_values::unwrapped;

/// The names of the members read as values.
#[derive(Default)]
pub(crate) struct Detached<'a> {
    names: FxHashSet<&'a str>,
    /// Any member may be.
    any: bool,
    /// Any member of an object literal may be.
    any_literal: bool,
    /// The members read to be called there.
    called: FxHashSet<Span>,
}

impl<'a> Detached<'a> {
    /// Those of the program `cx` checks, std's own code left out: it calls a program's method
    /// on the object it is of.
    pub(crate) fn of(cx: &Ctx<'a>) -> Detached<'a> {
        let mut found = Detached {
            any: cx.object_impls.method_values.read_computed,
            any_literal: cx.object_impls.method_values.record_read_computed,
            ..Detached::default()
        };
        if !found.any {
            for m in cx.modules.iter().filter(|m| !m.is_std) {
                visit::walk_module(&m.ast, &mut found);
            }
        }
        found
    }

    /// May the program read a method `name` as a value? `literal`: an object literal has one, not
    /// only classes.
    pub(crate) fn has(&self, name: &str, literal: bool) -> bool {
        self.any || literal && self.any_literal || self.names.contains(name)
    }

    /// The members a declaration's or parameter's pattern reads.
    fn pattern(&mut self, p: &'a ast::Pattern) {
        match &p.kind {
            P::Ident(_) | P::Wildcard => {}
            P::Object { fields, .. } => {
                for (name, p) in fields {
                    self.names.insert(&name.name);
                    self.pattern(p);
                }
            }
            P::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
            P::Default { pattern, value } => {
                self.pattern(pattern);
                visit::walk_expr(value, self);
            }
        }
    }

    /// The members the target of a destructuring assignment reads (`({ f } = o)`).
    fn assigned(&mut self, target: &'a ast::Expr) {
        match &unwrapped(target).kind {
            E::Object(props) => {
                for p in props {
                    match p {
                        ObjectProp::KeyValue(name, x) => {
                            self.names.insert(&name.name);
                            self.assigned(x);
                        }
                        ObjectProp::Shorthand(name) => {
                            self.names.insert(&name.name);
                        }
                        ObjectProp::Spread(_) | ObjectProp::Method(_) => {}
                    }
                }
            }
            E::Array(xs) => xs.iter().for_each(|x| self.assigned(x)),
            // `{ f: x = 1 } = o`: `x` with a default.
            E::Assign { target, .. } => self.assigned(target),
            _ => {}
        }
    }

    /// `object.name`: a function giving the values of an object's properties?
    fn gives_members(object: &ast::Expr, name: &str) -> bool {
        match &unwrapped(object).kind {
            E::Ident(id) if id.name == "Reflect" => true,
            E::Ident(id) if id.name == "Object" => matches!(
                name,
                "values" | "entries" | "getOwnPropertyDescriptor" | "getOwnPropertyDescriptors"
            ),
            _ => false,
        }
    }
}

impl<'a> Visit<'a> for Detached<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        // `walk_module` leaves these out.
        if let ast::ItemKind::Interface(i) = &item.kind {
            for value in i.fields.iter().filter_map(|f| f.default.as_ref()) {
                visit::walk_expr(value, self);
            }
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
        if !sig.decorators.is_empty() {
            self.names.insert(&sig.name.name);
        }
        for p in sig.params.iter().filter_map(|p| p.pattern.as_ref()) {
            self.pattern(p);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::ForOf { pattern, .. } => self.pattern(pattern),
            S::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.pattern(p),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(&v.pattern);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Call { callee, .. } => {
                let callee = unwrapped(callee);
                if matches!(callee.kind, E::Member { .. }) {
                    self.called.insert(callee.span);
                }
            }
            E::Member { object, prop, .. } => {
                self.any |= Self::gives_members(object, &prop.name);
                if !self.called.contains(&e.span) {
                    self.names.insert(&prop.name);
                }
            }
            E::Index { index, .. } => {
                if let E::Lit(ast::Lit::Str(name)) = &index.kind {
                    self.names.insert(name);
                }
            }
            E::Assign { target, .. } => self.assigned(target),
            E::Arrow { params, .. } => {
                for p in params {
                    if let Some(value) = &p.default {
                        visit::walk_expr(value, self);
                    }
                    if let Some(p) = &p.pattern {
                        self.pattern(p);
                    }
                }
            }
            _ => {}
        }
    }
}

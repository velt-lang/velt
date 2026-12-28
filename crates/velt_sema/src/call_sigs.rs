//! Call and construct signatures in interfaces and object types (`interface F { (x: T): R }`,
//! `{ new (x: T): C; n: number }`). The syntax keeps them as written ([`ast::CallSig`]); they
//! get the type TypeScript gives them: one signature alone is that function type
//! (`(x: T) => R`, `new (x: T) => C`); several call signatures alone (overloads) the overload
//! set type `typeof` of an overloaded function has (`crate::typeof_generic`: one field `#k` per
//! signature, called through `body::expr::overload_sets`); construct signatures or other
//! members with them the intersection of all of them (`((x: T) => R) & { n: number }`).
//!
//! - An object type with signatures ([`ast::TypeExprKind::Callable`]) is resolved as that type
//!   ([`lower`], from `resolve`).
//! - A module-level interface with signatures is rewritten before collection, after interface
//!   merging, into the type alias of that type ([`rewrite`]); its bases are parts of the
//!   intersection and its methods fields of function type.
//! - [`check`] reports what a signature can't have, once per signature.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;
use velt_syntax::visit::{walk_module, Visit};

use crate::SourceModule;

/// The type of an object type with signatures `sigs` and the other members `members`.
pub(crate) fn lower(sigs: &[ast::CallSig], members: &ast::TypeExpr, span: Span) -> ast::TypeExpr {
    let rest = match &members.kind {
        ast::TypeExprKind::Object(fields) if fields.is_empty() => vec![],
        _ => vec![members.clone()],
    };
    callable_type(sigs, rest, span)
}

/// One signature alone, or the intersection of the signatures and `rest`.
fn callable_type(sigs: &[ast::CallSig], rest: Vec<ast::TypeExpr>, span: Span) -> ast::TypeExpr {
    // Errors about the whole type point at its first signature.
    let span = sigs.first().map_or(span, |s| s.span);
    // Only call signatures, two or more: the overload set type `typeof f` gives an overloaded
    // function (`crate::typeof_generic`), one field per signature.
    if rest.is_empty() && sigs.len() > 1 && sigs.iter().all(|s| !s.construct) {
        return set_type(sigs, span);
    }
    // Several call signatures with other members: a function with properties
    // (`crate::callables`) whose function is the overload set.
    if sigs.len() > 1 && sigs.iter().all(|s| !s.construct) {
        let call = set_field(
            crate::callables::CALL_FIELD.into(),
            set_type(sigs, span),
            span,
        );
        let mut parts = vec![ast::TypeExpr {
            kind: ast::TypeExprKind::Object(vec![call]),
            span,
        }];
        parts.extend(rest);
        return ast::TypeExpr {
            kind: ast::TypeExprKind::Intersection(parts),
            span,
        };
    }
    let mut parts: Vec<ast::TypeExpr> = sigs.iter().map(sig_type).collect();
    parts.extend(rest);
    if parts.len() == 1 {
        return parts.pop().expect("ICE: one part");
    }
    ast::TypeExpr {
        kind: ast::TypeExprKind::Intersection(parts),
        span,
    }
}

/// The read-only field `name: ty` (at `span`) of a type written by [`callable_type`].
fn set_field(name: String, ty: ast::TypeExpr, span: Span) -> ast::ObjectTypeField {
    ast::ObjectTypeField {
        name: ast::Ident { name, span },
        ty,
        optional: false,
        readonly: true,
        span,
        accessors: vec![],
    }
}

/// The overload set type of call signatures `sigs` (`crate::typeof_generic`).
fn set_type(sigs: &[ast::CallSig], span: Span) -> ast::TypeExpr {
    let mut fields: Vec<ast::ObjectTypeField> = (sigs.iter().enumerate())
        .map(|(k, s)| set_field(crate::typeof_generic::set_field(k), sig_type(s), s.span))
        .collect();
    let any = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "any".into(),
                span,
            }],
            args: vec![],
        },
        span,
    };
    fields.push(set_field(crate::typeof_generic::SET_FN.into(), any, span));
    ast::TypeExpr {
        kind: ast::TypeExprKind::Object(fields),
        span,
    }
}

/// The function type a signature declares: `(x: T) => R`, `<T>(x: T) => R`,
/// `new (x: T) => C` (a missing return type is `void`).
fn sig_type(s: &ast::CallSig) -> ast::TypeExpr {
    let ty = fn_type(&s.sig, s.span);
    match s.construct {
        true => ast::TypeExpr {
            kind: ast::TypeExprKind::Construct {
                ty: Box::new(ty),
                is_abstract: false,
            },
            span: s.span,
        },
        false => ty,
    }
}

/// `(x: T) => R` / `<T>(x: T) => R` for signature `sig` (at `span`).
pub(crate) fn fn_type(sig: &ast::FnSig, span: Span) -> ast::TypeExpr {
    let ret = sig.ret.clone().unwrap_or(ast::TypeExpr {
        kind: ast::TypeExprKind::Void,
        span: Span::new(span.file, span.hi, span.hi),
    });
    let ty = ast::TypeExpr {
        kind: ast::TypeExprKind::Function {
            rest: sig.params.last().is_some_and(|p| p.rest),
            params: sig.params.iter().map(|p| p.ty.clone()).collect(),
            ret: Box::new(ret),
            throws: sig.throws.clone().map(Box::new),
        },
        span,
    };
    match sig.generics.is_empty() {
        true => ty,
        false => ast::TypeExpr {
            kind: ast::TypeExprKind::GenericFunction {
                type_params: sig.generics.clone(),
                ty: Box::new(ty),
            },
            span,
        },
    }
}

/// The modules with every module-level interface that has signatures rewritten into a type
/// alias, or `None` when there is none; with the errors found.
///
/// `std_names`: std's names ([`std_function_names`]) when std's modules may be stubs, without
/// their items (`units::std_facts`); `None` reads them off std's modules.
pub(crate) fn rewrite(
    modules: &[SourceModule],
    std_names: Option<&rustc_hash::FxHashSet<String>>,
) -> (Option<Vec<SourceModule>>, Vec<Diagnostic>) {
    let fn_bases = std::sync::Arc::new(function_names(modules, std_names));
    // The names are the program's (`function_names`): a std interface that extends one of std's
    // own interfaces of the same name (`Arithmetic<T> extends Add<T>`) is not a function.
    let is_callable = |d: &ast::InterfaceDecl, std: bool| {
        !d.call_sigs.is_empty() || (!std && d.extends.iter().any(|b| names_function(b, &fn_bases)))
    };
    let callable = |i: &ast::Item, std: bool| match &i.kind {
        ast::ItemKind::Interface(d) => is_callable(d, std),
        _ => false,
    };
    if !(modules.iter()).any(|m| m.ast.items.iter().any(|i| callable(i, m.is_std))) {
        return (None, vec![]);
    }
    // Each module that has one on its own (`crate::kept_scans`), the errors in module order.
    let work: Vec<_> = (modules.iter().enumerate())
        .filter(|(_, m)| m.ast.items.iter().any(|i| callable(i, m.is_std)))
        .map(|(i, m)| (i, m, fn_bases.clone()))
        .collect();
    let done = crate::kept_scans::map("call_sigs", &work, |(_, m, _)| {
        let mut diags = vec![];
        let items = (m.ast.items.iter())
            .map(|item| match &item.kind {
                ast::ItemKind::Interface(d) if is_callable(d, m.is_std) => ast::Item {
                    kind: ast::ItemKind::TypeAlias(interface_alias(
                        d.clone(),
                        item.span,
                        &mut diags,
                    )),
                    exported: item.exported,
                    span: item.span,
                },
                _ => item.clone(),
            })
            .collect();
        (m.with_items(items), diags)
    });
    let at: Vec<usize> = work.iter().map(|w| w.0).collect();
    let (mut out, mut diags) = (modules.to_vec(), vec![]);
    for (i, made) in at.into_iter().zip(done) {
        out[i] = made.0.clone();
        diags.extend(made.1.iter().cloned());
    }
    (Some(out), diags)
}

/// The names of the type aliases of function types and of the interfaces with call signatures
/// (`type EffectFn = () => void`), and of the interfaces extending one, in any module: an
/// interface extending one (`interface Subscriber extends EffectFn { … }`) is a function with
/// properties too (#921). Standard library ones count too (`interface EventInvoker extends
/// EventListener`, lib.dom's listener, #379), unless the program declares an item of that name
/// itself: names are matched without resolving them, so a program's own `EventListener` wins.
fn function_names(
    modules: &[SourceModule],
    std_names: Option<&rustc_hash::FxHashSet<String>>,
) -> rustc_hash::FxHashSet<String> {
    let mut names = rustc_hash::FxHashSet::default();
    let items = || {
        modules
            .iter()
            .filter(|m| !m.is_std)
            .flat_map(|m| &m.ast.items)
    };
    for item in items() {
        insert_function_name(&mut names, item);
    }
    let own: rustc_hash::FxHashSet<&str> = items().flat_map(item_names).collect();
    let std_names = match std_names {
        Some(n) => n.clone(),
        None => std_function_names(modules),
    };
    names.extend(std_names.into_iter().filter(|n| !own.contains(n.as_str())));
    loop {
        let before = names.len();
        for item in items() {
            if let ast::ItemKind::Interface(d) = &item.kind {
                if d.extends.iter().any(|b| names_function(b, &names)) {
                    names.insert(d.name.name.clone());
                }
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

/// The names of std's function type aliases and interfaces with one call signature
/// ([`function_names`]' std part).
pub(crate) fn std_function_names(modules: &[SourceModule]) -> rustc_hash::FxHashSet<String> {
    let mut names = rustc_hash::FxHashSet::default();
    for item in (modules.iter().filter(|m| m.is_std)).flat_map(|m| &m.ast.items) {
        insert_function_name(&mut names, item);
    }
    names
}

/// Adds `item`'s name to `names` when it is a function type alias or an interface with one call
/// signature.
fn insert_function_name(names: &mut rustc_hash::FxHashSet<String>, item: &ast::Item) {
    match &item.kind {
        ast::ItemKind::TypeAlias(a) if matches!(a.ty.kind, ast::TypeExprKind::Function { .. }) => {
            names.insert(a.name.name.clone());
        }
        ast::ItemKind::Interface(d) if d.call_sigs.len() == 1 => {
            names.insert(d.name.name.clone());
        }
        _ => {}
    }
}

/// The type names a module-level `item` gives the program: what it declares, or the names an
/// import renames something to (`import { Foo as EventListener }`; an import under its own name
/// is the exporting module's item, counted there or the standard library's).
fn item_names(item: &ast::Item) -> Vec<&str> {
    match &item.kind {
        ast::ItemKind::TypeAlias(a) => vec![&a.name.name],
        ast::ItemKind::Interface(d) => vec![&d.name.name],
        ast::ItemKind::Class(c) => vec![&c.name.name],
        ast::ItemKind::Struct(s) => vec![&s.name.name],
        ast::ItemKind::Enum(e) => vec![&e.name.name],
        ast::ItemKind::Import(i) => (i.names.iter())
            .filter_map(|n| n.alias.as_ref().map(|a| a.name.as_str()))
            .collect(),
        _ => vec![],
    }
}

/// Is `base` (an interface's `extends` entry) one of the `names` of `function_names`?
fn names_function(base: &ast::TypeExpr, names: &rustc_hash::FxHashSet<String>) -> bool {
    matches!(&base.kind, ast::TypeExprKind::Named { path, .. } if path.len() == 1 && names.contains(&path[0].name))
}

/// The type alias an interface with signatures declares (at `span`).
fn interface_alias(
    decl: ast::InterfaceDecl,
    span: Span,
    diags: &mut Vec<Diagnostic>,
) -> ast::TypeAlias {
    let mut fields: Vec<ast::ObjectTypeField> = decl
        .fields
        .into_iter()
        .map(|f| ast::ObjectTypeField {
            name: f.name,
            // An object type's optional field has the `| undefined` an interface's leaves out.
            ty: match f.optional {
                true => or_undefined(f.ty),
                false => f.ty,
            },
            optional: f.optional,
            readonly: f.readonly,
            span: f.span,
            accessors: vec![],
        })
        .collect();
    for m in decl.methods {
        if m.is_getter || m.is_setter || m.body.is_some() {
            diags.push(Diagnostic::error(
                "an interface with call signatures can't have accessors or methods with bodies",
                m.sig.name.span,
            ));
            continue;
        }
        let field_span = m.sig.span;
        fields.push(ast::ObjectTypeField {
            name: m.sig.name.clone(),
            ty: fn_type(&m.sig, field_span),
            optional: false,
            readonly: false,
            span: field_span,
            accessors: vec![],
        });
    }
    let mut rest = decl.extends;
    if !fields.is_empty() {
        rest.push(ast::TypeExpr {
            kind: ast::TypeExprKind::Object(fields),
            span,
        });
    }
    ast::TypeAlias {
        name: decl.name,
        generics: decl.generics,
        ty: callable_type(&decl.call_sigs, rest, span),
    }
}

/// `T | undefined` for the written type of an optional field (the added `undefined` is
/// zero-width, as `velt_syntax` `or_undefined` adds it).
fn or_undefined(ty: ast::TypeExpr) -> ast::TypeExpr {
    let span = ty.span;
    let undefined = ast::TypeExpr {
        kind: ast::TypeExprKind::Undefined,
        span: Span::new(span.file, span.hi, span.hi),
    };
    match ty.kind {
        ast::TypeExprKind::Undefined => ty,
        ast::TypeExprKind::Union(mut ms) => {
            if !ms
                .iter()
                .any(|m| matches!(m.kind, ast::TypeExprKind::Undefined))
            {
                ms.push(undefined);
            }
            ast::TypeExpr {
                kind: ast::TypeExprKind::Union(ms),
                span,
            }
        }
        _ => ast::TypeExpr {
            kind: ast::TypeExprKind::Union(vec![ty, undefined]),
            span,
        },
    }
}

/// What the signatures of the user's modules can't have: parameter initializers (TypeScript's
/// TS2371), in call signatures and in signatures without a body (interface methods without one,
/// abstract methods, `declare`d functions).
pub(crate) fn check(modules: &[SourceModule], looks: &crate::to_rewrite::Looks) -> Vec<Diagnostic> {
    struct Sigs(Vec<Diagnostic>);
    impl Sigs {
        fn sig(&mut self, s: &ast::CallSig) {
            for p in &s.sig.params {
                if p.default.is_some() && !p.optional && !p.rest {
                    self.0.push(Diagnostic::error(
                        "a parameter initializer is only allowed in a function or constructor implementation",
                        p.span,
                    ));
                }
            }
        }
    }
    impl Sigs {
        /// A signature without a body (an interface's or abstract method, a `declare`d
        /// function): a default value belongs to an implementation; the declaration says only
        /// that the parameter may be left out (`x?: T`). `implemented`: whether implementations
        /// in Velt give it (methods), not a `declare`d function's outside code.
        fn bodiless(&mut self, s: &ast::FnSig, implemented: bool) {
            for p in s.params.iter().filter(|p| p.default.is_some()) {
                if p.optional || p.rest {
                    continue;
                }
                let note = match implemented {
                    true => format!(
                        "declare it optional, `{0}?: T`; an implementation gives its own default with `{0}: T | undefined = …`",
                        p.name.name
                    ),
                    false => format!(
                        "declare it optional, `{0}?: T`, and give the default in a function that calls this one",
                        p.name.name
                    ),
                };
                self.0.push(
                    Diagnostic::error(
                        "a parameter initializer is only allowed in a function or constructor implementation",
                        p.span,
                    )
                    .with_note(note),
                );
            }
        }
    }
    impl<'a> Visit<'a> for Sigs {
        fn item(&mut self, item: &'a ast::Item) {
            match &item.kind {
                ast::ItemKind::Interface(d) => {
                    d.call_sigs.iter().for_each(|s| self.sig(s));
                    for m in d.methods.iter().filter(|m| m.body.is_none()) {
                        self.bodiless(&m.sig, true);
                    }
                }
                ast::ItemKind::Class(c) => {
                    for m in c.methods.iter().filter(|m| m.is_abstract) {
                        self.bodiless(&m.decl.sig, true);
                    }
                }
                // A decorator is never called: its defaults are what its readers see.
                ast::ItemKind::ExternFn(sig) if sig.is_decorator => {}
                ast::ItemKind::ExternFn(sig) => self.bodiless(sig, false),
                _ => {}
            }
        }
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            if let ast::TypeExprKind::Callable { sigs, .. } = &t.kind {
                sigs.iter().for_each(|s| self.sig(s));
            }
        }
    }
    // Each module on its own (`crate::par`), the errors in module order.
    let look = looks.of("look: call_sigs::check", modules);
    let own: Vec<_> = (modules.iter().enumerate())
        .filter(|&(i, m)| !m.is_std && look[i].bodiless_default)
        .map(|(i, m)| (i, m, ()))
        .collect();
    let found = crate::kept_scans::map("call_sigs::check", &own, |(_, m, ())| {
        let mut v = Sigs(vec![]);
        walk_module(&m.ast, &mut v);
        v.0
    });
    found.iter().flat_map(|d| d.iter().cloned()).collect()
}

#[cfg(test)]
#[path = "call_sigs_tests.rs"]
mod tests;

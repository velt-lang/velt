//! TypeScript's overloads in an interface (#964, https://veltlang.com/docs/reference/functions/ "Overloads"):
//! several signatures of one method, which a class or object literal implements with one
//! method that takes every form.
//!
//! Before collection, the signatures `m(a: A): X; m(a: A, b: B): Y;` become one required
//! method that takes every form, `m(a: A, b?: B): any` (each parameter and the result the
//! signatures' type when they agree, else `any`; a parameter optional where a signature leaves
//! it out), and a default method `m#k` per signature whose body calls it: `return
//! this.m(a, b);`, its result converted to the signature's with a check, as for an overloaded
//! function (`crate::overloads`). A call `x.m(args)` picks the first signature that accepts it
//! (`body::expr::overload_call`), so its result has that signature's type.

use velt_syntax::ast;

use crate::overloads::{same_type, sig_name, signature_fn, Found};

/// Does interface `d` declare a method more than once without a body (its overloads)?
pub(crate) fn has_overloads(d: &ast::InterfaceDecl) -> bool {
    d.methods
        .iter()
        .enumerate()
        .any(|(i, m)| plain(m) && d.methods[..i].iter().any(|o| same_name(o, m)))
}

/// Interface `d` with each overloaded method made one method that takes every form plus its
/// signatures as default methods `m#k` (module docs). A set this can't merge (generic or rest
/// signatures, getters, a `void` result next to another) is left as it is: collection reports
/// it.
pub(crate) fn rewrite(d: &mut ast::InterfaceDecl, out: &mut Found) {
    let mut names: Vec<String> = vec![];
    for (i, m) in d.methods.iter().enumerate() {
        if plain(m)
            && d.methods[..i].iter().any(|o| same_name(o, m))
            && !names.contains(&m.sig.name.name)
        {
            names.push(m.sig.name.name.clone());
        }
    }
    for name in names {
        let sigs: Vec<ast::FnSig> = (d.methods.iter())
            .filter(|m| m.sig.name.name == name)
            .map(|m| m.sig.clone())
            .collect();
        if d.methods
            .iter()
            .any(|m| m.sig.name.name == name && !plain(m))
        {
            continue;
        }
        let Some(merged) = merge(&sigs) else {
            continue;
        };
        out.methods.insert(name.clone());
        let at = (d.methods.iter())
            .position(|m| m.sig.name.name == name)
            .unwrap_or(0);
        d.methods.retain(|m| m.sig.name.name != name);
        let mut added = vec![ast::InterfaceMethod {
            sig: merged.clone(),
            body: None,
            is_getter: false,
            is_setter: false,
        }];
        for (k, sig) in sigs.into_iter().enumerate() {
            out.sig_spans.insert(sig.span, sig.name.span);
            let decl = signature_fn(sig, k, &name, true, &merged);
            debug_assert_eq!(decl.sig.name.name, sig_name(&name, k));
            added.push(ast::InterfaceMethod {
                sig: decl.sig,
                body: Some(decl.body),
                is_getter: false,
                is_setter: false,
            });
        }
        let at = at.min(d.methods.len());
        d.methods.splice(at..at, added);
    }
}

/// A method signature without a body that isn't an accessor.
fn plain(m: &ast::InterfaceMethod) -> bool {
    m.body.is_none() && !m.is_getter && !m.is_setter
}

fn same_name(a: &ast::InterfaceMethod, b: &ast::InterfaceMethod) -> bool {
    a.sig.name.name == b.sig.name.name
}

/// One signature taking every form of `sigs` (module docs), or `None` when they have type
/// parameters, rest parameters or `this` parameters, differ in `async`, or have a `void` result
/// next to another (`m#k` converts the result to its own; a `void` has none).
fn merge(sigs: &[ast::FnSig]) -> Option<ast::FnSig> {
    let first = sigs.first()?;
    let simple = |s: &ast::FnSig| {
        s.generics.is_empty()
            && s.this_param.is_none()
            && !s.is_generator
            && s.is_async == first.is_async
            && s.throws.is_none()
            && s.ret.is_some()
            && s.params.iter().all(|p| !p.rest && p.pattern.is_none())
    };
    if !sigs.iter().all(simple) {
        return None;
    }
    let longest = sigs.iter().max_by_key(|s| s.params.len())?;
    let mut params = vec![];
    for (i, p) in longest.params.iter().enumerate() {
        let mut tys: Vec<ast::TypeExpr> = vec![];
        let mut optional = false;
        let mut missing = false;
        let mut always_optional = true;
        for s in sigs {
            match s.params.get(i) {
                Some(q) => {
                    optional |= q.optional;
                    always_optional &= q.optional;
                    let t = match q.optional {
                        true => strip_undefined(&q.ty),
                        false => q.ty.clone(),
                    };
                    if !tys.iter().any(|o| same_type(o, &t)) {
                        tys.push(t);
                    }
                }
                None => (optional, missing) = (true, true),
            }
        }
        // The signatures' type when they agree, else `any`: an implementation takes every form
        // (TypeScript's usual `definition?: any`), and each signature passes its own. A
        // parameter optional wherever it is written is that type too: the longest signature
        // already takes every form (`f(a: string): void; f(a: string, b?: number): void;`).
        let ty = match (tys.len(), missing) {
            (1, false) => tys.remove(0),
            (1, true) if always_optional => tys.remove(0),
            _ => named("any", p.span),
        };
        let mut param = p.clone();
        param.optional = optional;
        match optional {
            true => {
                let undefined = ast::TypeExpr {
                    kind: ast::TypeExprKind::Undefined,
                    span: p.span,
                };
                param.ty = union(vec![ty, undefined], p.span);
                param.default = Some(Box::new(ast::Expr {
                    id: ast::NodeId(u32::MAX),
                    kind: ast::ExprKind::Lit(ast::Lit::Undefined),
                    span: p.span,
                }));
            }
            false => {
                param.ty = ty;
                param.default = None;
            }
        }
        params.push(param);
    }
    // One result type when the signatures agree, else `any`: each implementation's result is
    // checked against every signature's (`body::expr::iface_overload_impls`), and each
    // signature's method converts the result to its own type.
    let ret = first.ret.clone()?;
    let same = (sigs.iter()).all(|s| s.ret.as_ref().is_some_and(|r| same_type(r, &ret)));
    let any_void = sigs.iter().flat_map(|s| &s.ret).any(is_void);
    if !same && (first.is_async || any_void) {
        return None;
    }
    let mut sig = first.clone();
    sig.params = params;
    sig.ret = Some(match same {
        true => ret,
        false => named("any", first.span),
    });
    Some(sig)
}

fn is_void(t: &ast::TypeExpr) -> bool {
    matches!(t.kind, ast::TypeExprKind::Void)
}

/// `t` without the `| undefined` the parser adds to an optional parameter's type.
fn strip_undefined(t: &ast::TypeExpr) -> ast::TypeExpr {
    match &t.kind {
        ast::TypeExprKind::Union(ps) => {
            let rest: Vec<ast::TypeExpr> = (ps.iter())
                .filter(|p| !matches!(p.kind, ast::TypeExprKind::Undefined))
                .cloned()
                .collect();
            union(rest, t.span)
        }
        _ => t.clone(),
    }
}

fn union(mut tys: Vec<ast::TypeExpr>, span: velt_common::Span) -> ast::TypeExpr {
    match tys.len() {
        1 => tys.remove(0),
        _ => ast::TypeExpr {
            kind: ast::TypeExprKind::Union(tys),
            span,
        },
    }
}

fn named(name: &str, span: velt_common::Span) -> ast::TypeExpr {
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.to_string(),
                span,
            }],
            args: vec![],
        },
        span,
    }
}

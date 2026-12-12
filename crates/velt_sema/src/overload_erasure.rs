//! Why TypeScript may accept an overload signature that Velt reports as not fitting its
//! implementation (TS2394, `crate::overloads::report_misfits`): TypeScript compares the two with
//! their type parameters as `any`, so a parameter or result written with one fits whatever it
//! meets. Velt passes the signature's arguments to the implementation, so they must convert.

use velt_syntax::ast;

/// Could signature `sig` fit implementation `imp` once their type parameters are `any`, as
/// TypeScript compares them? Each parameter and the result either are written alike or
/// mention a type parameter on one side. A pair without one (`number` against `string`) TypeScript
/// rejects too. With no type parameter at all, `false`.
pub(crate) fn erasure_fits(sig: &ast::FnSig, imp: &ast::FnSig) -> bool {
    let names: Vec<&str> = (sig.generics.iter().chain(&imp.generics))
        .map(|g| g.name.name.as_str())
        .collect();
    if names.is_empty() {
        return false;
    }
    let fits = |a: &ast::TypeExpr, b: &ast::TypeExpr| {
        crate::overloads::same_type(a, b)
            || mentions_any(a, &names, 0)
            || mentions_any(b, &names, 0)
    };
    let params = (sig.params.iter().zip(&imp.params)).all(|(p, q)| fits(&p.ty, &q.ty));
    let ret = match (&sig.ret, &imp.ret) {
        (Some(a), Some(b)) => fits(a, b),
        _ => true,
    };
    params && ret
}

/// Does `t` name one of `names` (a type parameter) anywhere in it?
fn mentions_any(t: &ast::TypeExpr, names: &[&str], depth: u32) -> bool {
    use ast::TypeExprKind as K;
    if depth > 32 {
        return false;
    }
    let any = |ts: &[ast::TypeExpr]| ts.iter().any(|t| mentions_any(t, names, depth + 1));
    match &t.kind {
        K::Named { path, args } => {
            (path.len() == 1 && names.contains(&path[0].name.as_str())) || any(args)
        }
        K::Array(t) | K::TupleRest(t) | K::TupleOptional(t) | K::Weak(t) | K::KeyOf(t) => {
            mentions_any(t, names, depth + 1)
        }
        K::Tuple(ts) | K::Union(ts) | K::Intersection(ts) => any(ts),
        K::Function { params, ret, .. } => any(params) || mentions_any(ret, names, depth + 1),
        K::GenericFunction { ty, .. } | K::Construct { ty, .. } => {
            mentions_any(ty, names, depth + 1)
        }
        K::Indexed { object, key } => {
            mentions_any(object, names, depth + 1) || mentions_any(key, names, depth + 1)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first overload signature and the implementation of the first function in `src`.
    fn sigs(src: &str) -> (ast::FnSig, ast::FnSig) {
        let (m, d) = velt_syntax::parse_file(velt_common::FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        for item in m.items {
            if let ast::ItemKind::Function(f) = item.kind {
                let sig = f
                    .overloads
                    .into_iter()
                    .next()
                    .expect("an overload signature");
                return (sig, f.sig);
            }
        }
        panic!("no function in {src}");
    }

    /// A signature fits with its type parameters as `any` where every part that differs from
    /// the implementation's is written with one; a result `number` against `string` doesn't,
    /// which TypeScript reports too, so TS2394 gets no note about `any` (#4830's review).
    #[test]
    fn a_signature_fits_as_any_only_where_each_difference_names_a_type_parameter() {
        let cases = [
            ("function r<T>(x: T): number;\nfunction r(x: string): string { return x; }", false),
            ("function f<T>(g: () => T): string;\nfunction f(g: () => string): string { return g(); }", true),
            ("function g(x: number): string;\nfunction g<T extends string>(x: T): string { return x; }", true),
            ("function h(x: number): string;\nfunction h(x: string): string { return x; }", false),
            ("function k<T>(x: T[]): T;\nfunction k(x: unknown[]): unknown { return x[0]; }", true),
        ];
        for (src, fits) in cases {
            let (sig, imp) = sigs(src);
            assert_eq!(erasure_fits(&sig, &imp), fits, "{src}");
        }
    }
}

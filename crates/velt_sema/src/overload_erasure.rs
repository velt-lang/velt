//! Why TypeScript may accept an overload signature that Velt reports as not fitting its
//! implementation (TS2394, `crate::overloads::report_misfits`): TypeScript compares the two with
//! their type parameters as `any`, so a parameter or result written with one fits whatever it
//! meets. Velt passes the signature's arguments to the implementation, so they must convert.

use velt_syntax::ast;

/// Could signature `sig` fit implementation `imp` once their type parameters are `any`, as
/// TypeScript compares them? Each parameter and the result fit with every type parameter as
/// `any` ([`erased_fits`]): a pair without one (`number` against `string`), or with one inside a
/// shape that doesn't fit (`T[]` against `number`), TypeScript rejects too. With no type
/// parameter at all, `false`.
pub(crate) fn erasure_fits(sig: &ast::FnSig, imp: &ast::FnSig) -> bool {
    let names: Vec<&str> = (sig.generics.iter().chain(&imp.generics))
        .map(|g| g.name.name.as_str())
        .collect();
    if names.is_empty() {
        return false;
    }
    let fits = |a: &ast::TypeExpr, b: &ast::TypeExpr| erased_fits(a, b, &names, 0);
    let params = (sig.params.iter().zip(&imp.params)).all(|(p, q)| fits(&p.ty, &q.ty));
    let ret = match (&sig.ret, &imp.ret) {
        (Some(a), Some(b)) => fits(a, b),
        _ => true,
    };
    params && ret
}

/// Do `a` and `b` fit with each of `names` (type parameters) as `any`? A bare type parameter
/// on either side fits anything; the same shape (an array, a tuple, a function type, a named
/// type with its arguments) fits where its parts do; anything else only written alike.
fn erased_fits(a: &ast::TypeExpr, b: &ast::TypeExpr, names: &[&str], depth: u32) -> bool {
    use ast::TypeExprKind as K;
    if is_param(a, names) || is_param(b, names) {
        return true;
    }
    // A union holding a bare type parameter is `any` once it is (`T | undefined` against
    // `string`).
    let union_any = |t: &ast::TypeExpr| matches!(&t.kind, ast::TypeExprKind::Union(ms) if ms.iter().any(|m| is_param(m, names)));
    if union_any(a) || union_any(b) {
        return true;
    }
    // `Array<X>` is `X[]` (and `ReadonlyArray<X>`, `readonly X[]`).
    if let (Some(x), Some(y)) = (array_elem(a), array_elem(b)) {
        return erased_fits(x, y, names, depth + 1);
    }
    if depth > 32 {
        return false;
    }
    let all = |xs: &[ast::TypeExpr], ys: &[ast::TypeExpr]| {
        xs.len() == ys.len()
            && xs
                .iter()
                .zip(ys)
                .all(|(x, y)| erased_fits(x, y, names, depth + 1))
    };
    match (&a.kind, &b.kind) {
        (K::Named { path: p, args: x }, K::Named { path: q, args: y })
            if p.len() == q.len() && p.iter().zip(q).all(|(p, q)| p.name == q.name) =>
        {
            all(x, y)
        }
        (K::Array(x), K::Array(y)) => erased_fits(x, y, names, depth + 1),
        (K::Tuple { elems: xs, .. }, K::Tuple { elems: ys, .. }) | (K::Union(xs), K::Union(ys)) => {
            all(xs, ys)
        }
        (
            K::Function {
                params: p, ret: r, ..
            },
            K::Function {
                params: q, ret: s, ..
            },
        ) => all(p, q) && erased_fits(r, s, names, depth + 1),
        _ => crate::overloads::same_type(a, b),
    }
}

/// The element type of an array type written `X[]`, `Array<X>` or `ReadonlyArray<X>`.
fn array_elem(t: &ast::TypeExpr) -> Option<&ast::TypeExpr> {
    match &t.kind {
        ast::TypeExprKind::Array(x) => Some(x),
        ast::TypeExprKind::Named { path, args }
            if path.len() == 1
                && matches!(path[0].name.as_str(), "Array" | "ReadonlyArray")
                && args.len() == 1 =>
        {
            args.first()
        }
        _ => None,
    }
}

/// Is `t` one of `names` (a type parameter), bare?
fn is_param(t: &ast::TypeExpr, names: &[&str]) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && names.contains(&path[0].name.as_str()))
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
            // `Array<T>` is `T[]`; a union with a bare type parameter is `any`.
            ("function a<T>(x: Array<T>): string;\nfunction a(x: number[]): string { return \"\" + x; }", true),
            ("function u<T>(x: T | undefined): string;\nfunction u(x: string): string { return x; }", true),
            ("function w(x: Array<string>): string;\nfunction w(x: number[]): string { return \"\" + x; }", false),
            // A type parameter inside a shape that doesn't fit, `any` or not: TypeScript rejects.
            ("function s<T>(x: T[]): string;\nfunction s(x: number): string { return \"\" + x; }", false),
            ("function t<T>(get: () => T[]): string;\nfunction t(get: () => string): string { return get(); }", false),
        ];
        for (src, fits) in cases {
            let (sig, imp) = sigs(src);
            assert_eq!(erasure_fits(&sig, &imp), fits, "{src}");
        }
    }
}

//! Rules on written types: Velt's number type names (`velt-number-type`), `bool` (`bool-type`)
//! and suffixed literal types (`number-suffix`).

use velt_syntax::ast::{self, TypeExprKind as T};

use super::{decls, exprs, Cx};
use crate::Fix;

/// Velt's integer types: `tsc` rejects them, and code written with them gets integer
/// arithmetic (`/` truncates), which `number` doesn't have.
pub(crate) const INT_TYPES: &[&str] = &[
    "i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize",
];

/// Check one type (its nested types are visited separately).
pub(super) fn ty(t: &ast::TypeExpr, cx: &mut Cx) {
    match &t.kind {
        T::Named { path, args } => named(t, path, args, cx),
        T::Literal(lit) => exprs::suffix(&lit.lit, t.span, cx),
        T::Function {
            throws: Some(throws),
            ..
        } => decls::throws(throws, false, cx),
        T::Weak(_) => weak_type(t, cx),
        _ => {}
    }
}

/// `weak T`: Velt's weak reference (docs/internals/design/cycles.md "`weak T`"). No fix: without
/// `weak` the reference keeps its target alive.
fn weak_type(t: &ast::TypeExpr, cx: &mut Cx) {
    cx.error(
        "weak-type",
        t.span,
        "`weak` is not TypeScript syntax: it makes a Velt field or variable a weak reference".into(),
        &[
            "TypeScript keeps every reference strong; to refer to an object without keeping it alive, use `WeakRef<T>`, which TypeScript and Velt both have",
        ],
    );
}

fn named(t: &ast::TypeExpr, path: &[ast::Ident], args: &[ast::TypeExpr], cx: &mut Cx) {
    let [name] = path else { return };
    match (name.name.as_str(), args) {
        ("f64", []) => f64_type(t, cx),
        ("f32", []) => cx.error(
            "velt-number-type",
            t.span,
            "`f32` is not a TypeScript type".into(),
            &[
                "TypeScript has one number type, `number` (a 64-bit float); Velt's `f32` is a \
                 32-bit float, which rounds differently",
                "write `number`",
            ],
        ),
        (name @ ("f16" | "bf16"), []) => cx.error(
            "velt-number-type",
            t.span,
            format!("`{name}` is not a TypeScript type"),
            &[
                "TypeScript has one number type, `number` (a 64-bit float); Velt's `f16` and \
                 `bf16` are 16-bit storage floats, which round when written",
                "write `number`, and `Math.f16round(x)` where the value is written",
            ],
        ),
        ("bool", []) => bool_type(t, cx),
        (int, []) if INT_TYPES.contains(&int) => cx.error(
            "velt-number-type",
            t.span,
            format!("`{int}` is not a TypeScript type"),
            &[
                "TypeScript has one number type, `number` (a 64-bit float); Velt's integer \
                 types are machine integers, so `/` truncates and the range is limited",
                "write `number`",
            ],
        ),
        _ => {}
    }
}

fn f64_type(t: &ast::TypeExpr, cx: &mut Cx) {
    let fix = Fix {
        span: t.span,
        replacement: "number".into(),
        title: "replace with `number`".into(),
    };
    cx.error_with_fix(
        "velt-number-type",
        t.span,
        "`f64` is not a TypeScript type".into(),
        &[
            "`f64` is Velt's other name for `number`, the only name TypeScript knows",
            "write `number`",
        ],
        fix,
    );
}

fn bool_type(t: &ast::TypeExpr, cx: &mut Cx) {
    let fix = Fix {
        span: t.span,
        replacement: "boolean".into(),
        title: "replace with `boolean`".into(),
    };
    cx.error_with_fix(
        "bool-type",
        t.span,
        "`bool` is not a TypeScript type".into(),
        &[
            "`bool` is Velt's other name for `boolean`, the only name TypeScript knows",
            "write `boolean`",
        ],
        fix,
    );
}

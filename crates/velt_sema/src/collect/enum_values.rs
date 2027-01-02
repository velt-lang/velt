//! The values of a numeric enum's members: a number, or a constant expression of numbers and the
//! members before it (`Write = 1 << 1`, `All = Read | Write`), as TypeScript computes them; the
//! one before plus 1 for a member without.

use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E, UnaryOp as U};

use super::shapes::const_str;

/// Each member's value; `None` for one whose initializer is no such expression, or no integer.
pub(crate) fn enum_values(e: &ast::EnumDecl) -> Vec<Option<i64>> {
    let mut out: Vec<Option<i64>> = vec![];
    let mut next = 0i64;
    for v in &e.variants {
        let value = match &v.discriminant {
            Some(d) => value(d, e, &out),
            None => Some(next),
        };
        next = value.unwrap_or(next).wrapping_add(1);
        out.push(value);
    }
    out
}

/// Is `e` a string enum (some member has a string)?
pub(crate) fn is_string_enum(e: &ast::EnumDecl) -> bool {
    let mut values = e.variants.iter().filter_map(|v| v.discriminant.as_ref());
    values.any(|d| const_str(d).is_some())
}

/// The value of `x`, in the initializer of the member after the ones with values `before`.
fn value(x: &ast::Expr, e: &ast::EnumDecl, before: &[Option<i64>]) -> Option<i64> {
    let member = |name: &str| {
        let at = e.variants.iter().position(|v| v.name.name == name)?;
        *before.get(at)?
    };
    let of = |x: &ast::Expr| value(x, e, before);
    match &x.kind {
        E::Lit(ast::Lit::Int { value, .. }) => i64::try_from(value.get()).ok(),
        E::Paren(x) => of(x),
        E::Ident(id) => member(&id.name),
        E::Member { object, prop, .. } => match &object.kind {
            E::Ident(id) if id.name == e.name.name => member(&prop.name),
            _ => None,
        },
        E::Unary { op, expr } => match op {
            U::Neg => of(expr)?.checked_neg(),
            U::Plus => of(expr),
            U::BitNot => Some(i64::from(!int32(of(expr)?))),
            _ => None,
        },
        E::Binary { op, lhs, rhs } => {
            let (l, r) = (of(lhs)?, of(rhs)?);
            let (a, b) = (int32(l), int32(r));
            // JavaScript's operators: bitwise ones on 32 bits.
            let bits = match op {
                B::Add => return safe(l.checked_add(r)?),
                B::Sub => return safe(l.checked_sub(r)?),
                B::Mul => return safe(l.checked_mul(r)?),
                B::Div => return (r != 0 && l % r == 0).then(|| l / r),
                B::Rem => return (r != 0).then(|| l % r),
                B::Pow => return safe(l.checked_pow(u32::try_from(r).ok()?)?),
                B::UShr => return Some(i64::from((a as u32).wrapping_shr(b as u32))),
                B::BitOr => a | b,
                B::BitAnd => a & b,
                B::BitXor => a ^ b,
                B::Shl => a.wrapping_shl(b as u32),
                B::Shr => a.wrapping_shr(b as u32),
                _ => return None,
            };
            Some(i64::from(bits))
        }
        _ => None,
    }
}

/// JavaScript's `ToInt32`.
fn int32(n: i64) -> i32 {
    n as i32
}

/// `n` where a `number` holds it exactly.
fn safe(n: i64) -> Option<i64> {
    (n.unsigned_abs() < 1 << 53).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(src: &str) -> Vec<Option<i64>> {
        let (m, diags) = velt_syntax::parse_file(velt_common::FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        match &m.items[0].kind {
            ast::ItemKind::Enum(e) => enum_values(e),
            _ => panic!("no enum"),
        }
    }

    #[test]
    fn constant_expressions_have_javascript_s_values() {
        let src = "enum F { N, R = 1 << 0, W = 1 << 1, RW = R | W, All = ~0, X = F.RW * 2 + 1, Y, \
                   Z = -(8 >> 1), M = 7 % 4, D = 9 / 3, Big = 1 << 33, P = +2 ** 5, S = -1 >>> 28 }";
        let want = [0, 1, 2, 3, -1, 7, 8, -4, 3, 3, 2, 32, 15];
        assert_eq!(values(src), want.map(Some));
    }

    #[test]
    fn other_initializers_have_none() {
        let got = values("enum F { A = f(), B, C = 1 / 2, D = E, E = 4, G = 1 / 0 }");
        assert_eq!(got, [None, Some(1), None, None, Some(4), None]);
    }
}

//! A class's field `kind = "circle" as const` (#6253). It is a `string` until the program needs the
//! literal type (`crate::body::kept_literals`): for an interface the class implements, or to tell
//! the classes of a union apart.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::switch::cases::strip_parens;
use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};

/// The literal type of `kind = "circle" as const`, where the program needs it
/// (`crate::body::kept_literals`); else `None`, a `string` as any value under an `as const` is.
pub(crate) fn as_const_type(cx: &mut Ctx, f: &ast::Field) -> Option<TyId> {
    let (v, at) = as_const_value(cx, f)?;
    if cx.keeps_literals(at) {
        return Some(cx.lit_type(v));
    }
    cx.note_kept_candidate(at, vec![v]);
    None
}

/// The literal of field `kind = "circle" as const`, and where it is written. Not of a `readonly`
/// one, which has its type in any program.
fn as_const_value(cx: &mut Ctx, f: &ast::Field) -> Option<(LitValue, Span)> {
    let ast::ExprKind::Cast { expr, ty } = &strip_parens(f.default.as_ref()?).kind else {
        return None;
    };
    if f.readonly || !crate::body::expr::member::is_as_const(ty) {
        return None;
    }
    let lit = strip_parens(expr);
    let v = cx.lit_value_of(&crate::body::narrow::literal_of(lit)?, lit.span)?;
    Some((v, lit.span))
}

impl Ctx<'_> {
    /// A member of `t` is missing, a union no test has narrowed: of classes told apart by fields
    /// `kind = "a" as const`, those have their literal types in the next check
    /// (`crate::body::kept_literals`).
    pub(crate) fn ask_told_apart(&mut self, t: TyId) {
        let inner = self.ty.core(t).unwrap_or(t);
        for m in self.union_members(inner).unwrap_or_default() {
            let TyKind::Adt(d, _) = *self.ty.kind(m) else {
                continue;
            };
            let decl = self.adt(d).and_then(|a| a.decl.get());
            for f in decl.into_iter().flat_map(|c| &c.fields) {
                if let Some((v, _)) = as_const_value(self, f) {
                    self.ask_literal(v);
                }
            }
        }
    }
}

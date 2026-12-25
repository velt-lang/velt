//! The type of a parameter written with only a default that names a value (`n = LIMIT`,
//! `l = Level.High`, `m = Limits.max`): the parser writes the name as the type, `typeof` it without
//! the word (`velt_syntax` `parser/default_types.rs`), and `Ctx::resolve_query` reads it. It is the
//! type TypeScript infers: `string` for a `const s = "a"`, but `"a" | "b"` for one declared so.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};
use crate::resolve::TyEnv;

impl Ctx<'_> {
    /// The type `t` names by `path`: `typeof` a value, or a default's (module docs), whose type
    /// is to be written where the value's isn't known.
    pub(crate) fn resolve_named_query(
        &mut self,
        t: &ast::TypeExpr,
        path: &[ast::Ident],
        env: &TyEnv,
    ) -> TyId {
        if !path.first().is_some_and(|p| p.span.lo == t.span.lo) {
            return self.resolve_query(t, path, env);
        }
        let before = self.diags.len();
        let ty = self.resolve_query(t, path, env);
        // What the query says is of a `typeof` nobody wrote.
        let own = |d: &Diagnostic| {
            let at = d.labels.first().map(|l| l.span);
            let inside = |s: Span| s.file == t.span.file && s.lo >= t.span.lo && s.hi <= t.span.hi;
            d.is_error() && at.is_some_and(inside)
        };
        let found: Vec<Diagnostic> = self.diags.split_off(before);
        let count = found.len();
        let others: Vec<Diagnostic> = found.into_iter().filter(|d| !own(d)).collect();
        let refused = others.len() < count;
        self.diags.extend(others);
        if refused {
            let names: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
            let value = names.join(".");
            self.error(
                Diagnostic::error(
                    format!("cannot infer the type of this parameter from its default `{value}`"),
                    t.span,
                )
                .with_note("write its type: `x: T = ...`"),
            );
            return self.ty.error;
        }
        ty
    }

    /// `Limits.max`, a static field of class `d`, and `Level.High` of enum `d` as a default
    /// (`stated`), which is a `Level`. `None` for any other member.
    pub(crate) fn query_member(
        &mut self,
        d: DefId,
        m: &ast::Ident,
        stated: bool,
        at: Span,
    ) -> Option<TyId> {
        match &self.info[d.0 as usize] {
            DefInfo::Enum(_) if stated => Some(self.ty.intern(TyKind::Adt(d, vec![]))),
            DefInfo::Adt(a) => {
                let field = *a.statics.get(&m.name)?;
                let ty = self.query_def(field, &m.name, at);
                Some(match stated && self.widens_as_default(field) {
                    true => self.widened(ty),
                    false => ty,
                })
            }
            _ => None,
        }
    }

    /// The type a parameter gets from a default that is the constant `item`, of type `ty`.
    pub(crate) fn default_of_item(&mut self, item: Option<Item>, ty: TyId) -> TyId {
        match item {
            Some(Item::Def(d)) if self.widens_as_default(d) => self.widened(ty),
            _ => ty,
        }
    }

    /// Does TypeScript widen the type of constant `d` where it infers one from its value? The
    /// literal types of a fresh literal, not those of a declared type, an `as const` or another
    /// value.
    fn widens_as_default(&self, d: DefId) -> bool {
        let DefInfo::Global(g) = &self.info[d.0 as usize] else {
            return false;
        };
        let init = g.src.init.filter(|_| g.src.ann.is_none());
        init.is_some_and(fresh)
    }
}

/// Is `e` made of literals here (`"a"`, `-1`, `c ? "a" : "b"`)?
fn fresh(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Paren(x) | ast::ExprKind::Unary { expr: x, .. } => fresh(x),
        ast::ExprKind::Cond { then, els, .. } => fresh(then) && fresh(els),
        _ => false,
    }
}

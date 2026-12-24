//! Which union the members known of a field path count in (`field_narrow`).
//!
//! What a test left of a union is kept as positions among its members (`Fact::Members`). A property
//! that the members of a union each have has another type in each branch that narrows the union:
//! `r.v` of `{ kind: "a"; v: number | string } | { kind: "b"; v: string | boolean }` is one of three
//! unions. The first member of one is none of another, so the token of a path says which union its
//! facts are of ([`FieldToken::of`]), and a read of another type ignores them.
//!
//! Also the reads of a path that a test left some members of, as the union of those.

use velt_common::Span;

use super::field_narrow::FieldToken;
use super::{FnCx, LocalKind};
use crate::hir::{self, LocalId, TyId};

impl FnCx<'_, '_> {
    /// The token among those of path `path` whose `Members` facts count the members of `of`, else
    /// the path's first.
    pub(super) fn token_of(&self, root: LocalId, path: &[String], of: TyId) -> Option<LocalId> {
        let mut tokens = self.f.field_tokens.iter();
        let own = tokens.find(|t| t.of == Some(of) && t.root == root && t.path == path);
        match own {
            Some(t) => Some(t.token),
            None => self.find_token(root, path),
        }
    }

    /// The members of `of`, the type a path reads as (without its nothings), that a test left at
    /// token `t`: unknown where the test was on another union (`FieldToken::of`).
    pub(super) fn allowed_of(&self, t: LocalId, of: TyId) -> Option<Vec<u32>> {
        let mut tokens = self.f.field_tokens.iter();
        let other = tokens.any(|x| x.token == t && x.of.is_some_and(|u| u != of));
        (!other).then(|| self.allowed_members(t)).flatten()
    }

    /// The type of the field path of token `t` ([`FieldToken::ty`]).
    pub(super) fn token_path_ty(&self, t: LocalId) -> Option<TyId> {
        self.f.field_tokens.iter().find(|x| x.token == t)?.ty
    }

    /// The token for a test of the members of a path of type `ty`, those of `of`: `token`, or
    /// another of the path when what is known at `token` counts the members of another union.
    pub(super) fn members_token(&mut self, token: LocalId, of: TyId, ty: TyId) -> LocalId {
        if self.cx.union_def(of).is_none() {
            return token;
        }
        let live = self.allowed_members(token).is_some();
        let Some(at) = (self.f.field_tokens.iter()).position(|t| t.token == token) else {
            return token;
        };
        let first = &self.f.field_tokens[at];
        let other = live && first.of.is_some_and(|u| u != of);
        let (root, path) = (first.root, first.path.clone());
        let at = match other.then(|| self.token_of(root, &path, of)) {
            Some(Some(t)) if t != token => (self.f.field_tokens.iter()).position(|x| x.token == t),
            Some(_) => None,
            None => Some(at),
        };
        let at = at.unwrap_or_else(|| {
            let (unit, span) = (self.cx.ty.unit, self.f.locals[token.0 as usize].span);
            let new = self.new_local("<narrowed field>", unit, false, span, LocalKind::Temp);
            self.f.field_tokens.push(FieldToken {
                root,
                path,
                token: new,
                of: None,
                ty: None,
            });
            self.f.field_tokens.len() - 1
        });
        let t = &mut self.f.field_tokens[at];
        (t.of, t.ty) = (Some(of), Some(ty));
        t.token
    }

    /// The `U | null` (or `| undefined`) field read `h` that a test narrowed to the members
    /// `vs` of `U` (`ms`), but not past its nothing: as the union of those members, with it.
    pub(super) fn narrowed_option_read(
        &mut self,
        h: hir::Expr,
        ms: &[TyId],
        vs: Vec<u32>,
        span: Span,
    ) -> hir::Expr {
        let sub: Vec<TyId> = vs.iter().map(|v| ms[*v as usize]).collect();
        let (Some(n), false) = (self.cx.ty.nothing_of(h.ty), sub.is_empty()) else {
            return h;
        };
        let core = match sub.as_slice() {
            [one] => *one,
            _ => self.cx.union_of(&sub, false, span),
        };
        let target = self.cx.ty.option_of(core, n);
        let outer = std::mem::replace(&mut self.field_retag, true);
        let r = self.option_to_option_narrowed(h, target, Some(vs));
        self.field_retag = outer;
        r.unwrap_or_else(|h| h)
    }

    /// The union field read `h` that a test narrowed to its members `vs` (of `ms`, two or
    /// more): as the union of those members.
    pub(super) fn narrowed_union_read(
        &mut self,
        h: hir::Expr,
        ms: &[TyId],
        vs: Vec<u32>,
        span: Span,
    ) -> hir::Expr {
        let sub: Vec<TyId> = vs.iter().map(|v| ms[*v as usize]).collect();
        if sub.len() < 2 {
            return h;
        }
        let target = self.cx.union_of(&sub, false, span);
        if self.cx.union_def(target).is_none() {
            return h;
        }
        let outer = std::mem::replace(&mut self.field_retag, true);
        let r = self.retag_live(h, target, Some(vs));
        self.field_retag = outer;
        r.unwrap_or_else(|h| h)
    }
}

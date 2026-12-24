//! Which union the members known of a field path count in (`field_narrow`).
//!
//! What a test left of a union is kept as positions among its members (`Fact::Members`). A property
//! that the members of a union each have has another type in each branch that narrows the union:
//! `r.v` of `{ kind: "a"; v: number | string } | { kind: "b"; v: string | boolean }` is one of three
//! unions. The first member of one is none of another, so the token of a path says which union its
//! facts are of ([`FieldToken::of`]), and a read of another type ignores them.
//!
//! Also the reads of a path that a test left some members of, as the union of those, and which tokens
//! a write drops.

use velt_common::Span;
use velt_syntax::ast;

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

    /// Assigning field path `e` (or its root local) drops the narrowing of it and every path
    /// below it.
    pub(crate) fn unnarrow_fields(&mut self, e: &ast::Expr) {
        for t in self.tokens_from(e) {
            self.unnarrow(t);
        }
        // `xs[i] = v` may be any of its elements.
        if let ast::ExprKind::Index { object, index, .. } = &e.kind {
            if self.path_key(index).is_none() {
                self.elements_moved(object);
            }
        }
    }

    /// The tokens of field path `e` (or of a module variable `e`) and of every path below it.
    fn tokens_from(&mut self, e: &ast::Expr) -> Vec<LocalId> {
        let Some((root, path)) = self.field_path(e, false) else {
            // Assigning a module variable drops its narrowing and its field paths'.
            return self.existing_global_token(e).into_iter().collect();
        };
        let tokens = self.f.field_tokens.iter();
        tokens
            .filter(|t| t.root == root && t.path.starts_with(&path))
            .map(|t| t.token)
            .collect()
    }

    /// A loop may run its body again after it writes a field path (`o.v = 5`, `delete r[k]`):
    /// the narrowing of what `s` writes does not hold inside (or after) it (#1280).
    pub(crate) fn unnarrow_written_in(&mut self, s: &ast::Stmt) {
        for t in self.tokens_written_in(s) {
            self.unnarrow(t);
        }
    }

    /// The tokens of the field paths `s` writes, and of those below them.
    pub(super) fn tokens_written_in(&mut self, s: &ast::Stmt) -> Vec<LocalId> {
        if self.f.field_tokens.is_empty() {
            return vec![];
        }
        let mut paths = vec![];
        super::assigned::written_paths(s, &mut paths);
        for p in &paths {
            if let ast::ExprKind::Index { object, index, .. } = &p.kind {
                if self.path_key(index).is_none() {
                    self.elements_moved(object);
                }
            }
        }
        paths
            .into_iter()
            .flat_map(|p| self.tokens_from(p))
            .collect()
    }

    /// The token of field path `e` if a test in this function made one.
    pub(crate) fn existing_field_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if self.f.field_tokens.is_empty() {
            return None;
        }
        let (root, path) = self.field_path(e, false)?;
        self.find_token(root, &path)
    }

    /// The tokens of the field paths rooted at local `l`.
    pub(crate) fn field_tokens_of(&self, l: LocalId) -> Vec<LocalId> {
        let tokens = self.f.field_tokens.iter();
        tokens.filter(|t| t.root == l).map(|t| t.token).collect()
    }

    /// The root local and field names of field token `token`.
    pub(crate) fn token_path(&self, token: LocalId) -> Option<(LocalId, &[String])> {
        let mut tokens = self.f.field_tokens.iter();
        tokens
            .find(|t| t.token == token)
            .map(|t| (t.root, t.path.as_slice()))
    }

    /// The local or the token of the field path `e` names, when a test made one.
    pub(crate) fn known_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if let Some(l) = self.named_local(e) {
            return Some(l);
        }
        let (root, path) = self.field_path(e, false)?;
        self.find_token(root, &path)
    }

    pub(super) fn find_token(&self, root: LocalId, path: &[String]) -> Option<LocalId> {
        let mut tokens = self.f.field_tokens.iter();
        tokens
            .find(|t| t.root == root && t.path == path)
            .map(|t| t.token)
    }
}

//! Narrowing again what a type predicate made of an `unknown`: after `if (!isMsg(x)) return;`,
//! `x` reads as a `Msg` (`Fact::Class`, converted from the value held where it is read), and
//! `if (x.kind === "a")` narrows it as it does a variable declared as a `Msg`.
//!
//! The local (or the token of the field path) is an `unknown`, whose members no fact can count,
//! so such a test is about a *view* of it: a hidden local of the predicate's type, which no code
//! reads or writes. It is a field token below what it views ([`VIEW`]), so an assignment of that
//! ends its facts too. A read converts the value to what the facts of the view leave of the type
//! (`narrowed_to`).

use velt_common::Span;
use velt_syntax::ast;

use super::field_narrow::FieldToken;
use super::narrow::literal_facts::scope_known;
use super::narrow::Fact;
use super::scopes::Excluded;
use super::{FnCx, Frame, LocalKind};
use crate::hir::{LocalId, Nothing, TyId};

/// The last step of a view's path: no property has this name, nor a `r[k]` key's step.
pub(super) const VIEW: &str = "\0view";

/// What the tests of a view found.
pub(super) struct ViewFacts {
    ty: TyId,
    present: bool,
    excluded: Vec<Nothing>,
    members: Option<Vec<u32>>,
    class: Option<TyId>,
}

/// The path (and its root) of the view of local or field token `l` of frame `f`.
fn view_path(f: &Frame, l: LocalId) -> (LocalId, Vec<String>) {
    let of = f.field_tokens.iter().find(|t| t.token == l);
    let (root, mut path) = match of {
        Some(t) => (t.root, t.path.clone()),
        None => (l, vec![]),
    };
    path.push(VIEW.to_string());
    (root, path)
}

/// The view of `l` as a `ty`, when a test in frame `f` made one.
fn view_in(f: &Frame, l: LocalId, ty: TyId) -> Option<LocalId> {
    if !f.has_views {
        return None;
    }
    crate::check_work::view_look();
    let (root, path) = view_path(f, l);
    let mut tokens = f.field_tokens.iter();
    let view = tokens.find(|t| t.root == root && t.ty == Some(ty) && t.path == path);
    view.map(|t| t.token)
}

/// What is known in frame `f` of the view of `l`, if it has one.
pub(super) fn view_facts(f: &Frame, l: LocalId) -> Option<ViewFacts> {
    if !f.has_views {
        return None;
    }
    let ty = scope_known(&f.scopes, l)?.class()?;
    let view = view_in(f, l, ty)?;
    let scopes = || f.scopes.iter();
    let excluded = scopes().flat_map(|s| s.excluded.iter());
    Some(ViewFacts {
        ty,
        present: scopes().any(|s| s.narrowed.contains(&view)),
        excluded: (excluded.filter(|(x, _)| *x == view))
            .filter_map(|(_, e)| match e {
                Excluded::Nothing(n) => Some(*n),
                _ => None,
            })
            .collect(),
        members: scopes().rev().find_map(|s| {
            let known = s.members.iter().rev().find(|(x, _)| *x == view);
            known.map(|(_, vs)| vs.clone())
        }),
        class: scope_known(&f.scopes, view).and_then(|k| k.class()),
    })
}

impl FnCx<'_, '_> {
    /// The view of `l`, a local or field token of type `of`, and its type: made when missing,
    /// `None` unless `of` is an `unknown` (`object`, `Function`) that a type predicate narrowed
    /// to a union or a type with a nothing, of which a test leaves a part.
    pub(in crate::body) fn view_of(&mut self, l: LocalId, of: TyId) -> Option<(LocalId, TyId)> {
        self.cx.dynamic(of)?;
        self.view(l)
    }

    /// The same of an `l` known to be one.
    fn view(&mut self, l: LocalId) -> Option<(LocalId, TyId)> {
        let ty = self.narrowed_class(l)?;
        let core = self.cx.ty.core(ty);
        if self.cx.dynamic(ty).is_some() || core.is_none() && self.cx.union_def(ty).is_none() {
            return None;
        }
        if let Some(view) = view_in(&self.f, l, ty) {
            return Some((view, ty));
        }
        let (root, path) = view_path(&self.f, l);
        let span = self.f.locals[l.0 as usize].span;
        let token = self.new_local("<view>", ty, false, span, LocalKind::Temp);
        self.f.has_views = true;
        self.f.field_tokens.push(FieldToken {
            root,
            path,
            token,
            of: None,
            ty: Some(ty),
        });
        Some((token, ty))
    }

    /// The local that a test of variable `e` is about, and its type: `e`'s own, or the view of
    /// it ([`Self::view_of`]).
    pub(in crate::body) fn tested_local(&mut self, e: &ast::Expr) -> Option<(LocalId, TyId)> {
        let l = self.named_local(e)?;
        let ty = self.local_ty(l);
        Some(self.view_of(l, ty).unwrap_or((l, ty)))
    }

    /// The token that a null test of field path `e` is about: the path's, or its view's.
    pub(super) fn tested_path(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let token = self.field_token(e)?;
        if self.narrowed_class(token).is_none() {
            return Some(token);
        }
        let found = self.field_with_members(e).map(|f| f.0);
        Some(found.filter(|&v| self.viewed(v).is_some()).unwrap_or(token))
    }

    /// What `l` was narrowed to by a type predicate or a class test (`narrowed_class`), without
    /// what later tests ruled out.
    pub(crate) fn narrowed_to(&mut self, l: LocalId) -> Option<TyId> {
        match view_facts(&self.f, l) {
            Some(v) => Some(self.left_of(v)),
            None => self.narrowed_class(l),
        }
    }

    /// The view of `l`, when it has one here.
    pub(in crate::body) fn live_view(&self, l: LocalId) -> Option<LocalId> {
        // Asked at every read of a variable, and few functions have a view.
        if !self.f.has_views {
            return None;
        }
        view_in(&self.f, l, self.narrowed_class(l)?)
    }

    /// The type tests left of a view's.
    pub(super) fn left_of(&mut self, v: ViewFacts) -> TyId {
        let nothing = match self.cx.ty.nothing_of(v.ty) {
            Some(_) if v.present => None,
            Some(Nothing::Both) if v.excluded.contains(&Nothing::Null) => Some(Nothing::Undefined),
            Some(Nothing::Both) if v.excluded.contains(&Nothing::Undefined) => Some(Nothing::Null),
            n => n,
        };
        let mut t = self.cx.ty.core(v.ty).unwrap_or(v.ty);
        let mut one = true;
        if let (Some(ms), Some(vs)) = (self.cx.union_members(t), v.members) {
            let left: Vec<TyId> = vs.iter().map(|&i| ms[i as usize]).collect();
            one = left.len() == 1;
            if let [m] = left.as_slice() {
                t = *m;
            } else if !left.is_empty() && left.len() < ms.len() {
                t = self.cx.union_of(&left, false, Span::DUMMY);
            }
        } else if self.cx.union_def(t).is_some() {
            one = false;
        }
        // The subclass an `instanceof` found, of the one member that is left.
        if let Some(c) = v.class.filter(|&c| one && self.cx.class_of(c).is_some()) {
            t = c;
        }
        match nothing {
            Some(n) => self.cx.ty.option_of(t, n),
            None => t,
        }
    }

    /// What `view` is a view of, when it is one: a local, or the token of a field path.
    fn viewed(&self, view: LocalId) -> Option<LocalId> {
        let (root, path) = self.token_path(view)?;
        let (last, path) = path.split_last()?;
        match (last == VIEW, path.is_empty()) {
            (false, _) => None,
            (true, true) => Some(root),
            (true, false) => self.find_token(root, path),
        }
    }

    /// Is `l` a view of a union of which tests left one member? An `unknown` that a guard made that
    /// union is of the member's type there, which a test of a property says nothing about: only a
    /// variable declared as the union is `never` where the last one is ruled out, as in TypeScript.
    pub(in crate::body) fn guard_left_one(&self, l: LocalId) -> bool {
        self.viewed(l).is_some() && self.allowed_members(l).is_some_and(|vs| vs.len() == 1)
    }

    /// The local or token `l` that the cases of a `switch` narrow, or for a view the one of what
    /// is left of its type here: the type of the value the cases are compared with.
    pub(super) fn switched_view(&mut self, l: LocalId) -> LocalId {
        let Some(of) = self.viewed(l) else {
            return l;
        };
        let Some(left) = self.narrowed_to(of).filter(|&t| t != self.local_ty(l)) else {
            return l;
        };
        self.narrow(&Fact::Class(of, left));
        self.view(of).map_or(of, |(view, _)| view)
    }

    /// Facts of a call (at `span`) of a predicate `v is target` on `arg`, an `unknown` that another
    /// predicate made a union or an optional: the members a `target` is. `None` where no members
    /// tell (a `target` that is none of them).
    pub(in crate::body) fn view_predicate_facts(
        &mut self,
        arg: &ast::Expr,
        target: TyId,
        span: Span,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (view, nullable, u) = match self.local_with_members(arg) {
            Some(found) => found,
            None => (self.field_with_members(arg)).map(|(l, nullable, u, _)| (l, nullable, u))?,
        };
        self.viewed(view)?;
        let mut facts = match self.cx.class_of(target) {
            Some((class, _)) => self.class_facts(arg, class),
            None => self.predicate_type_facts(view, nullable, u, target, (arg, span))?,
        };
        // One that is of a member's type may refuse some of its values (`x is Big` for those over
        // 10), and the value held is converted where it is read: every member is left where it is
        // `false`.
        if self.cx.class_of(target).is_none() {
            facts.1.clear();
        }
        let tells = |f: &Fact| match f {
            Fact::Class(_, t) => self.cx.class_of(*t).is_some(),
            _ => true,
        };
        (!facts.0.is_empty() && facts.0.iter().all(tells)).then_some(facts)
    }

    /// The token of field path `e` of type `unknown` (`object`, `Function`; not `any`), not of
    /// its view.
    pub(in crate::body) fn dynamic_path(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let (token, _, u, _) = self.field_with_members(e)?;
        match self.viewed(token) {
            Some(of) => Some(of),
            None => {
                let d = self.cx.dynamic(u)?;
                (d != crate::any::Dynamic::Any).then_some(token)
            }
        }
    }
}

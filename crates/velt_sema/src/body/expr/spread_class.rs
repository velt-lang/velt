//! `{ ...p }` of a class instance copies every own property of the value, as JavaScript does
//! (#6860): the `private` fields, which only the types hide, and what a subclass adds where `p`
//! holds an instance of one. The copy has the type TypeScript gives it, without these, where nothing
//! shows them. Where the program could tell (it prints, serializes, spreads or lists the keys of such
//! a copy: `crate::object_copies::left_out`), the check runs another round in which it has them:
//!
//! ```text
//! { ...p }   →   { ...<whole>, ...(<whole> instanceof Q ? { last: <whole>.last } : {}) }
//! ```
//!
//! for each subclass `Q` of `p`'s class that adds fields, a base class before its subclasses, whose
//! fields are optional ones of the copy's type. A program that doesn't compile with these types is
//! checked without them, as `left_out` says. Where another object type is expected, the literal is
//! checked as written. A generic class's subclasses, and a generic subclass, which `instanceof`
//! can't narrow to, are not covered.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ObjectProp};

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};

/// A subclass and the fields it adds.
pub(crate) type Added = (DefId, Vec<String>);

impl FnCx<'_, '_> {
    /// The literal `props`, which has a spread, where a value of type `exp` is expected.
    pub(super) fn whole_spread(
        &mut self,
        props: &[ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        // Also a type parameter being inferred (`JSON.stringify<T>`).
        let open = exp.is_none_or(|t| {
            let param = matches!(self.cx.ty.kind(t), TyKind::Param(_));
            param || t == self.cx.ty.error || self.cx.dynamic(t).is_some()
        });
        if !open || self.cx.scopes[self.module].is_std {
            return self.spread_object(props, None, exp, span);
        }
        let types: Vec<Option<TyId>> = props.iter().map(|p| self.instance_spread(p)).collect();
        if !self.cx.object_copies.left_out.has_own(span) {
            let h = self.spread_object(props, None, exp, span);
            self.note_copied_less((&types, &[]), h.ty, span);
            return h;
        }
        for p in props {
            if let ObjectProp::Spread(e) = p {
                if !self.whole_sources.contains(&e.span) {
                    self.whole_sources.push(e.span);
                }
            }
        }
        let added: Vec<Vec<Added>> = (types.iter())
            .map(|t| t.map_or(vec![], |t| self.cx.added_by_subclasses(t).0))
            .collect();
        if added.iter().all(Vec::is_empty) {
            return self.spread_object(props, None, exp, span);
        }
        if let ([ObjectProp::Spread(e)], [added]) = (props, &added[..]) {
            return self.copied_whole(e, added, exp, span);
        }
        // Beside other properties each such copy is a literal of its own, made in its turn.
        let props: Vec<ObjectProp> = (props.iter().zip(&added))
            .map(|(p, added)| match p {
                ObjectProp::Spread(e) if !added.is_empty() => {
                    let own = vec![ObjectProp::Spread(e.clone())];
                    ObjectProp::Spread(synth(E::Object(own), e.span))
                }
                p => p.clone(),
            })
            .collect();
        self.spread_object(&props, None, exp, span)
    }

    /// Does the spread at `at` copy a `private` field that class `owner` declares? One of the
    /// program's, in a copy that has every field: what a class of std keeps in one is no property in
    /// JavaScript.
    pub(super) fn private_copied(&self, owner: DefId, at: Span) -> bool {
        let module = self.cx.adt(owner).map(|a| a.module);
        self.private_allowed(owner)
            || module.is_some_and(|m| !self.cx.scopes[m].is_std) && self.whole_sources.contains(&at)
    }

    /// The type of the instance of a class of the program that `p` spreads.
    fn instance_spread(&mut self, p: &ObjectProp) -> Option<TyId> {
        let ObjectProp::Spread(e) = p else {
            return None;
        };
        if matches!(strip_parens(e).kind, E::Object(_)) {
            return None;
        }
        let t = match self.peek_ty(e) {
            Some(t) => t,
            None => self.remembered_type(e)?,
        };
        let core = self.cx.ty.core(t).unwrap_or(t);
        let (d, _) = self.cx.class_of(core)?;
        let module = self.cx.adt(d)?.module;
        (!self.cx.scopes[module].is_std).then_some(core)
    }

    /// Notes what the copy of type `to` at `span` lacks of the instances of `types` it spreads,
    /// without the keys `taken` before it.
    pub(in crate::body) fn note_copied_less(
        &mut self,
        (types, taken): (&[Option<TyId>], &[String]),
        to: TyId,
        span: Span,
    ) {
        let mut absent: Vec<String> = vec![];
        for &t in types.iter().flatten() {
            absent.extend(self.cx.private_fields(t));
            let added = self.cx.added_by_subclasses(t).0;
            absent.extend(added.into_iter().flat_map(|(_, fields)| fields));
        }
        if absent.is_empty() || self.cx.ty.has_error(to) {
            return;
        }
        let kept = self.field_names(to).unwrap_or_default();
        absent.retain(|f| !kept.contains(f) && !taken.contains(f));
        absent.sort();
        absent.dedup();
        if !absent.is_empty() {
            (self.cx.object_copies.left_out).note(to, (kept, absent), span);
        }
    }

    /// `{ ...e }` with the fields `added` (module docs).
    fn copied_whole(
        &mut self,
        e: &ast::Expr,
        added: &[Added],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        self.push_scope();
        let mut lets = vec![];
        let h = self.expr(e, None, Want::Borrow);
        let name = format!("<whole@{}>", span.lo);
        self.named_temp(&name, h, &mut lets);
        let at = e.span;
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span: at,
        };
        let whole = synth(E::Ident(ident(&name)), at);
        let mut props = vec![ObjectProp::Spread(whole.clone())];
        for (i, (d, fields)) in added.iter().enumerate() {
            // A spread is known by its place, so each has one.
            let own = Span {
                hi: at.hi + 1 + i as u32,
                ..at
            };
            let class = ast::TypeExprKind::Named {
                path: vec![ident(&format!("{}{}", crate::generated::CLASS, d.0))],
                args: vec![],
            };
            let test = E::InstanceOf {
                expr: Box::new(whole.clone()),
                ty: ast::TypeExpr {
                    kind: class,
                    span: at,
                },
            };
            let copies = (fields.iter())
                .map(|f| {
                    let read = E::Member {
                        object: Box::new(whole.clone()),
                        prop: ident(f),
                        optional: false,
                    };
                    ObjectProp::KeyValue(ident(f), synth(read, at))
                })
                .collect();
            let cond = E::Cond {
                cond: Box::new(synth(test, own)),
                then: Box::new(synth(E::Object(copies), own)),
                els: Box::new(synth(E::Object(vec![]), own)),
            };
            props.push(ObjectProp::Spread(synth(cond, own)));
        }
        let outer = self.whole_copy.replace(at);
        let h = self.spread_object(&props, None, exp, span);
        self.whole_copy = outer;
        self.pop_scope();
        self.with_lets(lets, h)
    }
}

impl Ctx<'_> {
    /// The fields that subclasses of the class of `t` add to its instances, a base class before
    /// its subclasses; and whether a subclass is left out of them (module docs).
    pub(crate) fn added_by_subclasses(&self, t: TyId) -> (Vec<Added>, bool) {
        let core = self.ty.core(t).unwrap_or(t);
        let Some((d, args)) = self.class_of(core) else {
            return (vec![], false);
        };
        let user = |s: DefId| {
            (self.adt(s)).filter(|a| a.kind == AdtKind::Class && !self.modules[a.module].is_std)
        };
        if user(d).is_none() {
            return (vec![], false);
        }
        let mut subs: Vec<DefId> = (self.adt_defs().iter().copied())
            .filter(|&s| s != d && user(s).is_some() && self.class_extends(s, d))
            .collect();
        // A subclass is of a class that is found before it, however they are declared.
        subs.sort_by_key(|&s| (self.class_depth(s), s.0));
        let mut out = vec![];
        let mut open = false;
        for s in subs {
            let Some(a) = user(s) else { continue };
            let base = a
                .base
                .and_then(|b| self.class_of(b))
                .and_then(|(b, _)| self.adt(b));
            let inherited =
                |name: &str| base.is_some_and(|b| b.fields.iter().any(|f| f.name == name));
            let added: Vec<String> = (a.fields.iter())
                .filter(|f| !f.name.starts_with(ast::PRIVATE_NAME_PREFIX) && !f.declared_only)
                .filter(|f| !inherited(&f.name))
                .map(|f| f.name.clone())
                .collect();
            if added.is_empty() {
                continue;
            }
            match args.is_empty() && a.generics.names.is_empty() {
                true => out.push((s, added)),
                false => open = true,
            }
        }
        (out, open)
    }

    /// The `private` fields that classes of the program declare for the instances of class type `t`.
    pub(crate) fn private_fields(&self, t: TyId) -> Vec<String> {
        let Some(a) = self.class_of(t).and_then(|(d, _)| self.adt(d)) else {
            return vec![];
        };
        let user = |s: DefId| self.adt(s).is_some_and(|a| !self.modules[a.module].is_std);
        (a.fields.iter())
            .filter(|f| f.private_to.is_some_and(user))
            .filter(|f| !f.name.starts_with(ast::PRIVATE_NAME_PREFIX))
            .map(|f| f.name.clone())
            .collect()
    }

    /// How many classes class `d` extends.
    fn class_depth(&self, d: DefId) -> usize {
        let base = |d: DefId| Some(self.class_of(self.adt(d)?.base?)?.0);
        std::iter::successors(base(d), |&d| base(d))
            .take(64)
            .count()
    }
}

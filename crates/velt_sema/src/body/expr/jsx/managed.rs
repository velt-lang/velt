//! `JSX.LibraryManagedAttributes<C, P>` of an automatic runtime: what a component's props are
//! where it is a tag, as `tsc` reads it. `C` is the component's type and `P` its props;
//! `JSX.IntrinsicAttributes` is added to what it gives. A tag of an intrinsic element has none.
//!
//! Only what a tag is checked against changes: the props object is made for the runtime's `props`
//! parameter, whatever the component declares. A runtime without the type costs one lookup when
//! it is loaded, one with it an alias's expansion per component type (`Ctx::alias_once`).
//!
//! The props of a generic component mention type parameters, over which Velt evaluates no mapped
//! or conditional type. It is evaluated twice: first with each parameter held by a type of its
//! own (`stand_ins`), which gives the attributes their contextual types and lets them
//! infer; then at the inferred type arguments, which the values are checked against
//! (`managed_at`).

use velt_common::Span;
use velt_syntax::ast;

use super::automatic::Automatic;
use super::automatic_decl::Declared;
use super::component::{Component, ComponentFn};
use crate::body::FnCx;
use crate::ctx::{Ctx, Item};
use crate::hir::{TyId, TyKind};
use crate::types::map_children;

/// The member of the namespace `JSX`.
pub(super) const NAME: &str = "LibraryManagedAttributes";

/// What a component's attributes are made of.
#[derive(Clone, Copy)]
pub(super) struct Managed {
    item: Item,
    /// The component's type and its props type.
    component: TyId,
    props: TyId,
    at: Span,
}

/// Does `item` take the component's type and its props? As in `tsc`, a type with fewer than two
/// parameters is not applied.
pub(super) fn applies(cx: &Ctx, item: Item) -> bool {
    let takes = match item {
        Item::Alias(a) => cx.aliases[a as usize].decl.generics.len(),
        Item::Def(d) => match (cx.iface(d), cx.adt(d)) {
            (Some(i), _) => i.generics.len(),
            (_, Some(a)) => a.generics.len(),
            _ => 0,
        },
    };
    takes >= 2
}

impl FnCx<'_, '_> {
    /// The attributes component `c` declares through `a`'s `LibraryManagedAttributes`; `None`
    /// when the runtime has none, or the props are `any`. `Err` once reported.
    pub(super) fn managed_props(
        &mut self,
        a: &Automatic,
        c: &Component,
        at: Span,
    ) -> Result<Option<Declared>, ()> {
        let Some(item) = a.managed.filter(|_| self.cx.dynamic(c.props).is_none()) else {
            return Ok(None);
        };
        let managed = Managed {
            item,
            component: self.component_ty(c),
            props: c.props,
            at,
        };
        let names = &c.type_params.names;
        let n = names.len();
        if n == 0 || !self.cx.has_type_params(c.props) {
            let t = self.apply_managed(&managed, managed.component, managed.props);
            let shown = self.managed_shown(&managed, names, t == c.props);
            return self.managed_decl(t, shown).map(Some);
        }
        let (slots, open) = self.stand_ins(c, n);
        let [component, props] =
            [managed.component, managed.props].map(|t| self.cx.subst(t, &slots));
        let t = self.apply_managed(&managed, component, props);
        let shown = self.managed_shown(&managed, names, t == props);
        let mut decl = self.managed_decl(t, shown)?;
        // An attribute the mapping left as it was is the component's own again.
        let own = self.declared_of(c.props, String::new());
        let held = self.declared_of(props, String::new());
        for f in &mut decl.fields {
            let field = |d: &Option<Declared>| {
                let found = d.as_ref()?.fields.iter().find(|o| o.name == f.name);
                found.map(|o| o.ty)
            };
            f.ty = match (field(&own), field(&held)) {
                (Some(own), Some(held)) if held == f.ty => own,
                _ => self.without_stand_ins(f.ty, &open),
            };
        }
        decl.rest = decl.rest.map(|t| self.without_stand_ins(t, &open));
        decl.managed = Some(managed);
        Ok(Some(decl))
    }

    /// The attributes in `decl` of a generic component at its type arguments `args`, where the
    /// props were mapped with type parameters still open.
    pub(super) fn managed_at(&mut self, decl: &mut Declared, args: &[TyId]) {
        let Some(m) = decl.managed.take() else {
            return;
        };
        if args.contains(&self.cx.ty.error) {
            return;
        }
        let [component, props] = [m.component, m.props].map(|t| self.cx.subst(t, args));
        let t = self.apply_managed(&m, component, props);
        let Ok(known) = self.managed_decl(t, String::new()) else {
            return;
        };
        for k in known.fields {
            if let Some(f) = decl.fields.iter_mut().find(|f| f.name == k.name) {
                f.ty = k.ty;
            }
        }
        decl.rest = known.rest;
    }

    fn apply_managed(&mut self, m: &Managed, component: TyId, props: TyId) -> TyId {
        let name = ast::Ident {
            name: NAME.to_string(),
            span: m.at,
        };
        let written = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![name],
                args: vec![],
            },
            span: m.at,
        };
        let args = vec![component, props];
        self.cx.item_type_args(m.item, NAME, args, &written)
    }

    /// How the attributes are named in messages: by the mapping, or as the props it `kept`.
    fn managed_shown(&self, m: &Managed, names: &[String], kept: bool) -> String {
        let props = self.cx.display_in(m.props, names);
        match kept {
            true => props,
            false => format!(
                "{NAME}<{}, {props}>",
                self.cx.display_in(m.component, names)
            ),
        }
    }

    fn managed_decl(&mut self, t: TyId, shown: String) -> Result<Declared, ()> {
        if self.cx.ty.has_error(t) {
            return Err(()); // reported where the type was evaluated
        }
        if let Some(decl) = self.declared_of(t, shown) {
            return Ok(decl);
        }
        // `never` and the like: no attribute fits, whatever its name.
        Ok(Declared::empty(self.cx.display(t)))
    }

    /// The type of component `c`, TypeScript's `typeof C`.
    fn component_ty(&mut self, c: &Component) -> TyId {
        let params = match &c.func {
            ComponentFn::Value(v) => return v.ty,
            ComponentFn::Named { callee, .. } => match self.named_fn(callee) {
                Some((d, _)) => self.cx.declared_params(d).iter().map(|p| p.ty).collect(),
                None => vec![c.props],
            },
        };
        let kind = TyKind::FnPtr {
            params,
            ret: c.ret,
            throws: self.cx.ty.never,
            rest: false,
        };
        self.cx.ty.intern(kind)
    }

    /// A type for each of the `n` type parameters of `c`: what it extends, or an object type
    /// nothing else is, which no `X extends Y` in the mapping takes for another; and which are
    /// of the second kind.
    fn stand_ins(&mut self, c: &Component, n: usize) -> (Vec<TyId>, Vec<(u32, TyId)>) {
        let never = self.cx.ty.never;
        let mut open = vec![];
        let mut slots = vec![];
        for k in 0..n {
            slots.push(match self.param_bound(&c.type_params, k) {
                Some(b) => b,
                None => {
                    let field = (format!("<type parameter {k}>"), never);
                    let t = self.cx.anon_type(&[field], self.module);
                    open.push((k as u32, t));
                    t
                }
            });
        }
        (slots, open)
    }

    /// `t` with the type parameters in place of the types that held them.
    fn without_stand_ins(&mut self, t: TyId, open: &[(u32, TyId)]) -> TyId {
        if let Some((k, _)) = open.iter().find(|(_, s)| *s == t) {
            return self.cx.ty.param(*k);
        }
        let kind = self.cx.ty.kind(t).clone();
        let mapped = map_children(&kind, &mut |c| self.without_stand_ins(c, open));
        match mapped == kind {
            true => t,
            false => self.cx.ty.intern(mapped),
        }
    }
}

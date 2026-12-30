//! The members visible to `T extends P`. These are types only. Taking a
//! class value as a record still can't turn its methods into stored fields.

use crate::anon::{shape_field, ShapeField};
use crate::ctx::{Ctx, Item};
use crate::hir::{DefId, Nothing, TyId, TyKind};
use velt_syntax::ast;

#[path = "early_methods.rs"]
mod early_methods;

/// A method and a function-valued property can have exactly the same
/// interned type. Keep their spelling at the use, never on that type.
#[derive(Clone, Copy, Default)]
pub(super) struct Pattern<'a> {
    written: Option<(usize, &'a ast::TypeExpr)>,
    pub method: bool,
}

impl<'a> Pattern<'a> {
    pub fn new(module: usize, ty: &'a ast::TypeExpr) -> Self {
        Self {
            written: Some((module, ty)),
            method: false,
        }
    }

    pub fn element(self) -> Self {
        if let Some((module, t)) = self.written {
            if let ast::TypeExprKind::Array(elem) = &t.kind {
                return Self::new(module, elem);
            }
        }
        Self::default()
    }

    pub fn member<'m: 'a>(self, cx: &Ctx<'m>, p: TyId, name: &str) -> Self {
        if let TyKind::Dyn(i, _) = *cx.ty.kind(p) {
            let method = cx.pattern_method(i, name);
            return Self {
                method,
                written: None,
            };
        }
        let Some((mut module, mut ty)) = self.written else {
            return Self::default();
        };
        let mut seen = vec![];
        while let ast::TypeExprKind::Named { path, .. } = &ty.kind {
            let Some(Item::Alias(a)) = cx.lookup_type_path_at(module, path, ty.span) else {
                break;
            };
            if seen.contains(&a) {
                break;
            }
            seen.push(a);
            let info = &cx.aliases[a as usize];
            module = info.module;
            ty = &info.decl.ty;
        }
        if let ast::TypeExprKind::Object(fields) = &ty.kind {
            if let Some(f) = fields.iter().find(|f| f.name.name == name) {
                // parse_method_sig_type starts the type at the member's
                // name. A property's type starts after its colon.
                return Self {
                    written: Some((module, &f.ty)),
                    method: f.accessors.is_empty() && f.ty.span.lo == f.span.lo,
                };
            }
        }
        Self::default()
    }
}

impl Ctx<'_> {
    pub(super) fn is_conditional_interface(&self, t: TyId, i: DefId) -> bool {
        self.dynamic(t).is_none() && !self.is_view(i) && self.iface(i).is_some()
    }

    pub(super) fn conditional_fields(
        &mut self,
        t: TyId,
        types_only: bool,
    ) -> Option<Vec<ShapeField>> {
        let TyKind::Dyn(i, mut args) = self.ty.kind(t).clone() else {
            return self.relatable_fields(t);
        };
        if !types_only || !self.is_conditional_interface(t, i) {
            return None;
        }
        crate::collect::shapes::ensure_fields(self, i).ok()?;
        let info = self.iface(i)?;
        let mut fields: Vec<_> = info.fields.iter().map(shape_field).collect();
        let methods = info.methods.clone();
        let early = !self.bodies_ok
            && info
                .decl
                .get()
                .is_some_and(|d| d.methods.len() > methods.len() || !d.extends.is_empty());
        if early {
            self.type_level.expanded.unsettled += 1;
            if self.sigq.sig_fill {
                self.sigq.sig_deferred = true;
                return None;
            }
            return self.early_interface(t);
        }
        for f in &mut fields {
            f.ty = self.subst(f.ty, &args);
        }
        args.push(t);
        for (j, m) in methods.iter().enumerate() {
            if crate::defs::is_setter_key(&m.name) {
                continue;
            }
            let ty = if m.is_getter {
                self.subst(m.ret, &args)
            } else {
                let n = args.len();
                if !m.generics.names.is_empty() {
                    let unknown = self.infer_found_nothing(&m.name, m.span);
                    args.resize(n + m.generics.len(), unknown);
                }
                let ty = self.method_fn_ty(i, &args, j)?;
                args.truncate(n);
                ty
            };
            fields.push(ShapeField::plain(&m.name, ty));
        }
        Some(fields)
    }

    /// Only look up names the pattern asks for. A hidden property isn't
    /// absent: it conflicts even with an optional public property.
    pub(super) fn class_signatures(
        &mut self,
        s: TyId,
        pf: &[ShapeField],
        sf: &mut Vec<ShapeField>,
        pending: &mut Option<(String, velt_common::Span)>,
    ) -> bool {
        let Some((d, args)) = self.class_of(s) else {
            return true;
        };
        for f in pf {
            if sf.iter().any(|g| g.name == f.name) {
                continue;
            }
            if self
                .adt(d)
                .is_some_and(|a| a.fields.iter().any(|g| g.name == f.name))
            {
                return false;
            }
            if !self.bodies_ok {
                self.type_level.expanded.unsettled += 1;
                if self.sigq.sig_fill {
                    self.sigq.sig_deferred = true;
                    return false;
                }
            }
            if self.overloaded_methods.contains(&f.name) {
                // TypeScript infers from the last overload only. Without
                // inference any of the public signatures can satisfy it.
                let last_only = self.has_infer(f.ty);
                let start = sf.len();
                let mut k = 0;
                loop {
                    let name = crate::overloads::sig_name(&f.name, k);
                    let Some(candidate) = self.signature_of(s, d, &args, &name, f, pending) else {
                        break;
                    };
                    if last_only {
                        sf.truncate(start);
                    }
                    if let Ok(ty) = candidate {
                        sf.push(ShapeField::plain(&f.name, ty));
                    }
                    k += 1;
                }
                if k != 0 {
                    if sf.len() == start {
                        return false;
                    }
                    continue;
                }
            }
            match self.signature_of(s, d, &args, &f.name, f, pending) {
                None => {}
                Some(Ok(ty)) => sf.push(ShapeField::plain(&f.name, ty)),
                Some(Err(())) => return false,
            }
        }
        // An instance with just methods isn't an empty object for the
        // weak-type check, even when none of their names matched.
        !(sf.is_empty()
            && pf.iter().all(|f| f.optional)
            && self
                .nearest_class(d, |_, a| {
                    a.methods.iter().any(|m| !m.is_static).then_some(())
                })
                .is_some())
    }

    /// None for no instance member, Err for one that cannot match.
    fn signature_of(
        &mut self,
        s: TyId,
        d: DefId,
        args: &[TyId],
        name: &str,
        field: &ShapeField,
        pending: &mut Option<(String, velt_common::Span)>,
    ) -> Option<Result<TyId, ()>> {
        if self.bodies_ok {
            let found = crate::collect::lookup_method(self, d, args, name)?;
            if found.is_static() {
                return None;
            }
            return Some(self.conditional_method(s, found).ok_or(()));
        }
        for (owner, args) in crate::dispatch::class_chain(self, d, args.to_vec()) {
            let a = self.adt(owner)?;
            let Some(m) = a
                .decl
                .get()?
                .methods
                .iter()
                .find(|m| !m.is_static && !m.is_setter && m.decl.sig.name.name == name)
            else {
                continue;
            };
            if m.is_private || m.is_protected {
                return Some(Err(()));
            }
            let sig = &m.decl.sig;
            // Do this before resolving *any* parameter or result. The type
            // that asks the question may itself be written on the method.
            let mut discard = false;
            if !m.is_getter {
                let pt = self.ty.core(field.ty).unwrap_or(field.ty);
                discard = self.unconstrained_result(pt);
                if let TyKind::FnPtr {
                    params, rest, ret, ..
                } = self.ty.kind(pt)
                {
                    if !rest
                        && sig
                            .params
                            .iter()
                            .skip(params.len())
                            .any(|p| !p.optional && p.default.is_none() && !p.rest)
                    {
                        return Some(Err(()));
                    }
                    discard = *ret == self.ty.unit || self.unconstrained_result(*ret);
                }
            }
            let site = self.type_level.alias_site.unwrap_or(sig.name.span);
            if self
                .sigq
                .filling_sigs
                .iter()
                .any(|(c, n)| *c == owner && n == name)
            {
                self.err(format!("the type of `{name}` depends on itself"), site);
                return Some(Err(()));
            }
            let mut env = crate::resolve::TyEnv::new(a.module, &a.generics.names);
            env.this_ty = Some(s);
            self.sigq.filling_sigs.push((owner, name.to_owned()));
            for gp in &sig.generics {
                let ty = match gp.bounds.first() {
                    Some(bound) => {
                        let t = self.resolve_type(bound, &env);
                        if !self.has_type_params(t) && !matches!(self.ty.kind(t), TyKind::Dyn(..)) {
                            t
                        } else {
                            self.infer_found_nothing(&gp.name.name, site)
                        }
                    }
                    None => self.infer_found_nothing(&gp.name.name, site),
                };
                env.locals.push((gp.name.name.clone(), ty));
            }
            let ret = match &sig.ret {
                _ if discard => self.ty.unit,
                Some(t) => self.resolve_type(t, &env),
                None => self.literal_result(m).unwrap_or_else(|| {
                    *pending = Some((name.to_owned(), site));
                    self.ty.error
                }),
            };
            let ty = if m.is_getter {
                ret
            } else {
                let params = sig
                    .params
                    .iter()
                    .map(|p| {
                        let t = self.resolve_type(&p.ty, &env);
                        if p.default.is_some() && !p.rest {
                            self.union_with(&[t], Some(Nothing::Undefined), p.span)
                        } else {
                            t
                        }
                    })
                    .collect();
                self.ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws: self.ty.never,
                    rest: sig.params.last().is_some_and(|p| p.rest),
                })
            };
            self.sigq.filling_sigs.pop();
            return Some(Ok(self.subst(ty, &args)));
        }
        None
    }

    /// The public member read on `s`, with the declaring class's arguments
    /// (which can differ from `s`'s for an inherited method). A getter gives
    /// the property its result type, not its own function type.
    fn conditional_method(&mut self, s: TyId, m: crate::collect::Found) -> Option<TyId> {
        let d = m.def();
        let f = self.fn_info(d);
        if m.is_static() || f.is_private || self.protected_fn(d).is_some() {
            return None;
        }
        let (getter, rest, n, at) = (f.is_getter, f.rest, f.generics.len(), f.name_span);
        let params: Vec<_> = f
            .params
            .iter()
            .map(|p| (p.ty, self.sigq.defaulted_params.contains(&p.span)))
            .collect();
        let this = f.returns_this();
        let ret = match f.ret_source {
            crate::defs::RetSource::Known => f.ret,
            _ => crate::body::returns::ret_of(self, d, at),
        };
        let mut args = m.owner_args();
        if args.len() < n {
            args.extend_from_slice(&self.erased_type_args(d)[args.len()..]);
        }
        let ret = if this { s } else { self.subst(ret, &args) };
        if getter {
            return Some(ret);
        }
        let params = params
            .into_iter()
            .map(|(t, default)| {
                let t = self.subst(t, &args);
                if default {
                    self.union_with(&[t], Some(Nothing::Undefined), at)
                } else {
                    t
                }
            })
            .collect();
        Some(self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: self.ty.never,
            rest,
        }))
    }
}

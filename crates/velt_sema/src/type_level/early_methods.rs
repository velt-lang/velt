//! A conditional type in a field can be resolved before the method table
//! exists. Read the declarations without collecting bodies or changing slots.
use crate::anon::{shape_field, ShapeField};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::resolve::TyEnv;
use velt_syntax::ast;

impl Ctx<'_> {
    pub(super) fn pattern_method(&self, i: DefId, name: &str) -> bool {
        let Some(info) = self.iface(i) else {
            return false;
        };
        if info.methods.iter().any(|m| !m.is_getter && m.name == name) {
            return true;
        }
        if self.bodies_ok {
            return false;
        }
        let mut todo = vec![i];
        let mut seen = vec![];
        while let Some(d) = todo.pop() {
            if seen.contains(&d) {
                continue;
            }
            seen.push(d);
            let Some(info) = self.iface(d) else { continue };
            if info.decl.get().is_some_and(|decl| {
                decl.methods.iter().any(|m| {
                    !m.is_getter
                        && !m.is_setter
                        && self.method_key(info.module, &m.sig.name, false) == name
                })
            }) {
                return true;
            }
            todo.extend(info.parents.iter().map(|b| b.iface));
        }
        false
    }

    pub(super) fn early_interface(&mut self, t: TyId) -> Option<Vec<ShapeField>> {
        let mut fields: Vec<ShapeField> = vec![];
        let mut todo = vec![t];
        let mut seen = vec![];
        while let Some(cur) = todo.pop() {
            let TyKind::Dyn(i, args) = self.ty.kind(cur).clone() else {
                return None;
            };
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            let info = self.iface(i)?;
            let parents = info.parents.clone();
            let own: Vec<_> = info.fields.iter().map(shape_field).collect();
            let module = info.module;
            let mut env = TyEnv::new(module, &info.generics.names);
            env.this_ty = Some(t);
            let decl = info.decl.get()?;
            for mut f in own {
                if !fields.iter().any(|g| g.name == f.name) {
                    f.ty = self.subst(f.ty, &args);
                    fields.push(f);
                }
            }
            for m in &decl.methods {
                let sig = &m.sig;
                let name = self.method_key(module, &sig.name, m.is_setter);
                if m.is_setter || fields.iter().any(|g| g.name == name) {
                    continue;
                }
                if self
                    .sigq
                    .filling_sigs
                    .iter()
                    .any(|(d, n)| *d == i && n == &name)
                {
                    self.err(format!("the type of `{name}` depends on itself"), sig.span);
                    return None;
                }
                self.sigq.filling_sigs.push((i, name.clone()));
                let mut scope = env.clone();
                for gp in &sig.generics {
                    let ty = self.infer_found_nothing(&gp.name.name, sig.span);
                    scope.locals.push((gp.name.name.clone(), ty));
                }
                let ret = sig
                    .ret
                    .as_ref()
                    .map_or(self.ty.unit, |r| self.resolve_type(r, &scope));
                let ty = if m.is_getter {
                    ret
                } else {
                    let params = sig
                        .params
                        .iter()
                        .map(|p| self.resolve_type(&p.ty, &scope))
                        .collect();
                    self.ty.intern(TyKind::FnPtr {
                        params,
                        ret,
                        throws: self.ty.never,
                        rest: sig.params.last().is_some_and(|p| p.rest),
                    })
                };
                self.sigq.filling_sigs.pop();
                fields.push(ShapeField::plain(&name, self.subst(ty, &args)));
            }
            for parent in parents.into_iter().rev() {
                let ps = parent.args.iter().map(|&p| self.subst(p, &args)).collect();
                todo.push(self.ty.intern(TyKind::Dyn(parent.iface, ps)));
            }
        }
        Some(fields)
    }

    pub(super) fn unconstrained_result(&self, t: TyId) -> bool {
        matches!(
            self.ty.kind(t),
            TyKind::Param(super::super::WILDCARD | super::super::UNKNOWN)
        ) || matches!(
            self.dynamic(t),
            Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
        )
    }

    /// Literal returns widen to their base types. Don't inspect expressions
    /// that need a body check or a function local to this method.
    pub(super) fn literal_result(&mut self, m: &ast::Method) -> Option<TyId> {
        let f = &m.decl;
        if f.sig.is_generator || f.body.left_out_of().is_some() {
            return None;
        }
        let mut types = vec![];
        let ends = self.literal_returns(&f.body.stmts, &mut types)?;
        let ty = if types.is_empty() {
            self.ty.unit
        } else {
            let missing = (!ends).then_some(crate::hir::Nothing::Undefined);
            self.union_with(&types, missing, f.sig.span)
        };
        Some(if f.sig.is_async {
            self.ty.promise(ty)
        } else {
            ty
        })
    }

    fn literal_returns(&mut self, stmts: &[ast::Stmt], types: &mut Vec<TyId>) -> Option<bool> {
        use ast::StmtKind as K;
        let mut ends = false;
        for s in stmts {
            ends |= match &s.kind {
                K::Return(Some(e)) => {
                    let lit = crate::type_queries::literal_init(e)?;
                    let ty = match lit.lit {
                        ast::Lit::Int { suffix: None, .. }
                        | ast::Lit::Float { suffix: None, .. } => self.ty.f64,
                        _ => {
                            let v = self.lit_value_of(&lit, e.span)?;
                            self.lit_base(&v)
                        }
                    };
                    if !types.contains(&ty) {
                        types.push(ty);
                    }
                    true
                }
                K::If { then, els, .. } => {
                    let a = self.literal_returns(&then.stmts, types)?;
                    let b = match els.as_deref() {
                        Some(e) => self.literal_returns(std::slice::from_ref(e), types)?,
                        None => false,
                    };
                    a && b
                }
                K::Block(b) => self.literal_returns(&b.stmts, types)?,
                K::Throw(_) => true,
                K::Expr(_) | K::Var(_) | K::Empty | K::Item(_) => false,
                _ => return None,
            };
        }
        Some(ends)
    }
}

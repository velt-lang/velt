//! Setters (`set name(v: T) { ... }`, https://veltlang.com/docs/reference/classes/): `x.name = v` on a value
//! whose type has a setter `name` (and no field of that name) is the call `x.set name(v)` —
//! setters live under their own method-table key ([`member_key`]), so a getter and a setter
//! may share a name. Compound assignment and `++`/`--` read through the getter and write
//! through the setter, one after the other ([`accessor_rmw`](super::accessor_rmw)).

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::Rmw;
use super::method::Resolved;
use crate::body::assign_narrow::cast_type;
use crate::body::FnCx;
use crate::defs::member_key;
use crate::hir::{self, TyId, TyKind};

/// Evaluating `e` twice is the same as once: a variable, `this` or a field path of those.
pub(super) fn side_effect_free(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(x) => side_effect_free(x),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => side_effect_free(object),
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } if more.is_empty() && super::member::literal_key(index).is_some() => {
            side_effect_free(object)
        }
        _ => false,
    }
}

pub(super) fn synth(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

impl FnCx<'_, '_> {
    /// `(object, prop)` of an assignment target `object.prop`, `object["prop"]`, `object[KEY]`
    /// with a symbol key, or `object[k]` with a key of one literal type (`k: "count"`), as the
    /// assignment's target took it (`assign.rs`; parentheses removed).
    fn member_parts<'e>(&mut self, target: &'e ast::Expr) -> Option<(&'e ast::Expr, ast::Ident)> {
        match &target.kind {
            ast::ExprKind::Paren(inner) => self.member_parts(inner),
            ast::ExprKind::Index {
                object,
                index,
                more,
                optional: false,
            } if more.is_empty() => {
                let key = match self.symbol_key_of(index) {
                    Some(name) => Some(name),
                    None => self.single_key(index),
                };
                match key {
                    Some(name) => Some((
                        object,
                        ast::Ident {
                            name,
                            span: index.span,
                        },
                    )),
                    None => super::member::member_view(target),
                }
            }
            _ => super::member::member_view(target),
        }
    }

    /// Does type `t` have a setter `name` (and no field of that name)? Not the throwing one a
    /// getter-only override gets, nor the one a literal's getter-only property gets from
    /// `Object.defineProperty`: TypeScript rejects that write (TS2540).
    pub(crate) fn has_setter(&mut self, t: TyId, name: &str) -> bool {
        if self.field_of(t, name).is_some() {
            return false;
        }
        match self.resolve_method(t, &member_key(name, true)) {
            Some(Resolved::Def { def, .. } | Resolved::Virtual { def, .. }) => {
                !self.cx.getter_only_setters.contains(&def)
            }
            Some(Resolved::Iface { iface, method, .. }) => {
                !(self.cx.defined_setters).contains(&(iface, method.name))
            }
            r => r.is_some(),
        }
    }

    /// The parameter type of setter `name` of type `t` (`None` when it is not known here).
    pub(super) fn setter_param_ty(&mut self, t: TyId, name: &str) -> Option<TyId> {
        if let Some(f) = self.iface_field_of(t, name) {
            return Some(f.ty);
        }
        let (ty, slots) = match self.resolve_method(t, &member_key(name, true))? {
            Resolved::Def { def, slots, .. } | Resolved::Virtual { def, slots, .. } => {
                (self.cx.fn_info(def).params.first()?.ty, slots)
            }
            Resolved::Iface {
                method, iface_args, ..
            } => {
                let slots = iface_args.into_iter().map(Some).collect();
                (method.params.first()?.ty, slots)
            }
            Resolved::Builtin(_) => return None,
        };
        let ty = self.cx.subst_known(ty, &slots);
        (!self.cx.ty.has_error(ty)).then_some(ty)
    }

    /// `obj.prop = arg` through the setter (`obj` is the checked receiver).
    pub(super) fn setter_call(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        arg: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let key = ast::Ident {
            name: member_key(&prop.name, true),
            span: prop.span,
        };
        let args = std::slice::from_ref(arg);
        // Setters modify `this`; say so in terms of the assignment.
        if !self.require_mutable(&obj, "assign to a property of") {
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        // Through an interface, a write of the field of whatever object implements it (a setter
        // an object type fills with its field), for frozen objects (`object_views::check_frozen`)
        // and copies (`crate::object_copies`).
        let iface = match self.cx.ty.kind(obj.ty) {
            TyKind::Dyn(d, _) => Some(*d),
            _ => None,
        };
        if let Some(d) = iface {
            self.cx
                .object_copies
                .writes
                .push(crate::object_copies::Write {
                    ty: None,
                    name: prop.name.clone(),
                    span: prop.span,
                    dynamic: false,
                    checkable: false,
                    view: false,
                    iface: Some(d),
                    holder: None,
                });
        }
        if let Some(f) = self.iface_field_of(obj.ty, &prop.name) {
            return self.iface_setter_call(obj, f, arg, span);
        }
        if let Some(m) = self.iface_method_member_of(obj.ty, &prop.name, prop.span) {
            return self.iface_setter_call(obj, m, arg, span);
        }
        self.abstract_in_ctor(&obj, &prop.name, true, prop.span);
        // On a proxy typed as the class the `set` trap runs, and may throw.
        self.proxy_field_src(obj.ty, true, span);
        let h = self.method_call_on(obj, &key, &[], args, None, span);
        self.note_range_fault(&h);
        self.number_written(h)
    }

    /// The setter call `h`; of `RegExp`'s `lastIndex` with a number, the call of its method for one
    /// instead: the setter takes any value, and `re.lastIndex = 0` alone would make the program
    /// one with an `any`. A setter a subclass overrides is called by its slot, and stays.
    fn number_written(&mut self, mut h: hir::Expr) -> hir::Expr {
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, _),
            args,
        } = &mut h.kind
        else {
            return h;
        };
        let owner = match &self.cx.info[d.0 as usize] {
            crate::defs::DefInfo::Fn(f) if self.cx.modules[f.module].is_std => f.owner,
            _ => None,
        };
        let typed = owner.and_then(|o| self.cx.adt(o)).and_then(|a| {
            let of = a.methods.get(member_key("lastIndex", true).as_str())?;
            let number = a.methods.get(velt_common::std_key!(set_last_index))?;
            (of.def == *d).then_some(number.def)
        });
        let (Some(typed), [_, value]) = (typed, &mut args[..]) else {
            return h;
        };
        let hir::ExprKind::ToDyn { expr: number, .. } = &mut value.kind else {
            return h;
        };
        if number.ty == self.cx.ty.f64 {
            *value = (**number).clone();
            *d = typed;
        }
        h
    }

    /// `target = value` / `target op= value` where `target` names a setter of `obj`'s type.
    /// `as_value`: the assignment's value is used.
    pub(super) fn setter_assign(
        &mut self,
        obj: hir::Expr,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        let (object, prop) = self
            .member_parts(target)
            .expect("ICE: setter target is a member");
        let prop = &prop;
        if self.private_accessor_outside(obj.ty, prop, true) {
            self.check_args_loose(std::slice::from_ref(value));
            return self.error_expr(span);
        }
        let Some(op) = op else {
            let part = self
                .iface_field_of(obj.ty, &prop.name)
                .is_some_and(|f| f.part);
            let e = match as_value {
                true => self.accessor_assign_value(obj, object, prop, value, span),
                false => self.setter_call(obj, prop, value, span),
            };
            if part {
                let cast = cast_type(value).is_some_and(|t| !self.casts_to_one(t));
                let present = !cast
                    && match as_value {
                        true => self.cx.ty.opt_payload(e.ty).is_none(),
                        false => self.narrowed_copy(value),
                    };
                let stored = match &e.kind {
                    hir::ExprKind::Call { args, .. } if !as_value && !cast => args.get(1),
                    _ => None,
                };
                self.part_member_assigned(object, prop, present, stored);
            }
            return e;
        };
        if !self.readable(obj.ty, prop) {
            self.check_args_loose(std::slice::from_ref(value));
            return self.error_expr(span);
        }
        let rmw = match op {
            ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish => {
                Rmw::Logical(op, value)
            }
            _ => Rmw::Compound(op, value),
        };
        self.accessor_rmw(obj, object, prop, rmw, as_value, span)
    }

    /// `target++` / `--target` through the getter and the setter.
    pub(super) fn setter_update(
        &mut self,
        obj: hir::Expr,
        op: ast::UpdateOp,
        prefix: bool,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        let (object, prop) = self
            .member_parts(target)
            .expect("ICE: setter target is a member");
        let prop = &prop;
        if self.private_accessor_outside(obj.ty, prop, true) || !self.readable(obj.ty, prop) {
            return self.error_expr(span);
        }
        let rmw = Rmw::Update(op, prefix);
        self.accessor_rmw(obj, object, prop, rmw, as_value, span)
    }

    /// A read-modify-write of setter `prop` needs a getter. Reports and returns false otherwise.
    fn readable(&mut self, t: TyId, prop: &ast::Ident) -> bool {
        if self.has_getter(t, &prop.name) || self.iface_field_of(t, &prop.name).is_some() {
            return true;
        }
        self.cx.err(
            format!(
                "cannot read `{}`: it has a setter but no getter",
                self.cx.shown_name(&prop.name)
            ),
            prop.span,
        );
        false
    }
}

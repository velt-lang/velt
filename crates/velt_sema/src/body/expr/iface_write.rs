//! `x.f = v` where `x` is an interface value or a bounded generic and `f` a field of the
//! interface: a call of the field's setter slot (`crate::iface_writes`). Compound forms
//! (`x.f += v`, `x.f++`, `x.f ??= v`) read through the getter slot and write through the setter
//! slot, like accessors ([`accessor_rmw`](super::accessor_rmw)).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::defs::{Bound, ParamSig};
use crate::hir::{self, Callee, DefId, ExprKind as H, PassMode, TyId, TyKind};

/// A field of an interface, as a value of type `T extends I` or `I` sees it.
#[derive(Clone)]
pub(crate) struct IfaceField {
    pub iface: DefId,
    pub args: Vec<TyId>,
    /// The field's index in the interface.
    pub index: usize,
    /// Its type with the interface's arguments substituted.
    pub ty: TyId,
    pub readonly: bool,
    /// The receiver is a type parameter (a `ParamMethod` call), else an interface value.
    pub on_param: bool,
    /// A method member written as a property (`crate::iface_method_writes`): `index` is the
    /// method's, `ty` its function type.
    pub method: bool,
    /// A member of an object part of `T & { … }` (`crate::intersection_members`): `iface` is the
    /// part's, which says nothing of the types the value may be.
    pub part: bool,
}

impl FnCx<'_, '_> {
    /// The interface field `name` that values of type `t` read through a getter slot.
    pub(crate) fn iface_field_of(&mut self, t: TyId, name: &str) -> Option<IfaceField> {
        let (bounds, on_param) = match self.cx.ty.kind(t) {
            TyKind::Dyn(d, args) => (
                vec![Bound {
                    iface: *d,
                    args: args.clone(),
                }],
                false,
            ),
            TyKind::Param(n) => (
                self.bounds.get(*n as usize).cloned().unwrap_or_default(),
                true,
            ),
            // `T & { … }`: a member of an object part (`crate::intersection_members`).
            TyKind::Op(..) => {
                let bounds = self.bound_member_tys(t, name);
                let f = self.cx.part_field(t, name, &bounds)?;
                return Some(IfaceField {
                    iface: f.iface,
                    args: f.args,
                    index: f.index,
                    ty: f.ty,
                    readonly: f.readonly,
                    on_param: true,
                    method: false,
                    part: true,
                });
            }
            _ => return None,
        };
        for b in bounds {
            let Some(i) = self.cx.iface(b.iface) else {
                continue;
            };
            let Some(index) = i.fields.iter().position(|f| f.name == name) else {
                continue;
            };
            let (ty, readonly) = (i.fields[index].ty, i.fields[index].readonly);
            let ty = self.cx.subst(ty, &b.args);
            return Some(IfaceField {
                iface: b.iface,
                args: b.args,
                index,
                ty,
                readonly,
                on_param,
                method: false,
                part: false,
            });
        }
        // `A extends Add | Undo`: a member both have.
        self.union_bound_field(t, name)
    }

    /// The types the bounds of the type parameters among intersection `t`'s parts give member
    /// `name` (`P extends { x: string }` in `P & { x?: string }`).
    fn bound_member_tys(&mut self, t: TyId, name: &str) -> Vec<TyId> {
        let mut out = vec![];
        for p in self.object_parts(t) {
            let TyKind::Param(n) = *self.cx.ty.kind(p) else {
                continue;
            };
            for b in self.bounds.get(n as usize).cloned().unwrap_or_default() {
                let field = (self.cx.iface(b.iface))
                    .and_then(|i| i.fields.iter().find(|f| f.name == name).map(|f| f.ty));
                if let Some(ty) = field {
                    out.push(self.cx.subst(ty, &b.args));
                }
            }
        }
        out
    }

    /// The method member `name` that values of type `t` (an interface value) may be assigned
    /// as a property (`crate::iface_method_writes`) at `at`: not a getter, setter or generic
    /// method. Its type is the method's function-type site when it has no `throws` clause.
    pub(crate) fn iface_method_member_of(
        &mut self,
        t: TyId,
        name: &str,
        at: Span,
    ) -> Option<IfaceField> {
        let TyKind::Dyn(d, args) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        let info = self.cx.iface(d)?;
        let j = (info.methods.iter()).position(|m| {
            m.name == name
                && !m.is_getter
                && m.generics.names.is_empty()
                && !m.name.starts_with("set ")
        })?;
        let ty = self.cx.method_site_fn_ty(d, &args, j, (at, self.module))?;
        Some(IfaceField {
            iface: d,
            args,
            index: j,
            ty,
            readonly: false,
            on_param: false,
            method: true,
            part: false,
        })
    }

    /// Is `x.prop` (`x` of type `t`) a field written through an interface? A writable one gives
    /// the interface its setter slots; a `readonly` one is reported (`Some(false)`).
    pub(super) fn iface_write_target(&mut self, t: TyId, prop: &ast::Ident) -> Option<bool> {
        let Some(f) = self.iface_field_of(t, &prop.name) else {
            // A method member written as a property: its implementations get method setters.
            let m = self.iface_method_member_of(t, &prop.name, prop.span)?;
            return Some(self.cx.mark_method_written(m.iface, m.index, prop.span));
        };
        if f.readonly {
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "cannot assign to `{}`: it is a readonly field",
                        self.cx.shown_name(&prop.name)
                    ),
                    prop.span,
                )
                .with_note(format!("`{}` declares it `readonly`", self.cx.display(t))),
            );
            return Some(false);
        }
        self.note_iface_write(&f, prop);
        // Read for adapters (`iface_adapt`) and for values converted to `f.iface`
        // (`Ctx::writes_through_upcasts`).
        self.cx.note_field_written(f.iface, f.index, prop.span);
        Some(self.cx.mark_iface_written(f.iface, prop.span))
    }

    /// A write of field `prop` through interface field or method member `f`: of whatever object
    /// type a value of the interface (or generic code's type argument) is, an object made as one
    /// of the types converted to the interface (`crate::object_copies::Write::iface`).
    fn note_iface_write(&mut self, f: &IfaceField, prop: &ast::Ident) {
        // One of a type parameter's value (`x: T`) is tested at each instance (`frozen_write_check`,
        // which noted it just before).
        let tested = (self.cx.object_copies.writes.last())
            .is_some_and(|w| w.span == prop.span && w.ty.is_none() && !w.dynamic && w.checkable);
        self.cx
            .object_copies
            .writes
            .push(crate::object_copies::Write {
                ty: None,
                name: prop.name.clone(),
                span: prop.span,
                dynamic: false,
                checkable: tested,
                view: false,
                iface: (!f.part).then_some(f.iface),
                holder: None,
            });
    }

    /// A part of interface field `f` (`prop`) is changed and written back through its setter
    /// slot (`iface_nested.rs`), which a `readonly` field has for this only. False: reported.
    pub(super) fn iface_part_target(&mut self, f: &IfaceField, prop: &ast::Ident) -> bool {
        self.note_iface_write(f, prop);
        self.cx.mark_part_written(f.iface, f.index, prop.span)
    }

    /// `recv.prop = arg` through the setter slot of interface field `f`.
    pub(super) fn iface_setter_call(
        &mut self,
        recv: hir::Expr,
        f: IfaceField,
        arg: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let slot = match f.method {
            true => self.cx.method_setter_slot(f.iface, f.index),
            false => self.cx.setter_slot(f.iface, f.index),
        };
        let Some(slot) = slot else {
            self.check_args_loose(std::slice::from_ref(arg));
            return self.error_expr(span);
        };
        let mode = if self.cx.is_copy(f.ty) {
            PassMode::Copy
        } else {
            PassMode::Owned
        };
        let c = Callable {
            what: "the field's setter".into(),
            params: vec![ParamSig {
                name: "v".into(),
                span,
                ty: f.ty,
                mode,
                default: None,
            }],
            ret: self.cx.ty.unit,
            slot_names: vec![],
            bounds: vec![],
            constraints: vec![],
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: false,
            defaults: vec![],
            consts: vec![],
        };
        // A method written as a property stores the value into its function-type site
        // (`throws/fn_flows.rs` `stored_into`): what it throws joins the method's errors.
        let site = match f.method {
            true => self.cx.method_site_span(f.iface, f.index),
            false => None,
        };
        let outer = site.map(|s| self.set_target(Some(s)));
        let ck = self.check_call(&c, vec![], std::slice::from_ref(arg), None, span);
        if let Some(outer) = outer {
            self.set_target(outer);
            if let Some(v) = ck.args.first() {
                self.flow_into(v, site);
            }
        }
        let recv_ty = recv.ty;
        let recv = self.receiver(recv, None, PassMode::BorrowMut, false);
        let mut args = vec![recv];
        args.extend(ck.args);
        // A setter may throw (`set v(x) { throw … }`): the write throws what the slot does.
        self.throw_src(crate::defs::ThrowSrc::Slot {
            iface: f.iface,
            slot,
            args: f.args.clone(),
            span,
        });
        if matches!(self.cx.ty.kind(f.ty), TyKind::Option(..)) {
            // The object may have no room for it: a `TypeError` (`fixed_shape_setter`).
            self.note_cast_fault();
        }
        if f.on_param && !f.method {
            // A generic value may be a typed proxy (`T extends { count: number }`, #4747): the
            // write runs its `set` trap, as a read runs its `get` trap (`iface_field.rs`).
            self.proxy_field_src(recv_ty, true, span);
        }
        if f.part {
            let unit = self.cx.ty.unit;
            self.note_part_access(recv_ty, &f, unit, true, span);
        }
        let callee = if f.on_param {
            Callee::ParamMethod {
                iface: f.iface,
                iface_args: f.args.into(),
                slot,
                method_type_args: vec![].into(),
            }
        } else {
            Callee::Dyn {
                slot,
                method_type_args: vec![].into(),
            }
        };
        let unit = self.cx.ty.unit;
        self.mk(H::Call { callee, args }, unit, span)
    }
}

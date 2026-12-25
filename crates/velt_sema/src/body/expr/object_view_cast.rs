//! `o as T` of an object whose type has accessors (a literal with `get value()`, which is the
//! value of its own interface, `literal_iface.rs`) to an object type `T` that declares only
//! fields (#1510): TypeScript keeps the one object, so reading `T`'s field runs the getter each
//! time and writing it runs the setter. A copy would freeze the getter's value, so in a program
//! with typed proxies (#823), where an object type can hold a view, the cast is the conversion
//! through `any` a view comes from (velt_vir lower/any_view.rs): `AnyTo(T, o as any)`. Its field
//! reads and writes then go to the object's members (the getter, the setter) at that moment.
//! Without proxies the cast stays the error it was.

use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, DefId, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `h as target` for a value `h` of an object literal's own interface with a getter (module
    /// docs) and a fields-only object type `target` each of whose fields that interface has, as
    /// a field or a getter of a comparable type: a view of `h`'s object. `Err(h)` otherwise.
    pub(super) fn object_view_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.is_method_iface(h.ty) || self.cx.class_of(target).is_some() {
            return Err(h);
        }
        let TyKind::Adt(td, targs) = self.cx.ty.kind(target).clone() else {
            return Err(h);
        };
        let TyKind::Dyn(id, iargs) = self.cx.ty.kind(h.ty).clone() else {
            return Err(h);
        };
        // The literal's own interface (`literal_iface.rs`): only that literal makes its values,
        // so no value of it is a `target` already (which `try_coerce` would give back).
        if !self.cx.literal_ifaces.contains(&id) {
            return Err(h);
        }
        if self.record_args(target).is_some()
            || !self.constructs_proxies()
            || !self.may_be_typed_proxy(target)
        {
            return Err(h);
        }
        let Some(adt) = self.cx.adt(td) else {
            return Err(h);
        };
        let wanted: Vec<(String, TyId)> =
            adt.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
        let Some(iface) = self.cx.iface(id) else {
            return Err(h);
        };
        let fields: Vec<(String, TyId)> = iface
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let getters: Vec<(String, TyId)> = (iface.methods.iter())
            .filter(|m| m.is_getter)
            .map(|m| (m.name.clone(), m.ret))
            .collect();
        let setters: Vec<(String, TyId)> = (iface.methods.iter())
            .filter_map(|m| {
                Some((
                    m.name.strip_prefix("set ")?.to_string(),
                    m.params.first()?.ty,
                ))
            })
            .collect();
        if getters.is_empty() && setters.is_empty() || wanted.is_empty() {
            return Err(h);
        }
        // Its members' types and the type's fields: the same, or converted at each read.
        let mut same = true;
        for (name, ft) in wanted {
            let ft = self.cx.subst(ft, &targs);
            let mut members = fields.iter().chain(&getters).chain(&setters);
            let Some((_, ht)) = members.find(|(n, _)| *n == name) else {
                // One the object lacks reads as `undefined`.
                if self.cx.ty.opt_payload(ft).is_some() {
                    continue;
                }
                return Err(h);
            };
            let ht = self.cx.subst(*ht, &iargs);
            if !self.view_member_comparable(ht, ft, span) {
                return Err(h);
            }
            same &= ht == ft || self.cx.is_copy(ht) && self.cx.is_copy(ft);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let orig = h.clone();
        self.note_literal_view(&h, id, target, same);
        let Ok(a) = self.try_coerce(h, any) else {
            return Err(orig);
        };
        let outer = std::mem::replace(&mut self.literal_view, true);
        let view = self.coerce_dynamic(a, target, true);
        self.literal_view = outer;
        view.map_err(|_| orig)
    }

    /// `h`, a value of the literal's own interface `iface`, is a view at `target`: lowering is told
    /// (`Views::literal_views`). `same`: its members are of the types `target`'s fields have, so
    /// that no object read from it needs a view as well.
    fn note_literal_view(&mut self, h: &hir::Expr, iface: DefId, target: TyId, same: bool) {
        let known = same && !self.cx.has_type_params(target);
        let views = &mut self.cx.object_impls.views;
        views.literal_casts.push(h.span);
        views.literal_views.push((iface, known.then_some(target)));
    }

    /// `h` as the object type `exp`, where it is an object literal with accessors held by its own
    /// type (`this` in its getter, passed on): the view the literal is. `Err(h)` for any other.
    pub(super) fn literal_as_data(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.own_literal_iface(h.ty) || self.cx.ty.has_error(h.ty) {
            return Err(h);
        }
        let span = h.span;
        self.object_view_cast(h, exp, span)
    }

    /// Does a value of `a` convert to `b`, or one of `b` to `a` (a member and the field it is
    /// seen as)?
    pub(super) fn view_member_comparable(&mut self, a: TyId, b: TyId, span: Span) -> bool {
        if a == b {
            return true;
        }
        let probe = |lw: &mut Self, from: TyId, to: TyId| {
            let mut d = lw.error_expr(span);
            d.ty = from;
            lw.try_coerce(d, to).is_ok()
        };
        // A literal type compares as its base (`[BRAND]: true as const` and `[BRAND]: true`).
        let (a, b) = (self.cx.widened(a), self.cx.widened(b));
        probe(self, a, b) || probe(self, b, a)
    }
}

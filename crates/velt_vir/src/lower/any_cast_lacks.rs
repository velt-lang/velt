//! A cast in generic code checked at run time (velt_sema `generic_dynamic.rs`
//! `generic_assertion`, #1304) whose value, at an instantiation, is of an object type that lacks
//! a member of the target: `main as TMain & TSub` with `TMain` a `Factory` and `TSub` a
//! `{ Item: Factory }` (#4947). TypeScript doesn't check the cast, and Node goes on with the
//! member `undefined`; Velt's object types have fixed layouts, so the target is built from the
//! value's members (any_object_fill.rs):
//! - only optional members lacking: they are absent, as in Node. The members are read through
//!   the value's own type (its glue), known at the instantiation, so this holds in every
//!   program, whether or not it reads members of an `any` (`Program::dyn_members`) elsewhere;
//! - a required member lacking: the conversion could only stop the program with a `TypeError`
//!   that no `catch` sees, so it is an error where the cast is written, labelled with the call
//!   that made the instantiation. So is an optional one where no object can be built (a
//!   function with properties, or a target the fill doesn't build) and the program has no
//!   member slots for the run-time conversion.
//!
//! Only where the value's members are known: a plain object type (a struct or object literal
//! type) or a class, whose objects may be of a subclass: a member some subclass has is left to
//! the run-time check, and the fill reads a subclass's members through its class id. An
//! interface's object may be of any implementing type, so its casts stay checked at run time,
//! as every cast in a program with proxies (where a value may be a view of an object with more
//! members).
//!
//! This is found while lowering an instantiation, so `velt check`, which stops before lowering,
//! doesn't report it; `velt build` and `velt run` do.

use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, DefId, TyId, TyKind, TyOp};

use super::FnLower;
use crate::vir::{Operand, Place, Rvalue};

/// What a cast at an instantiation does (module docs).
pub(super) enum CastLack {
    /// Checked and converted at run time, as any cast.
    Runtime,
    /// Built from the members of the value, of this type.
    Fill(TyId),
    /// An error: the member the value's type lacks.
    Refuse(String),
}

impl FnLower<'_, '_> {
    /// `AnyTo(a)` to `ty` (written `written` in the function's own types): how the cast is made
    /// (module docs). An error is reported here.
    pub(super) fn cast_lack(&mut self, a: &hir::Expr, written: TyId, ty: TyId) -> CastLack {
        let lack = self.cast_lack_of(a, written, ty);
        if let CastLack::Refuse(missing) = &lack {
            let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
                return CastLack::Runtime;
            };
            let from = self.sub(expr.ty);
            let missing = missing.clone();
            self.report_cast_lack(from, &missing, a.span);
        }
        lack
    }

    fn cast_lack_of(&mut self, a: &hir::Expr, written: TyId, ty: TyId) -> CastLack {
        let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
            return CastLack::Runtime;
        };
        if !(self.cx.mentions_params(written) || self.cx.mentions_params(expr.ty))
            || self.cx.boxing.proxies_anywhere
        {
            return CastLack::Runtime;
        }
        let from = self.sub(expr.ty);
        let (Some((fd, _)), Some((td, _))) = (self.plain_adt(from), self.plain_adt(ty)) else {
            return CastLack::Runtime;
        };
        if fd == td {
            return self.class_cast_lack(fd, written);
        }
        let (f, t) = (self.cx.adt_def(fd), self.cx.adt_def(td));
        let plain = |a: &hir::AdtDef| matches!(a.kind, hir::AdtKind::Anon | hir::AdtKind::Struct);
        let class = f.kind == hir::AdtKind::Class && !f.c_type;
        if !plain(t) || !(plain(f) || class) {
            return CastLack::Runtime;
        }
        // The target's members (not the hidden `#call` / `#new` ones, which a function's own
        // conversion checks) the value's type lacks, and whether each is optional.
        let missing: Vec<(String, bool)> = (t.fields.iter())
            .filter(|m| !m.name.starts_with('#'))
            .filter(|m| !f.fields.iter().any(|g| g.name == m.name))
            .map(|m| (m.name.clone(), m.optional || m.cell))
            .collect();
        if missing.is_empty() {
            return CastLack::Runtime;
        }
        let sub_has = |lw: &mut Self, name: &str| class && lw.subclass_has(fd, name);
        if let Some((name, _)) = (missing.iter()).find(|(n, opt)| !opt && !sub_has(self, n)) {
            return CastLack::Refuse(name.clone());
        }
        if missing.iter().any(|(_, opt)| !opt) {
            // A required member only a subclass has: the run-time check.
            return CastLack::Runtime;
        }
        let function = self.cx.is_function_object(from) || self.cx.is_function_object(ty);
        if !function && self.object_fills(ty, true) {
            return CastLack::Fill(from);
        }
        if self.cx.hir.dyn_members.is_some() && !self.cx.is_function_object(from) {
            return CastLack::Runtime;
        }
        CastLack::Refuse(missing[0].0.clone())
    }

    /// A cast to `A & B` whose instantiation is the class `d` itself: an intersection with a class
    /// is that class (`new C() as C & { m: number }`), so the other parts' members are not in
    /// the target. A required one that neither `d` nor any class extending it has can only be
    /// `undefined` where the program reads it as present: refused (module docs).
    fn class_cast_lack(&mut self, d: DefId, written: TyId) -> CastLack {
        let TyKind::Op(TyOp::Intersect, parts) = self.cx.kind(written) else {
            return CastLack::Runtime;
        };
        let c = self.cx.adt_def(d);
        if c.kind != hir::AdtKind::Class || c.c_type {
            return CastLack::Runtime;
        }
        let own: Vec<String> = c.fields.iter().map(|m| m.name.clone()).collect();
        for part in parts {
            let pt = self.sub(part);
            let Some((pd, _)) = self.plain_adt(pt).filter(|(pd, _)| *pd != d) else {
                continue;
            };
            let p = self.cx.adt_def(pd);
            if !matches!(p.kind, hir::AdtKind::Anon | hir::AdtKind::Struct) {
                continue;
            }
            let required: Vec<String> = (p.fields.iter())
                .filter(|m| !m.name.starts_with('#') && !(m.optional || m.cell))
                .filter(|m| !own.contains(&m.name))
                .map(|m| m.name.clone())
                .collect();
            for name in required {
                if !self.subclass_has(d, &name) {
                    return CastLack::Refuse(name);
                }
            }
        }
        CastLack::Runtime
    }

    /// Does a class extending the class `d` have a member `name`?
    fn subclass_has(&mut self, d: DefId, name: &str) -> bool {
        (0..self.cx.hir.defs.len()).any(|i| {
            let s = DefId(i as u32);
            s != d
                && matches!(self.cx.hir.def(s), hir::Def::Adt(a) if a.kind == hir::AdtKind::Class
                    && a.fields.iter().any(|m| m.name == name))
                && self.cx.extends(s, d)
        })
    }

    /// The error for a cast of a value of type `from` to a type with the member `missing`, at
    /// `span`, labelled with the call that made the instantiation.
    fn report_cast_lack(&mut self, from: TyId, missing: &str, span: Span) {
        let fname = self.any_target_name(from);
        let mut d = Diagnostic::error(
            format!("cannot cast a value of type `{fname}` to a type with a member `{missing}`, which `{fname}` doesn't have"),
            span,
        );
        let site = self.cx.inst_site;
        if site != Span::DUMMY && site != span {
            d = d.with_label(site, format!("the value is a `{fname}` at this call"));
            // Made in another generic function's instance: the call that made that one.
            let outer = self.cx.outer_site;
            if outer != Span::DUMMY && outer != site {
                d = d.with_label(outer, "in the instance this call made");
            }
        }
        let d = d.with_note("in this generic function the cast is checked when the program runs; at this instantiation the value's type lacks the member, so the check could only fail (TypeScript doesn't check a cast, and leaves the member `undefined`)");
        let seen = (self.cx.instance_errors.iter()).any(|o| {
            o.message == d.message
                && o.labels.first().map(|l| l.span) == d.labels.first().map(|l| l.span)
        });
        if !seen {
            self.cx.instance_errors.push(d);
        }
    }

    /// `AnyTo(a)` to `ty` where `a` boxes a value of type `src` ([`CastLack::Fill`]): the target
    /// built from the value's members.
    pub(super) fn any_to_filled(&mut self, a: &hir::Expr, src: TyId, ty: TyId) -> Operand {
        let from = self.sub(a.ty);
        let v = self.consume(a);
        let vt = self.cx.ty(ty);
        if self.dead() {
            return self.zero_value(vt);
        }
        let fvt = self.cx.ty(from);
        let p = Place::local(self.copy_to_temp(v, fvt));
        let out = Place::local(self.temp(vt));
        let done = self.new_block();
        self.any_object_fill(&p, (from, Some(src)), ty, &out, done);
        // Not an object (a value of `src` always is one): converted at run time, as before.
        let r = self.any_unbox(&p, from, ty);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        self.own_value(Operand::Copy(out), ty)
    }
}

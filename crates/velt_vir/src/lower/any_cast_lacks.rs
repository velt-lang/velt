//! A cast in generic code checked at run time (velt_sema `generic_dynamic.rs`
//! `generic_assertion`, #1304) whose value, at an instantiation, is of an object type that lacks
//! a member of the target: `main as TMain & TSub` with `TMain` a `Factory` and `TSub` a
//! `{ Item: Factory }` (#4947). TypeScript doesn't check the cast, and Node goes on with the
//! member `undefined`; Velt's object types have fixed layouts, so the target is built from the
//! value's members (any_object_fill.rs):
//! - a plain object (a struct or object literal type) lacking only optional members: they are
//!   absent, as in Node. The members are read through the value's own type (its glue), known
//!   at the instantiation, so this holds in every program, whether or not it reads members of
//!   an `any` (`Program::dyn_members`) elsewhere;
//! - a required member lacking: the conversion could only stop the program with a `TypeError`
//!   that no `catch` sees, so it is an error where the cast is written, labelled with the call
//!   that made the instantiation (and, for an instance made in another generic function's
//!   instance, the call that made that one). So is an optional one where no object can be
//!   built (a function with properties, or a target the fill doesn't build) and the program
//!   has no member slots for the run-time conversion.
//!
//! A class's object is refused only for a required member that no field, getter or method of
//! the class, of a class it extends or of a class extending it has (its object may be of a
//! subclass). Lacking only optional members, it is built from its fields as a plain object is,
//! unless one of the target's members is a getter or method of such a class: that one is
//! converted at run time as before, which reads a getter's value where the program has member
//! slots. `C & { m: number }` at an instantiation with `C` a class is `C` itself, so
//! there the other parts of the written intersection are what is checked. An interface's
//! object may be of any implementing type, so its casts stay checked at run time, as every cast
//! in a program with proxies (where a value may be a view of an object with more members).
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
        if class {
            let names: Vec<String> = (t.fields.iter())
                .filter(|m| !m.name.starts_with('#'))
                .map(|m| m.name.clone())
                .collect();
            // A class's getters and methods are members too, and its object may be of a
            // subclass: only a required member none of them has is refused.
            for (name, optional) in &missing {
                if !optional && !self.class_has(fd, name, true) {
                    return CastLack::Refuse(name.clone());
                }
            }
            // Only optional members lacking, and none of the target's a getter or method: built
            // from the fields (the glue reads a subclass's own through its class id). Else
            // converted at run time, which reads a getter's value where the program has member
            // slots.
            let accessor = names.iter().any(|n| self.class_has(fd, n, false));
            if missing.iter().all(|(_, optional)| *optional)
                && !accessor
                && self.object_fills(ty, true)
            {
                return CastLack::Fill(from);
            }
            return CastLack::Runtime;
        }
        if let Some((name, _)) = missing.iter().find(|(_, optional)| !optional) {
            return CastLack::Refuse(name.clone());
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
    /// the target. A required one that `d` doesn't have (`class_has`) can only be `undefined`
    /// where the program reads it as present: refused (module docs).
    fn class_cast_lack(&mut self, d: DefId, written: TyId) -> CastLack {
        let TyKind::Op(TyOp::Intersect, parts) = self.cx.kind(written) else {
            return CastLack::Runtime;
        };
        let c = self.cx.adt_def(d);
        if c.kind != hir::AdtKind::Class || c.c_type {
            return CastLack::Runtime;
        }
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
                .map(|m| m.name.clone())
                .collect();
            for name in required {
                if !self.class_has(d, &name, true) {
                    return CastLack::Refuse(name);
                }
            }
        }
        CastLack::Runtime
    }

    /// Can an object of the class `d` have a member `name`: a field (when `fields`), getter or
    /// method of `d`, of a class it extends, or of a class extending it (whose object `d`'s may
    /// be)?
    fn class_has(&mut self, d: DefId, name: &str, fields: bool) -> bool {
        let related = |lw: &Self, s: DefId| s == d || lw.cx.extends(s, d) || lw.cx.extends(d, s);
        for i in 0..self.cx.hir.defs.len() {
            let s = DefId(i as u32);
            match self.cx.hir.def(s) {
                hir::Def::Adt(a) if a.kind == hir::AdtKind::Class => {
                    if fields && a.fields.iter().any(|m| m.name == name) && related(self, s) {
                        return true;
                    }
                }
                // A getter or method: `Class.name`, its `this` the class.
                hir::Def::Fn(f) => {
                    let short = f.name.rsplit('.').next().unwrap_or_default();
                    let short = short.trim_start_matches("get ").trim_start_matches("set ");
                    if short != name {
                        continue;
                    }
                    let Some(t) = f.self_ty else {
                        continue;
                    };
                    if let TyKind::Adt(owner, _) = self.cx.kind(t) {
                        if related(self, owner) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
        false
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

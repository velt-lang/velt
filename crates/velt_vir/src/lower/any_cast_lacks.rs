//! A cast in generic code checked at run time (velt_sema `generic_dynamic.rs`
//! `generic_assertion`, #1304) whose value, at an instantiation, is of an object type that lacks
//! a member of the target: `main as TMain & TSub` with `TMain` a `Factory` and `TSub` a
//! `{ Item: Factory }` (#4947). TypeScript doesn't check the cast, and Node goes on with the
//! same object, the member `undefined`. Velt's object types have fixed layouts, so the run-time
//! conversion builds a new object of the target type from the value's members
//! (any_object_fill.rs), which needs member slots in the program's `any` tables. At the
//! instantiation the value's type is known, so:
//! - a plain object (a struct or object literal type) or a class's object lacking only optional
//!   members, in a program with member slots (one that reads a member of an `any`:
//!   `Program::dyn_members`), is converted at run time as before: the slots list every type's
//!   fields, getters and methods, and the conversion builds the target from them;
//! - without member slots, where that conversion could only stop the program, it is built from
//!   its members through its own type's glue, and a getter of its class by calling it (through
//!   the object's vtable where a class overrides it): the members it lacks are absent, as in
//!   Node. The new object is a copy, where Node has one object, so the copy is made only where
//!   the program can't tell: it writes no field of either type anywhere (an assignment, or a
//!   write through `any`), and compares objects of neither type by identity (`===`, a `Map` or
//!   `Set` key, a weak key, or `any` values). Otherwise such a cast is an error
//!   ([`super::Cx::instance_diagnostics`]);
//! - a required member lacking: the conversion could only stop the program with a `TypeError`
//!   that no `catch` sees, so it is an error where the cast is written, labelled with the call
//!   that made the instantiation (and, for an instance made in another generic function's
//!   instance, the call that made that one). So is an optional one where no object can be
//!   built (a function with properties, or a target the fill doesn't build) and the program
//!   has no member slots for the run-time conversion.
//!
//! A class's object is refused only for a required member that no field, getter or method of
//! the class, of a class it extends or of a class extending it has (its object may be of a
//! subclass). `C & { m: number }` at an instantiation with `C` a class is `C` itself: that cast
//! passes at run time, and only a read of `m` fails, so it is left to run time. A class member
//! of the target's that is a method, or a generic, throwing or async getter, leaves the cast to
//! run time too. An interface's object may be of any implementing type, so its casts stay
//! checked at run time, as every cast in a program with proxies (where a value may be a view of
//! an object with more members).
//!
//! A member the value's type lacks whose name the program adds to objects with
//! `Object.defineProperty` (`Program::added_keys`, #2554) may be there as such a property: in a
//! program with member slots it counts as optional, and the run-time conversion reads it from
//! std's table (any_added_props.rs).
//!
//! This is found while lowering an instantiation, so `velt check`, which stops before lowering,
//! doesn't report it; `velt build` and `velt run` do.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::glue::Glue;
use super::{Cx, FnLower, Work};
use crate::vir::{FuncId, Operand, Place, Rvalue};

/// What lowering learns about instantiations for the errors only they show (module docs).
#[derive(Default)]
pub(super) struct InstanceFacts {
    /// The `fn_sites` entry of the function being built: the user code that first requested it
    /// (a generic function's instance: the call that made it), or `DUMMY`.
    pub(super) site: Span,
    /// Per function, the `site` of the function that first requested it: for an instance
    /// requested in another instance, the call that made that one.
    pub(super) outer_sites: FxHashMap<FuncId, Span>,
    /// The `outer_sites` entry of the function being built, or `DUMMY`.
    pub(super) outer: Span,
    /// The casts built by copy ([`CastLack::Fill`]).
    filled: Vec<Filled>,
    /// The object types whose fields the program assigns.
    written: FxHashSet<TyId>,
    /// The object types whose values the program compares by identity (`===`, a `Map` or `Set`
    /// key, a weak key: boxing `note_identity`, glue/eq.rs `identity_hash`).
    pub(in crate::lower) compared: FxHashSet<TyId>,
}

/// A cast built by copy: its value's and its target's types and names, and its error (the
/// message set by what makes the copy observable), labelled with the instantiation.
struct Filled {
    from: (TyId, String),
    to: (TyId, String),
    error: Diagnostic,
}

impl InstanceFacts {
    /// Building the function `fid`, first requested at `site`: the sites before, for `leave`.
    pub(super) fn enter(&mut self, fid: FuncId, site: Span) -> (Span, Span) {
        let outer = self.outer_sites.get(&fid).copied().unwrap_or_default();
        let before = (self.site, self.outer);
        (self.site, self.outer) = (site, outer);
        before
    }

    pub(super) fn leave(&mut self, (site, outer): (Span, Span)) {
        (self.site, self.outer) = (site, outer);
    }
}

impl Cx<'_> {
    /// The errors only instantiations show: `instance_errors`, and the casts built by copy where
    /// the program could tell the copy from the value (module docs).
    pub(super) fn instance_diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = self.instance_errors.clone();
        for f in &self.inst.filled {
            let Some(why) = self.copy_observed(f) else {
                continue;
            };
            let mut d = f.error.clone();
            d.message = format!(
                "cannot cast a value of type `{}` to `{}` here: the cast makes a copy, and {why}",
                f.from.1, f.to.1
            );
            if !same_error(&out, &d) {
                out.push(d);
            }
        }
        out
    }

    /// How the program could tell the copy `f` makes from its value, if it can: a write to an
    /// object of either type, by a field assignment or through `any` (that type's write glue),
    /// or a comparison of either type's objects by identity, also through `any`.
    fn copy_observed(&self, f: &Filled) -> Option<String> {
        let glue = [Glue::AnySet, Glue::AnyTrySet, Glue::AnyDelete];
        for (t, name) in [&f.to, &f.from] {
            let written = self.inst.written.contains(t)
                || (glue.iter()).any(|g| self.work_map.get(&Work::Glue(*g, *t)).is_some());
            if written {
                return Some(format!(
                    "this program writes to objects of type `{name}`, which the other wouldn't see"
                ));
            }
        }
        for (t, name) in [&f.to, &f.from] {
            if self.inst.compared.contains(t) {
                return Some(format!("this program compares objects of type `{name}` by identity, where the copy is another object"));
            }
        }
        self.facts.any_identity.get().then(|| {
            "this program compares values held as `any` by identity, where the copy is another object".to_string()
        })
    }
}

/// Is `d` in `out` already: the same message at the same place?
pub(super) fn same_error(out: &[Diagnostic], d: &Diagnostic) -> bool {
    let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
    out.iter().any(|o| o.message == d.message && at(o) == at(d))
}

/// A getter the fill calls: its definition, and the vtable slot a call dispatches through when a
/// class overrides it (`plain_getter`).
pub(super) type Getter = (DefId, Option<u32>);

/// What a cast at an instantiation does (module docs).
pub(super) enum CastLack {
    /// Checked and converted at run time, as any cast.
    Runtime,
    /// Built from the members of the value, of this type; the target's members that are getters
    /// of its class are read by calling them.
    Fill(TyId, Vec<(String, Getter)>),
    /// An error: the member the value's type lacks.
    Refuse(String),
}

impl FnLower<'_, '_> {
    /// `AnyTo(a)` to `ty` (written `written` in the function's own types): how the cast is made
    /// (module docs). An error is reported here.
    pub(super) fn cast_lack(&mut self, a: &hir::Expr, written: TyId, ty: TyId) -> CastLack {
        let lack = self.cast_lack_of(a, written, ty);
        let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
            return CastLack::Runtime;
        };
        let from = self.sub(expr.ty);
        match &lack {
            CastLack::Refuse(missing) => {
                let missing = missing.clone();
                self.report_cast_lack(from, &missing, a.span);
            }
            CastLack::Fill(..) => self.note_fill(from, ty, a.span),
            CastLack::Runtime => {}
        }
        lack
    }

    /// Fields of an object of type `ty` are assigned.
    pub(super) fn note_fields_written(&mut self, ty: TyId) {
        self.cx.inst.written.insert(ty);
    }

    /// An assignment to `place`: a field of an object type is written, which a cast that copies
    /// into that type can't allow (module docs).
    pub(super) fn note_object_write(&mut self, place: &hir::Expr) {
        if let hir::ExprKind::Field { base, .. } = &place.kind {
            let t = self.sub(base.ty);
            self.cx.inst.written.insert(t);
            // A part of a tuple or an object the value assigned may replace, of a type with type
            // parameters (velt_sema `replaced_holders`): this instance's is counted too.
            if t != base.ty && self.cx.hir.counted_objects().contains(&base.ty) {
                self.cx.note_tuple_copy(t);
                self.cx.note_share(t);
            }
        }
    }

    fn cast_lack_of(&mut self, a: &hir::Expr, written: TyId, ty: TyId) -> CastLack {
        let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
            return CastLack::Runtime;
        };
        if !(self.cx.mentions_params(written) || self.cx.mentions_params(expr.ty))
            || self.cx.boxing.proxies_anywhere.get()
        {
            return CastLack::Runtime;
        }
        if self.cx.view_site(a.span) && self.cx.proxiable(ty) {
            // The cast makes a view of the object (any_view.rs): one object, as in Node.
            return CastLack::Runtime;
        }
        let from = self.sub(expr.ty);
        let (Some((fd, _)), Some((td, _))) = (self.plain_adt(from), self.plain_adt(ty)) else {
            return CastLack::Runtime;
        };
        if fd == td {
            // A class's own type: an intersection with a class is that class at an
            // instantiation, and its run-time check passes (module docs).
            return CastLack::Runtime;
        }
        let (f, t) = (self.cx.adt_def(fd), self.cx.adt_def(td));
        let plain = |a: &hir::AdtDef| matches!(a.kind, hir::AdtKind::Anon | hir::AdtKind::Struct);
        let class = f.kind == hir::AdtKind::Class && !f.c_type;
        if !plain(t) || !(plain(f) || class) {
            return CastLack::Runtime;
        }
        // The target's members (not the hidden `#call` / `#new` ones, which a function's own
        // conversion checks) the value's type lacks, and whether each is optional.
        // A key the program adds with `Object.defineProperty` may be there, as an optional
        // member may: the run-time conversion, through the member slots, reads it from std's
        // table of added properties (any_added_props.rs).
        let added = |n: &String| {
            self.cx.hir.dyn_members().is_some() && self.cx.hir.added_keys().sorted_has(n)
        };
        let missing: Vec<(String, bool)> = (t.fields.iter())
            .filter(|m| !m.name.starts_with('#'))
            .filter(|m| !f.fields.iter().any(|g| g.name == m.name))
            .map(|m| (m.name.clone(), m.optional || m.cell || added(&m.name)))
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
            if self.cx.hir.dyn_members().is_some() {
                // The run-time conversion has the member slots, getters' too (module docs).
                return CastLack::Runtime;
            }
            // Only optional members lacking, and none of the target's a getter or method: built
            // from the fields (the glue reads a subclass's own through its class id) and the
            // getters, called. A method, or a getter some class overrides, setter-only, generic or
            // throwing, is left to the run-time conversion, which reads it where the program has
            // member slots.
            let mut getters = vec![];
            for n in &names {
                if !self.class_has(fd, n, false) {
                    continue;
                }
                match self.plain_getter(fd, n) {
                    Some(g) => getters.push((n.clone(), g)),
                    None => return CastLack::Runtime,
                }
            }
            if missing.iter().all(|(_, optional)| *optional) && self.object_fills(ty, true) {
                return CastLack::Fill(from, getters);
            }
            return CastLack::Runtime;
        }
        if let Some((name, _)) = missing.iter().find(|(_, optional)| !optional) {
            return CastLack::Refuse(name.clone());
        }
        if self.cx.hir.dyn_members().is_some() && !self.cx.is_function_object(from) {
            // The run-time conversion has the member slots it builds the target from.
            return CastLack::Runtime;
        }
        let function = self.cx.is_function_object(from) || self.cx.is_function_object(ty);
        if !function && self.object_fills(ty, true) {
            return CastLack::Fill(from, vec![]);
        }
        CastLack::Refuse(missing[0].0.clone())
    }

    /// Can an object of the class `d` have a member `name`: a field (when `fields`), getter or
    /// method of `d`, of a class it extends, or of a class extending it (whose object `d`'s may
    /// be)?
    fn class_has(&mut self, d: DefId, name: &str, fields: bool) -> bool {
        let related = |lw: &Self, s: DefId| s == d || lw.cx.extends(s, d) || lw.cx.extends(d, s);
        let o = crate::lower::record::never_kept("a class with a member of a name");
        for i in 0..self.cx.hir.all_defs(o).len() {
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

    /// The getter `name` of the class `d`, its own or a base class's, when the fill can call it:
    /// the class isn't generic or proxiable, no getter of the name in its family throws or is
    /// async, and no method has the name (a setter of it is no obstacle). With the vtable slot
    /// when a class overrides it, which a call dispatches through.
    fn plain_getter(&mut self, d: DefId, name: &str) -> Option<(DefId, Option<u32>)> {
        let c = self.cx.adt_def(d);
        let set = c.accessors.iter().find(|a| a.name == name && a.get)?.set;
        if c.generics != 0 {
            return None;
        }
        let vtable = c.vtable.clone();
        let cls = self.cx.intern(TyKind::Adt(d, vec![]));
        if self.cx.proxiable(cls) {
            return None;
        }
        let mut chain = vec![];
        let o = crate::lower::record::never_kept("the getters of a name");
        for i in 0..self.cx.hir.all_defs(o).len() {
            let s = DefId(i as u32);
            let hir::Def::Fn(f) = self.cx.hir.def(s) else {
                continue;
            };
            let short = f.name.rsplit('.').next().unwrap_or_default();
            if short.trim_start_matches("get ").trim_start_matches("set ") != name {
                continue;
            }
            let (Some(t), params) = (f.self_ty, f.params.len()) else {
                continue;
            };
            let TyKind::Adt(owner, _) = self.cx.kind(t) else {
                continue;
            };
            let base = owner == d || self.cx.extends(d, owner);
            if !base && !self.cx.extends(owner, d) {
                continue;
            }
            if set && params == 2 {
                continue;
            }
            let f = self.cx.fn_def(s);
            if params != 1 || f.is_async || f.is_generator || self.cx.fn_throws(s, &[]).is_some() {
                return None;
            }
            if base {
                chain.push(s);
            }
        }
        if let Some(slot) = vtable.iter().position(|m| chain.contains(m)) {
            return Some((vtable[slot], Some(slot as u32)));
        }
        match chain[..] {
            [def] => Some((def, None)),
            _ => None,
        }
    }

    /// The error for a cast of a value of type `from` to a type with the member `missing`, at
    /// `span`, labelled with the call that made the instantiation.
    fn report_cast_lack(&mut self, from: TyId, missing: &str, span: Span) {
        let fname = self.any_target_name(from);
        let d = Diagnostic::error(
            format!("cannot cast a value of type `{fname}` to a type with a member `{missing}`, which `{fname}` doesn't have"),
            span,
        );
        let d = self.at_instance(d, &fname, span)
            .with_note("in this generic function the cast is checked when the program runs; at this instantiation the value's type lacks the member, so the check could only fail (TypeScript doesn't check a cast, and leaves the member `undefined`)");
        if !same_error(&self.cx.instance_errors, &d) {
            self.cx.instance_errors.push(d);
        }
    }

    /// A cast at `span` of a value of type `from` built by copy into an object of type `ty`
    /// ([`CastLack::Fill`]): an error if the program can tell the copy from the value
    /// ([`Cx::instance_diagnostics`] sets its message).
    fn note_fill(&mut self, from: TyId, ty: TyId, span: Span) {
        let (fname, tname) = (self.any_target_name(from), self.any_target_name(ty));
        let error = Diagnostic::error(String::new(), span);
        let error = self.at_instance(error, &fname, span)
            .with_note("at this instantiation the cast makes a new object from the value's members (an object type has a fixed layout), where in TypeScript the two are one object; cast to a type the value has, or copy it explicitly (`{ ...v }`) and use the copy");
        let (from, to) = ((from, fname), (ty, tname));
        self.cx.inst.filled.push(Filled { from, to, error });
    }

    /// `d`, at `span` in a generic function, labelled with the call that made the instantiation
    /// (the value a `fname` there), and for an instance made in another generic function's
    /// instance, with the call that made that one.
    pub(super) fn at_instance(&self, mut d: Diagnostic, fname: &str, span: Span) -> Diagnostic {
        let site = self.cx.inst.site;
        if site != Span::DUMMY && site != span {
            d = d.with_label(site, format!("the value is a `{fname}` at this call"));
            let outer = self.cx.inst.outer;
            if outer != Span::DUMMY && outer != site {
                d = d.with_label(outer, "in the instance this call made");
            }
        }
        d
    }

    /// `AnyTo(a)` to `ty` where `a` boxes a value of type `src` ([`CastLack::Fill`]): the target
    /// built from the value's members.
    pub(super) fn any_to_filled(
        &mut self,
        a: &hir::Expr,
        (src, getters): (TyId, &[(String, Getter)]),
        ty: TyId,
    ) -> Operand {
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
        self.any_object_fill(&p, (from, Some((src, getters))), ty, &out, done);
        // Not an object (a value of `src` always is one): converted at run time, as before.
        let r = self.any_unbox(&p, from, ty);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        self.own_value(Operand::Copy(out), ty)
    }
}

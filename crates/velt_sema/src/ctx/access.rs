//! Diagnostics, the definition tables' accessors and their freezing, of the checking context
//! (moved out of `ctx/mod.rs`, unchanged).

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::{AdtInfo, DefInfo, EnumInfo, FnInfo, GlobalInfo, IfaceInfo};
use crate::hir::{DefId, TyId};

impl<'m> Ctx<'m> {
    pub fn error(&mut self, d: Diagnostic) {
        if !d.labels.first().is_some_and(|l| self.is_taken(l.span)) {
            self.diags.push(d);
        }
    }

    /// Does a nested declaration use a variable from around it at `at`? That is reported
    /// (`crate::taken_names`), and what follows from it says no more.
    pub(crate) fn is_taken(&self, at: Span) -> bool {
        !self.taken_names.is_empty() && self.taken_names.contains(&at)
    }

    pub fn err(&mut self, msg: impl Into<String>, span: Span) {
        self.error(Diagnostic::error(msg, span));
    }

    /// `msg` for a name `name` that nothing declares: with a note naming the import when it is
    /// one of the SIMD types, which are not global (`velt/simd`).
    pub fn not_found(&mut self, msg: String, name: &str, span: Span) {
        if self.is_taken(span) {
            return;
        }
        if !self.poisoned.is_empty() && self.poisoned.contains(&(span.file, name.to_string())) {
            return;
        }
        let note = crate::not_found_notes::note(&msg, name);
        let d = Diagnostic::error(msg, span);
        let d = match note {
            Some(n) => d.with_note(n),
            None => d,
        };
        self.settle(&d);
        self.diags.push(d);
    }

    /// Define the closure of a rolled-back check again as `info` (`body::recheck`). One of std's
    /// unit is made by a body checked for the program, so it is of the unit being checked with it
    /// ([`Ctx::of_unit`]): the passes over that unit's functions see it, as the move check, which
    /// has a variable that two closures take over cloned for the first.
    pub(crate) fn redefine_closure(&mut self, id: DefId, span: Span, info: DefInfo<'m>) {
        if id.0 < self.unit_base && !crate::units::glue::unlisted_planted() {
            self.unit_glue.insert(id);
        }
        self.fn_defs.push(id);
        self.made.fns.push(id);
        self.rec.orphans.remove(&id);
        self.defs[id.0 as usize] = None;
        self.info[id.0 as usize] = info;
        self.def_spans[id.0 as usize] = span;
    }

    pub fn alloc_def(&mut self, span: Span, info: DefInfo<'m>) -> DefId {
        if let Some(id) = self.taken_again(&info) {
            if matches!(info, DefInfo::Fn(_)) && !self.fn_defs.contains(&id) {
                self.fn_defs.push(id);
                self.made.fns.push(id);
            }
            self.rec.orphans.remove(&id);
            self.defs[id.0 as usize] = None;
            self.info[id.0 as usize] = info;
            self.def_spans[id.0 as usize] = span;
            return id;
        }
        let id = DefId(self.defs.len() as u32);
        if matches!(info, DefInfo::Fn(_)) {
            self.fn_defs.push(id);
            self.made.fns.push(id);
        }
        self.defs.push(None);
        self.info.push(info);
        self.def_spans.push(span);
        id
    }

    pub fn fn_info(&self, d: DefId) -> &FnInfo<'m> {
        match &self.info[d.0 as usize] {
            DefInfo::Fn(f) => f,
            _ => panic!("ICE: def {d:?} is not a function"),
        }
    }

    #[track_caller]
    pub fn fn_info_mut(&mut self, d: DefId) -> &mut FnInfo<'m> {
        match &mut self.info[d.0 as usize] {
            DefInfo::Fn(f) => f,
            _ => panic!("ICE: def {d:?} is not a function"),
        }
    }

    pub fn try_fn(&self, d: DefId) -> Option<&FnInfo<'m>> {
        match &self.info[d.0 as usize] {
            DefInfo::Fn(f) => Some(f),
            _ => None,
        }
    }

    pub fn adt(&self, d: DefId) -> Option<&AdtInfo<'m>> {
        match &self.info[d.0 as usize] {
            DefInfo::Adt(a) => Some(a),
            _ => None,
        }
    }

    #[track_caller]
    pub fn adt_mut(&mut self, d: DefId) -> &mut AdtInfo<'m> {
        match &mut self.info[d.0 as usize] {
            DefInfo::Adt(a) => a,
            _ => panic!("ICE: def {d:?} is not an ADT"),
        }
    }

    pub fn enum_info(&self, d: DefId) -> Option<&EnumInfo<'m>> {
        match &self.info[d.0 as usize] {
            DefInfo::Enum(e) => Some(e),
            _ => None,
        }
    }

    pub fn iface(&self, d: DefId) -> Option<&IfaceInfo<'m>> {
        match &self.info[d.0 as usize] {
            DefInfo::Iface(i) => Some(i),
            _ => None,
        }
    }

    pub fn global(&self, d: DefId) -> Option<&GlobalInfo<'m>> {
        match &self.info[d.0 as usize] {
            DefInfo::Global(g) => Some(g),
            _ => None,
        }
    }

    /// A string or `string | null`: a value whose copy is a refcount increment at most, so moves
    /// of it are soft (`crate::ownership::strings`).
    pub fn is_string_value(&self, t: TyId) -> bool {
        t == self.ty.str_ || self.ty.opt_payload(t) == Some(self.ty.str_)
    }

    /// Semantics stage 2: a non-Copy value that is *shared* — another reference to the same
    /// value — where its place stays in use or cannot be moved from, instead of being moved
    /// (strings, objects, arrays, maps, closures, promises: another holder of the same
    /// promise, #212): every type that is not Copy.
    pub fn is_shared_value(&mut self, t: TyId) -> bool {
        if let Some(&b) = self.shared_memo.get(&t) {
            return b;
        }
        let b = !self.is_copy(t);
        self.shared_memo.insert(t, b);
        b
    }

    /// Is `module` the program's root, whose names are not qualified? std's unit
    /// (`crate::units`) has no program: its context's root (module 0) is a std module, named
    /// as in any other check (passes know std's methods by their `std/` names).
    pub(crate) fn names_unqualified(&self, module: usize) -> bool {
        module == self.root && !self.makes_unit()
    }

    /// Fully qualified name of a module-level item.
    pub fn qualify(&self, module: usize, name: &str) -> String {
        if self.names_unqualified(module) {
            name.to_string()
        } else {
            [&self.modules[module].path, "::", name].concat()
        }
    }
}

impl Ctx<'_> {
    /// Freeze every definition there is now: a finished unit's (`crate::units`).
    pub(crate) fn freeze_defs(&mut self) {
        self.defs.freeze();
        self.info.freeze();
        self.def_spans.freeze();
    }

    /// Is this the check of a unit, before there is a program: std's own, or one of packages over std's
    /// finished unit (`units::over`)? What it can't know of a program it leaves open or notes for the
    /// program's check. In the second there is a finished unit below too, as in a program's
    /// (`units::Stage::App`).
    pub(crate) fn makes_unit(&self) -> bool {
        match self.units_stage {
            crate::units::Stage::Std => true,
            crate::units::Stage::App => crate::units::over(),
            crate::units::Stage::Both => false,
        }
    }

    /// Is module `m` of the unit checked before the program's (`crate::units`): std's, and the
    /// packages' where they are checked with it (`units::at::first_unit`)?
    pub(crate) fn in_first_unit(&self, m: usize) -> bool {
        match self.units_stage {
            crate::units::Stage::Both => self.modules[m].is_std,
            crate::units::Stage::Std => true,
            crate::units::Stage::App => m < self.app_modules,
        }
    }

    /// Is `span` in the program's own source: no std module, no dependency and no generated code?
    pub(crate) fn of_program(&self, span: Span) -> bool {
        let own = |m: &crate::SourceModule| !m.is_std && !m.is_dependency();
        let module = self.modules.iter().position(|m| m.file == span.file);
        module.is_some_and(|m| own(self.modules[m]) && !self.is_generated_module(m))
    }

    /// The program stores what throws more at `site`, a type written without its errors
    /// (`throws::fn_types`). When a package wrote it that is in the unit with std, the unit has the
    /// type and all code that calls through it without them: this check is made again with the
    /// packages out of the unit (`units::at`).
    pub(crate) fn note_package_site(&self, site: velt_common::Span) {
        if self.units_stage == crate::units::Stage::App
            && (self.modules[..self.app_modules].iter()).any(|m| m.file == site.file && !m.is_std)
        {
            crate::units::at::check_again(format_args!(
                "it stores what throws in a function type of one"
            ));
        }
    }

    /// The `notes` of bodies in packages that are checked in std's unit, by the module `of` gives:
    /// what a pass matches with other bodies' notes has to be matched with the program's too, whose
    /// check starts from the unit. None in any other check, and none of std's.
    pub(crate) fn keep_of_packages<T: Clone>(
        &self,
        notes: &[T],
        of: impl Fn(&Self, &T) -> Option<usize>,
    ) -> Vec<T> {
        if !self.makes_unit() {
            return vec![];
        }
        let package = |n: &&T| of(self, n).is_some_and(|m| !self.modules[m].is_std);
        notes.iter().filter(package).cloned().collect()
    }

    /// [`Ctx::keep_of_packages`], by the span each note is of.
    pub(crate) fn keep_of_package_spans<T: Clone>(
        &self,
        notes: &[T],
        of: impl Fn(&T) -> Span,
    ) -> Vec<T> {
        self.keep_of_packages(notes, |cx, n| {
            let file = of(n).file;
            cx.modules.iter().position(|m| m.file == file)
        })
    }

    /// Is `d` a definition of a package that is checked with std, in its unit? In the app's stage
    /// alone, by the unit's summary: reading the definition would decode it.
    pub(crate) fn of_unit_package(&self, d: DefId) -> bool {
        self.units_stage == crate::units::Stage::App
            && d.0 < self.unit_base
            && (self.unit_sums.places.get(d.0 as usize))
                .and_then(|(_, m)| self.modules.get(m as usize))
                .is_some_and(|m| !m.is_std)
    }

    /// Is `d` a finished unit's definition (`crate::units`), which nothing writes any more?
    pub(crate) fn is_frozen(&self, d: DefId) -> bool {
        self.info.is_frozen(d.0 as usize)
    }

    /// The checked functions of the unit being checked (from [`Ctx::unit_base`] on, and std's
    /// whose bodies were checked for it: `units::glue`): what a pass over function bodies after
    /// the bodies' check goes through.
    pub(crate) fn unit_fns(&self) -> Vec<DefId> {
        let done = |d: &DefId| self.fn_info(*d).state == crate::defs::BodyState::Done;
        match &self.for_reload.only {
            None => (self.fn_defs.iter().copied())
                .filter(|d| self.of_unit(*d))
                .filter(done)
                .collect(),
            Some(only) => {
                let is_fn = |d: &DefId| self.try_fn(*d).is_some();
                let mut out: Vec<DefId> = (only.iter().copied())
                    .filter(|d| is_fn(d) && self.of_unit(*d))
                    .filter(done)
                    .collect();
                out.sort_unstable();
                out
            }
        }
    }

    /// Does a pass that is asked of some functions alone look at `d` ([`ForReload::only`])?
    #[inline]
    pub(crate) fn is_asked(&self, d: DefId) -> bool {
        self.for_reload
            .only
            .as_ref()
            .is_none_or(|only| only.contains(&d))
    }

    /// Definition `d` is of the unit being checked: from [`Ctx::unit_base`] on, or one of std's
    /// functions checked again for the program (`crate::units::glue`).
    pub(crate) fn of_unit(&self, d: DefId) -> bool {
        d.0 >= self.unit_base || self.unit_glue.contains(&d)
    }

    /// The definitions of the unit being checked ([`Ctx::of_unit`]), by index, in order.
    pub(crate) fn unit_defs(&self) -> Vec<usize> {
        if let Some(only) = &self.for_reload.only {
            let mut out: Vec<usize> = only.iter().map(|d| d.0 as usize).collect();
            out.sort_unstable();
            return out;
        }
        let mut out: Vec<usize> = self.unit_glue.iter().map(|d| d.0 as usize).collect();
        out.sort_unstable();
        out.extend(self.unit_base as usize..self.defs.len());
        out
    }

    /// The definitions whose code may hold the conversions at `spans`: of the unit being checked
    /// ([`Ctx::unit_defs`]), and std's frozen ones too when one of `spans` is in std.
    pub(crate) fn defs_holding(
        &self,
        mut spans: impl Iterator<Item = velt_common::Span>,
    ) -> Vec<usize> {
        let in_std =
            |s: velt_common::Span| (self.modules.iter()).any(|m| m.file == s.file && m.is_std);
        match spans.any(in_std) {
            true => (0..self.defs.len()).collect(),
            false => self.unit_defs(),
        }
    }

    /// Function `d` of a finished unit is written again (`crate::units::glue`).
    pub(crate) fn thaw_def(&mut self, d: DefId) {
        let i = d.0 as usize;
        self.defs.thaw_one(i);
        self.info.thaw_one(i);
        self.def_spans.thaw_one(i);
    }

    /// Lift the freeze: the passes that still run over every unit at once.
    pub(crate) fn thaw_defs(&mut self) {
        self.defs.thaw();
        self.info.thaw();
        self.def_spans.thaw();
    }
}

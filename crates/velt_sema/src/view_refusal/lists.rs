//! Views of arrays and tuples ([`super`]): one held as `any` and converted to a type
//! with its `length` (`xs as { length: number }`) is that array, where a copy would keep the
//! `length` it had then, and lose a write of it.
//!
//! Such types are common in tests and in code for "anything with a length", most often read at once
//! (`(x as { length: number }).length`), where a copy says the same. A program with views loads
//! `Proxy` and is checked again, so a type makes views of arrays only where a value converted to it
//! is kept: held by a variable, passed on, or written ([`super::only_read`]). So does an object
//! type with a field of such a type. The copy reads the members by name, so the
//! program's `any` tables need them for it ([`FnCx::note_list_view`]).

use crate::units::asked::Question;
use rustc_hash::FxHashSet;

use velt_common::Span;

use super::only_read::Reads;
use super::Known;
use crate::any_iface_sites::{held_types, std_def};
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, Callee, Def, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::object_copies::{holders::Holders, holds_by};
use crate::visit_ref as visit;

/// The one member of an array that a view of it reads and writes.
pub(super) const LENGTH: &str = "length";

/// The conversions of dynamic values to types an array has the fields of, and to object types with
/// a field of one.
#[derive(Default)]
pub(super) struct Sites {
    /// The types of those whose value is kept.
    kept: Vec<TyId>,
    /// The types of all of them.
    all: Vec<TyId>,
    reads: Reads,
}

impl Sites {
    /// Is each value the program converts to `t` only read?
    pub(super) fn only_read(&self, t: TyId) -> bool {
        self.all.contains(&t) && !self.kept.contains(&t)
    }

    pub(super) fn kept(&self) -> &[TyId] {
        &self.kept
    }

    pub(super) fn all(&self) -> &[TyId] {
        &self.all
    }
}

impl Ctx<'_> {
    /// Is `t` an array or a tuple?
    pub(super) fn is_list(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// The object type `t` is (or the core of an optional one), when an array has its fields:
    /// `length`, and beside it only optional ones.
    pub(super) fn list_view_type(&self, t: TyId) -> Option<TyId> {
        let core = self.present(t);
        let TyKind::Adt(d, _) = self.ty.kind(core) else {
            return None;
        };
        let fields = &self.adt(*d)?.fields;
        let length = fields.iter().any(|f| f.name == LENGTH && !f.optional);
        let fits = length && fields.iter().all(|f| f.name == LENGTH || f.optional);
        (fits && self.view_object(core)).then_some(core)
    }

    /// Is `t`, or a part of it, a type an array has the fields of? `false` without a look in a
    /// program that has the members by name already.
    fn holds_list_view_type(&mut self, t: TyId) -> bool {
        if self.any.as_ref().is_none_or(|a| a.members) {
            return false;
        }
        let mut is = |cx: &mut Ctx, t: TyId| cx.list_view_type(t).is_some();
        let mut known = std::mem::take(&mut self.list_view_holders);
        let holds = known.holds(self, t, &mut is);
        self.list_view_holders = known;
        holds
    }

    /// Does the program hold an array or a tuple as `any`, by itself or within another value?
    pub(crate) fn holds_lists_as_any(&mut self) -> bool {
        let (mut is, mut seen) = (|cx: &mut Ctx, t| cx.is_list(t), FxHashSet::default());
        held_types(self)
            .into_iter()
            .any(|t| holds_by(self, t, &mut is, &mut seen))
    }

    /// The pairs of the arrays the program converts to `any` and the types that view them
    /// (module docs). `casts`: the types dynamic values are cast to, also as generic functions
    /// are instantiated (`cast<T>`), which keep what they convert.
    pub(super) fn list_pairs(&mut self, casts: &[TyId], sites: &Sites) -> Vec<(TyId, TyId)> {
        if self.object_impls.views.casts.is_empty() {
            return vec![];
        }
        let mut to = sites.kept.clone();
        to.retain(|&t| self.list_view_type(t).is_some());
        for t in casts.iter().filter_map(|&t| self.list_view_type(t)) {
            if !sites.all.contains(&t) && !to.contains(&t) {
                to.push(t);
            }
        }
        if to.is_empty() {
            return vec![];
        }
        (self.held_lists().iter())
            .flat_map(|&s| to.iter().map(move |&t| (s, t)))
            .collect()
    }

    /// The types of the arrays and tuples the program holds as `any`, also of those within a value
    /// converted: `x[0] as Len` of an `x: any` that holds a `T[][]`.
    fn held_lists(&mut self) -> Vec<TyId> {
        let (mut lists, mut seen) = (vec![], FxHashSet::default());
        let mut note = |cx: &mut Ctx, t: TyId| {
            if cx.is_list(t) && !cx.has_type_params(t) {
                lists.push(t);
            }
            false
        };
        for t in held_types(self) {
            holds_by(self, t, &mut note, &mut seen);
        }
        lists
    }

    /// Where a field of type `want`, one with an array's `length`, is of an object whose field, of
    /// type `have`, holds anything (an array whose elements the program writes,
    /// `body/expr/written_literals.rs`): the pairs of the arrays it may hold. `None` for other
    /// fields.
    pub(super) fn open_lists(
        &mut self,
        have: TyId,
        want: TyId,
        known: &mut Known,
    ) -> Option<Vec<(TyId, TyId)>> {
        self.dynamic(self.view_core(have))?;
        let to = self.list_view_type(want)?;
        let lists = known.lists.get_or_insert_with(|| self.held_lists());
        Some(lists.iter().map(|&s| (s, to)).collect())
    }

    /// Those of `targets` that are of arrays' fields, or have a field of such a type.
    pub(super) fn with_lists(&mut self, targets: &[TyId]) -> Vec<TyId> {
        let mut is = |cx: &mut Ctx, t: TyId| cx.list_view_type(t).is_some();
        let (mut with, mut known) = (targets.to_vec(), Holders::default());
        with.retain(|&t| known.holds(self, t, &mut is));
        with
    }

    /// The conversions to types of arrays' fields, and to those of `targets` with a field of one.
    pub(super) fn list_sites(&mut self, targets: &[TyId]) -> Sites {
        let mut out = Sites::default();
        if self.object_impls.views.casts.is_empty() {
            return out;
        }
        let with = &self.with_lists(targets)[..];
        // None of std's unit: reading a definition of it decodes it.
        for d in self.defs_past_std_unit(Question::Pass) {
            match self.defs.get(d.0 as usize).and_then(|d| d.as_ref()) {
                _ if std_def(self, d) => {}
                Some(Def::Fn(f)) => {
                    visit::exprs(&f.body.block, &mut |e| self.list_site(e, with, &mut out));
                }
                Some(Def::Global(g)) => {
                    visit::exprs_in(&g.init, &mut |e| self.list_site(e, with, &mut out));
                }
                _ => {}
            }
        }
        for d in self.defs_past_std_unit(Question::Pass) {
            match &self.info[d.0 as usize] {
                _ if std_def(self, d) => {}
                DefInfo::Global(g) => {
                    if let Some(init) = &g.init {
                        visit::exprs_in(init, &mut |e| self.list_site(e, with, &mut out));
                    }
                }
                DefInfo::Adt(a) => {
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::exprs_in(e, &mut |e| self.list_site(e, with, &mut out));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The type a conversion to `t` is noted at, `with` being those with a field of an array's.
    pub(super) fn list_site_type(&self, t: TyId, with: &[TyId]) -> Option<TyId> {
        let core = self.view_core(t);
        self.list_view_type(t)
            .or(with.contains(&core).then_some(core))
    }

    /// Notes `e`, met before its parts.
    pub(super) fn list_site(&self, e: &Expr, with: &[TyId], out: &mut Sites) {
        self.note_reads(e, &mut out.reads);
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            ..
        } = &e.kind
        else {
            return;
        };
        let Some(t) = self.list_site_type(e.ty, with) else {
            return;
        };
        if !out.all.contains(&t) {
            out.all.push(t);
        }
        if !out.reads.only(e) && !out.kept.contains(&t) {
            out.kept.push(t);
        }
    }
}

/// `e` without what only takes the value out of an option.
pub(super) fn converted(e: &Expr) -> &Expr {
    match &e.kind {
        E::UnwrapSome(x, _) | E::Downcast(x) => converted(x),
        _ => e,
    }
}

impl FnCx<'_, '_> {
    /// `h`, a dynamic value converted, with a cast or without (an argument, a name a test
    /// narrowed): to a type an array has the fields of, a place a view may be made. Where none is,
    /// the value is built from the array's members by name, also as a part of `h`'s type.
    pub(crate) fn note_list_view(&mut self, h: &hir::Expr) {
        let E::Call { args, .. } = &h.kind else {
            return;
        };
        if !self.cx.scopes[self.module].is_std && self.cx.holds_list_view_type(h.ty) {
            self.note_dyn_members();
        }
        let Some(span) = args.first().map(|a| a.span).filter(|&s| s != Span::DUMMY) else {
            return;
        };
        if self.cx.scopes[self.module].is_std || self.cx.list_view_type(h.ty).is_none() {
            return;
        }
        let casts = &mut self.cx.object_impls.views.casts;
        if !casts.contains(&span) {
            casts.push(span);
        }
    }
}

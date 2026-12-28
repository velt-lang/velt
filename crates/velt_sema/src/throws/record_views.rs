//! May a record of the program be a view of an object (`o as Record<string, unknown>`, #379)?
//! Such an object refuses a value it can't hold with a `TypeError` (#6523), and every write to a
//! record with string keys may be that one: counted in each program, a function that fills a
//! record throws, and one given where a function type's `throws` leaves `TypeError` out makes the
//! program be checked again (`throws::proxy_fields`). So the writes count only where a view may be:
//!
//! - From the first round in a program whose source casts to a record or names a record of `any`
//!   or `unknown` values, as nearly every program with such a view does ([`written`]).
//! - Else once a conversion was checked that may make one, as lowering makes views only there
//!   (velt_vir lower/record_view.rs): of an `any` to a type that is, holds or may stand for a record
//!   with string keys, or of a value to an `any` through which one is converted: a function or a
//!   method called with a record, a field or an element written that is one. Of a type parameter's
//!   value, or to one, only where the program gives one of its own a type that reaches a record
//!   (`lazy_std::may_view_record`). Then in one more round, if there are such writes too
//!   ([`Ctx::record_views_late`]).

use rustc_hash::FxHashSet;

use velt_syntax::{ast, visit};

use crate::body::lazy_std::{self, Assumed};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// What a check knows of the program's views of objects as records.
#[derive(Clone, Default)]
pub(crate) struct RecordViews {
    /// The writes count: what the source says, once asked, or what a round before found.
    pub(super) expected: Option<bool>,
    /// A conversion that may make a view was checked.
    pub(super) made: bool,
    /// One of a type parameter's value, or to one, was: it may make a view where the program gives
    /// a type parameter a type that reaches a record.
    pub(super) generic: bool,
    /// The types of the values converted to an `any`, looked at when a round ends.
    pub(super) held: FxHashSet<TyId>,
    /// A write was checked that didn't count.
    pub(super) written: bool,
}

impl RecordViews {
    /// Starts a round: `late` when one before found a view the source didn't tell of.
    pub(crate) fn expect(&mut self, late: bool) {
        if late {
            self.expected = Some(true);
        }
    }

    /// The program's own code converts a value of type `t` to an `any`.
    pub(crate) fn hold(&mut self, t: TyId) {
        if !self.made {
            self.held.insert(t);
        }
    }

    /// A write to a record that may be a view was checked, and didn't count.
    pub(crate) fn uncounted(&mut self) {
        self.written = true;
    }
}

/// Does `t` name a record of `any` or `unknown` values, or (`cast`) any record?
fn names_record(t: &ast::TypeExpr, cast: bool) -> bool {
    use ast::TypeExprKind as T;
    let value = match &t.kind {
        T::Named { path, args } if path.len() == 1 && path[0].name == "Record" => args.get(1),
        T::IndexSig { value, .. } => Some(&**value),
        _ => return false,
    };
    let any = |v: &ast::TypeExpr| {
        matches!(&v.kind, T::Named { path, .. }
            if path.len() == 1 && matches!(path[0].name.as_str(), "any" | "unknown"))
    };
    cast || value.is_none_or(any)
}

/// Does the source of `m` tell of a view (module docs)?
fn written(m: &ast::Module) -> bool {
    struct Find {
        found: bool,
        cast: bool,
    }
    impl<'a> visit::Visit<'a> for Find {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            self.found |= names_record(t, self.cast);
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Cast { ty, .. } = &e.kind {
                let mut inner = Find {
                    found: false,
                    cast: true,
                };
                visit::walk_type_expr(ty, &mut inner);
                self.found |= inner.found;
            }
        }
    }
    let mut f = Find {
        found: false,
        cast: false,
    };
    visit::walk_module(m, &mut f);
    f.found
}

impl Ctx<'_> {
    /// Do the writes to the program's records count what a view's object refuses (module docs)?
    pub(crate) fn record_views_refuse(&mut self) -> bool {
        if let Some(known) = self.fn_sites.record_views.expected {
            return known;
        }
        let mut own = self.modules.iter().filter(|m| !m.is_std);
        let found = own.any(|m| written(&m.ast));
        self.fn_sites.record_views.expected = Some(found);
        found
    }

    /// The program's own code converts an `any` to type `t`.
    pub(crate) fn note_record_view(&mut self, t: TyId) {
        if !self.fn_sites.record_views.made {
            self.fn_sites.record_views.generic |= self.ty.mentions_param(t);
            self.fn_sites.record_views.made = lazy_std::holds_string_record_once(self, t);
        }
    }

    /// Once the bodies are checked (`crate::asked_facts`): are the writes to count that didn't? They do
    /// for the rest of the round.
    pub(crate) fn record_refusals_early(&mut self) -> bool {
        let late = crate::analysis::error_count(self) == 0 && self.record_refusals_missed();
        if late {
            self.fn_sites.record_views.expected = Some(true);
            self.answered.refusals = true;
        }
        late
    }

    /// Is a round needed that counts the writes: this one checked some that didn't, and a
    /// conversion that may make a view?
    pub(crate) fn record_views_late(&mut self, assumed: &mut Assumed) -> bool {
        let late = self.record_refusals_missed();
        assumed.record_refusals |= late;
        late
    }

    fn record_refusals_missed(&mut self) -> bool {
        let r = &self.fn_sites.record_views;
        if !r.written || r.expected == Some(true) {
            return false;
        }
        if !r.made {
            let held: Vec<TyId> = r.held.iter().copied().collect();
            let generic = r.generic || held.iter().any(|&t| self.ty.mentions_param(t));
            self.fn_sites.record_views.made = lazy_std::may_view_record(self, generic, held);
        }
        self.fn_sites.record_views.made
    }
}

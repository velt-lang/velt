//! The conditions of std's code, besides `stdUsed(name)`, that are false in most programs, so that
//! what their blocks call isn't checked there ([`super::walk::std_guard`]). Lowering answers the
//! same conditions for each type (velt_vir `const_cond`), and leaves the blocks out.

use crate::ctx::Ctx;
use crate::hir::DefId;

/// `recordViewIs(r)`: a record can be a view of an object only where the program makes views
/// ([`Construct::View`]), without which lowering has no view type (velt_vir `record_view.rs`).
pub(super) const RECORD_VIEWS: &str = "recordViews";

/// `!isExactClass(x)`: `x` can be of a subclass only where the program has one of a class it
/// uses. An error's subclasses don't count: std has many, and asks this of no error.
pub(super) const EXTENDED: &str = "extended";

/// Notes the names of the conditions that can hold, where a block waits for them.
pub(super) fn guards_root(cx: &mut Ctx) {
    let waits = |cx: &Ctx, name: &str| cx.lazy.live.std_guarded.iter().any(|(n, _)| n == name);
    if cx.lazy.live.present & super::Construct::View.bit() != 0 && waits(cx, RECORD_VIEWS) {
        super::note_std_uses(cx, vec![RECORD_VIEWS.to_string()], vec![]);
    }
    if waits(cx, EXTENDED) {
        let (live, classes) = (&cx.lazy.live.adts, &cx.lazy.subclasses);
        let extended = classes.iter().any(|(base, by)| {
            !by.is_empty()
                && live.contains(base)
                && !super::class_methods::is_error_class(cx, *base)
        });
        if extended {
            super::note_std_uses(cx, vec![EXTENDED.to_string()], vec![]);
        }
    }
}

impl Ctx<'_> {
    /// Is `by` a std function that isn't live, whose read of a member of an `any` is then kept for
    /// [`read_members`]?
    pub(crate) fn reads_members_later(&mut self, by: Option<DefId>) -> bool {
        let waits =
            |d: &DefId| super::super::deferred(self, *d) && !self.lazy.live.live.contains(d);
        let Some(d) = by.filter(waits) else {
            return false;
        };
        self.lazy.member_readers.insert(d);
        true
    }
}

/// `d` is live: the program's `any` tables have the member slots if it reads a member of one.
pub(super) fn read_members(cx: &mut Ctx, d: DefId) {
    if cx.lazy.member_readers.remove(&d) {
        cx.note_dyn_members(Some(d));
    }
}

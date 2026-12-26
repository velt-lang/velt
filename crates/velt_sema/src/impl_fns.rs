//! The functions that fill an implementation's table: an implementation made for an object type
//! (`object_ifaces`) or for a type that satisfies a bound (`collect::field_only`,
//! `bound_fields`, `intersection_class_parts`), and the setters added to a table once its interface is written through
//! (`iface_writes`, `iface_method_writes`). A table is not undone by a rolled-back check
//! (`body::recheck`), so the functions it calls, made inside one, must stay too: a rollback would
//! empty them as orphans while the table still calls them (#4593). They stay with the deferred
//! checks made with them.

use crate::ctx::Ctx;

/// The lengths of `Ctx::fn_defs` and of the deferred checks before an implementation's functions
/// are made ([`Ctx::impl_fns_mark`]).
#[derive(Clone, Copy)]
pub(crate) struct ImplFnsMark {
    fns: usize,
    throws: usize,
    fresh: usize,
}

impl Ctx<'_> {
    /// Where the functions and deferred checks made from now on start.
    pub(crate) fn impl_fns_mark(&self) -> ImplFnsMark {
        ImplFnsMark {
            fns: self.fn_defs.len(),
            throws: self.throw_checks.len(),
            fresh: self.fresh_checks.len(),
        }
    }

    /// The functions made since `mark` fill an implementation's table: they outlive a rolled-back
    /// check, with the deferred checks made with them.
    pub(crate) fn keep_impl_fns_since(&mut self, mark: ImplFnsMark) {
        let fns = self.fn_defs.get(mark.fns..).unwrap_or_default().to_vec();
        let throws = self
            .throw_checks
            .split_off(mark.throws.min(self.throw_checks.len()));
        let fresh = self
            .fresh_checks
            .split_off(mark.fresh.min(self.fresh_checks.len()));
        self.object_impls.keep(fns, throws, fresh);
    }
}

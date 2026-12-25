//! The sites of fields without a written type, whose initializer is a function.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The type of a field at `span` in module `module` without a written type, whose initializer is
    /// of type `t`. A function type that throws already [`Ctx::untyped_let_site`] keeps as it is. The
    /// initializer was checked before anything was known of calls through `any`: in a
    /// program where they throw the type is a site, which takes their `any` too (`readonly get =
    /// retry(load)`, where `retry` gives back a wrapper of `load`, #6841).
    pub(crate) fn untyped_field_site(&mut self, t: TyId, span: Span, module: usize) -> TyId {
        let s = self.untyped_let_site(t, span, module);
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.ty.kind(s).clone()
        else {
            return s;
        };
        if !self.any_calls_flagged() {
            return s;
        }
        let taken = self.site_error(span, module);
        let rejects = self.rejection_error(ret);
        let own = rejects.unwrap_or(throws);
        let all = self.join_errors(Some(own), taken).unwrap_or(own);
        // A wrapper of a function returning a promise may throw its error when called, too.
        let at_call = taken.filter(|&e| rejects.is_none() || self.any_error() == Some(e));
        let ret = match rejects {
            Some(_) => self.with_rejection_error(ret, all),
            None => ret,
        };
        let s = self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: at_call.map_or(throws, |_| all),
            rest,
        });
        self.record_fn_site(span, module, s);
        s
    }
}

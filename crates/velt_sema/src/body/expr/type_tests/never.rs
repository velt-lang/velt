//! A `typeof` test that no member of a union passes.

use velt_common::{Diagnostic, Severity, Span};

use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// Reports the test of a value of the union `t` (shown as `what`) for `tag`, which no member is.
    ///
    /// A warning, as TypeScript accepts it: a value has fewer types where a `catch` always takes the
    /// error. But a value of an object type may be a function in Node, which one of Velt's isn't: a
    /// test for that is refused rather than answered `false` (#2655).
    pub(in crate::body::expr) fn typeof_is_never(
        &mut self,
        t: TyId,
        what: &str,
        tag: &str,
        span: Span,
    ) {
        let mut d = Diagnostic::error(
            format!("this `typeof` test is always false: no member of {what} is a \"{tag}\""),
            span,
        );
        let inner = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(inner).unwrap_or_default();
        let unsure =
            tag == "function" && members.iter().any(|&m| self.cx.typeof_tag(m) == "object");
        if crate::throws::common::common().types && !unsure {
            d.severity = Severity::Warning;
        }
        self.cx.error(d);
    }
}

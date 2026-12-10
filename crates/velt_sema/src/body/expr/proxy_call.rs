//! A call `o.m(args)` (or `o[k](args)`) through `any` on a proxy whose traps throw (#4656): which
//! traps it runs besides `[PROXY_APPLY]`, whether their errors are what the body throws, and the
//! type of a `catch` they alone make more than `never` (`proxy.rs` `any_op` counts them).

use velt_common::Span;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// Can what a proxy's traps throw at a call `o.m(args)` here be what the body throws: is
    /// its error type inferred? Not in a body whose error type is written (a `throws` clause)
    /// or expected (a closure stored as a function type with its own), whose programs it would
    /// break: there lowering throws an error only to a `catch` of the body
    /// that takes it, and reports any other as uncaught (velt_vir `proxy_member_call.rs`).
    /// Inside a `try` of the body that has a `catch`, its catch type takes them, whatever the
    /// body's error type is, as for `p.x`.
    pub(super) fn proxy_errors_carried(&mut self) -> bool {
        if self.f.catch_depth > 0 {
            return true;
        }
        if !self.outer.is_empty() {
            return !self.f.err_fixed;
        }
        let declared = self
            .body_def
            .and_then(|d| self.cx.fn_info(d).declared_throws);
        declared.is_none_or(|d| d.from_body)
    }

    /// The type of a `catch` whose `try` throws `srcs` (`ety`, from all of them) and calls
    /// through `any` (`calls_any`): when only the traps' errors counted at a call `o.m(args)`
    /// ([`any_op`](Self::any_op)) make it more than `never`, it also takes a `TypeError`, as
    /// that `catch` does without them (catch_any.rs `not_fn_catch_type`, #1422): a value that is
    /// no function (`o.missing()`) or an array method's `TypeError` on a proxy is caught there,
    /// as it is in a program whose traps throw nothing.
    pub(crate) fn proxy_call_catch_type(
        &mut self,
        ety: hir::TyId,
        srcs: &[crate::defs::ThrowSrc],
        calls_any: super::catch_any::AnyTry,
    ) -> hir::TyId {
        use crate::defs::ThrowSrc;
        let counted =
            |s: &ThrowSrc, f: &[Span]| matches!(s, ThrowSrc::Call(..)) && f.contains(&s.span());
        let n = srcs.len();
        let rest: Vec<ThrowSrc> = (srcs.iter())
            .filter(|s| !counted(s, &self.f.proxy_call_srcs))
            .cloned()
            .collect();
        if rest.len() == n || calls_any == super::catch_any::AnyTry::No {
            return ety;
        }
        if crate::body::returns::srcs_now(self.cx, &rest).is_some_and(|t| t != self.cx.ty.never) {
            return ety;
        }
        let Some(d) = self.cx.prelude_adt("TypeError") else {
            return ety;
        };
        let te = self.cx.ty.intern(hir::TyKind::Adt(d, vec![]));
        self.cx.join_errors(Some(ety), Some(te)).unwrap_or(ety)
    }

    /// The `Proxy` methods whose errors (what the handler's traps throw) `o.m(args)`
    /// (`AnyCall`, its key `key`) throws besides `[PROXY_APPLY]`'s on a proxy: `[PROXY_GET]`,
    /// which reads `m`, and for an array method's name (`PROXY_ARRAY_METHODS`) the traps its
    /// algorithm calls (`[PROXY_SET]`, `[PROXY_HAS]`, `[PROXY_DELETE_PROPERTY]`). Not
    /// `[PROXY_ARRAY_CALL]` itself, whose `TypeError`s change no type (as a missing method's
    /// does not, velt_vir `any_not_fn.rs`). None for `call`, `apply` and `bind`
    /// (`PROXY_FN_KEYS`, which the proxy's call slot answers) or a key that is no string literal.
    pub(crate) fn proxy_call_traps(key: Option<&hir::Expr>) -> Vec<&'static str> {
        use velt_common::std_modules::{PROXY_ARRAY_METHODS, PROXY_FN_KEYS};
        let Some(H::Lit(hir::Lit::Str(name))) = key.map(|k| &k.kind) else {
            return vec![];
        };
        let get = velt_common::std_key!(proxy_get);
        match name.as_str() {
            n if PROXY_FN_KEYS.contains(&n) => vec![],
            n if PROXY_ARRAY_METHODS.contains(&n) => {
                std::iter::once(get).chain(Self::ARRAY_TRAPS).collect()
            }
            _ => vec![get],
        }
    }

    /// The `Proxy` methods an array method's algorithm runs on a proxy besides `[PROXY_GET]`.
    pub(super) const ARRAY_TRAPS: [&'static str; 3] = [
        velt_common::std_key!(proxy_set),
        velt_common::std_key!(proxy_has),
        velt_common::std_key!(proxy_delete_property),
    ];
}

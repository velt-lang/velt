//! Does the body of a `catch` throw the same whatever type its variable has (`catch_any.rs`,
//! `catch_as_written.rs`)?

use crate::body::FnCx;
use crate::defs::ThrowSrc;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// Does a `catch` body that throws `te` with a `TypeError` variable throw what it throws
    /// with a `never` one (`nv`)? A `TypeError`'s members are calls of the standard library's
    /// that throw nothing. `defs`: the definitions before the first of the two. `written`: the
    /// body is read as written (`catch_as_written`), with this type for its variable. A
    /// function it makes may throw that on (`const fail = () => { throw e; }`), and has a type of
    /// its own in each of the two.
    pub(super) fn same_throws(
        &mut self,
        te: &[ThrowSrc],
        nv: &[ThrowSrc],
        defs: usize,
        written: Option<TyId>,
    ) -> bool {
        // A method of an object the body itself makes is another one in each trial.
        let key = |s: &ThrowSrc| match s {
            ThrowSrc::Call(d, _, at)
            | ThrowSrc::Slot {
                iface: d, span: at, ..
            } if d.0 as usize >= defs => format!("made {at:?}"),
            ThrowSrc::Indirect(_, _, at) if written.is_some() => format!("value {at:?}"),
            s => format!("{s:?}"),
        };
        let mut rest: Vec<(&ThrowSrc, String)> = nv.iter().map(|s| (s, key(s))).collect();
        for s in te {
            let k = key(s);
            if let Some(i) = rest.iter().position(|r| r.1 == k) {
                rest.swap_remove(i);
                continue;
            }
            if !self.adds_nothing(s, defs, written) {
                return false;
            }
        }
        // `e.message` of a `RangeError`, which reads a union's member with the `TypeError`; and
        // `new Set([e.name])`, whose elements have another type.
        (rest.iter()).all(|(s, _)| self.adds_nothing(s, defs, written))
    }

    /// Does `s`, that only one of two checks of a body has, throw nothing [`FnCx::same_throws`] is to
    /// tell: nothing at all, or nothing but what the variable holds where that is `written`?
    fn adds_nothing(&mut self, s: &ThrowSrc, defs: usize, written: Option<TyId>) -> bool {
        if self.proxy_field_read(s) || self.quiet_std_call(s) {
            return true;
        }
        // What a function that went with its check threw is not known any more.
        let gone = matches!(s, ThrowSrc::Call(d, ..) | ThrowSrc::Slot { iface: d, .. }
            | ThrowSrc::Defaults(d, ..) if d.0 as usize >= defs);
        written.is_some() && !gone && {
            let thrown = crate::body::returns::srcs_now(self.cx, std::slice::from_ref(s));
            self.cx.error_outside(written, thrown).is_none()
        }
    }

    /// Is `s` a typed proxy's field read (reached after the variable's use, or one that is
    /// none at the other type)? Its error is never a compile error (`FnCx::proxy_field_src`).
    fn proxy_field_read(&self, s: &ThrowSrc) -> bool {
        match s {
            ThrowSrc::Call(_, a, at) => a.is_empty() && self.proxy_field_spans.contains(at),
            // The `TypeError` of a write its trap refuses (`refusal_src`).
            ThrowSrc::Direct(_, at) => self.proxy_field_spans.contains(at),
            _ => false,
        }
    }

    /// Is `s` a call of the standard library's that throws nothing?
    pub(super) fn quiet_std_call(&mut self, s: &ThrowSrc) -> bool {
        let std_call = matches!(s, ThrowSrc::Call(g, ..)
            if self.cx.try_fn(*g).is_some_and(|f| self.cx.scopes[f.module].is_std));
        let never = self.cx.ty.never;
        std_call
            && crate::body::returns::srcs_now(self.cx, std::slice::from_ref(s))
                .is_none_or(|t| t == never)
    }
}

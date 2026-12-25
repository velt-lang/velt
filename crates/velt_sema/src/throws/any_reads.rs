//! Which reads and writes through `any` count as calls through one (`any_calls`): they run the
//! getter or setter of the object held, which may throw (#3926).

use velt_common::std_modules::ANY_CALL_MODULES;
use velt_common::Span;

use crate::body::expr::Key;
use crate::body::FnCx;
use crate::hir;

impl FnCx<'_, '_> {
    /// `any_op` counts a read (`AnyGet`, `AnyIndex`) that may run a getter that may throw as a call
    /// through `any` (#3926): one of a key that such a getter of the program has, or of a key not known
    /// here. Another read throws nothing: were each to count, a promise or a function around any read
    /// would throw `any`, which the check of what leaves its thread takes for all the program throws.
    pub(crate) fn count_any_read(&mut self, i: hir::Intrinsic, args: &[hir::Expr], span: Span) {
        if !matches!(i, hir::Intrinsic::AnyGet | hir::Intrinsic::AnyIndex) {
            return;
        }
        let key = match i {
            hir::Intrinsic::AnyIndex => Key::Number,
            _ => Key::of(args.get(1)),
        };
        self.count_getter_read(i, args, key, span);
    }

    /// [`Self::count_any_read`], of `key`.
    pub(crate) fn count_getter_read(
        &mut self,
        i: hir::Intrinsic,
        args: &[hir::Expr],
        key: Key,
        span: Span,
    ) {
        if self.program_getter_throws(key) {
            return self.count_any_call(i, args, span);
        }
        // std checked before the program is known: such a body of it is checked again with it.
        let path = self.cx.modules[self.module].path.as_str();
        if let (crate::units::Stage::Std, Some(d)) = (self.cx.units_stage, self.body_def) {
            if ANY_CALL_MODULES.contains(&path) {
                self.cx.glue_bodies.insert(d);
            }
        }
    }

    /// A write std makes on its caller's behalf (`anyTrySet`), as [`Self::any_call_op`] counts one.
    pub(crate) fn count_any_set(&mut self, i: hir::Intrinsic, span: Span) {
        if matches!(i, hir::Intrinsic::AnySet) {
            self.count_any_call(i, &[], span);
        }
    }
}

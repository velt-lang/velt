//! A generator held as `any` (#4466): what its methods called through `any` (any_glue.rs's call
//! slot) don't support yet, and what a program that holds none as `any` leaves out.

use velt_sema::hir::DefId;

use super::any_member::ST_UNSUPPORTED;
use super::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// In a call slot, before member `name` of class `d` is called with the `argc` arguments at
    /// `argv`: a generator's `return(v)` finishes with `v` as its value in JavaScript; Velt's
    /// takes no value (typed code can't pass one), so one passed through `any` is not supported
    /// yet (the caller's `TypeError`) rather than dropped. Continues where no argument came.
    pub(super) fn generator_return_value(
        &mut self,
        name: &str,
        d: DefId,
        (argv, argc): (vir::Local, vir::Local),
    ) {
        if name != "return" || !self.is_generator_class(d) {
            return;
        }
        let (some, none) = (self.new_block(), self.new_block());
        let given = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(argc)),
                cint(0, Ty::U64),
            ),
        );
        self.branch(given, some, none);
        self.switch_to(some);
        self.any_drop_args(argv, 0, argc);
        self.ret_status(ST_UNSUPPORTED);
        self.switch_to(none);
    }

    /// Is `d` std's `Generator` or `AsyncGenerator` class?
    fn is_generator_class(&self, d: DefId) -> bool {
        let generator = [
            velt_common::std_item!(prelude_iter, "Generator"),
            velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
        ];
        generator.contains(&self.cx.adt_def(d).name.as_str())
    }
}

impl Cx<'_> {
    /// Is a generic union (`IteratorResult<T>`, what every std iterator's `next()` returns, or the
    /// program's `Maybe<T>`) boxed for `any`? Only where a call through `any` may return one: the
    /// program calls a method through `any` by name (`Program::any_call_names`), or may hold a
    /// generator as `any` (`Program::any_generators`: std's hooks call its `next()` on the
    /// program's behalf). Elsewhere its instances would only add glue, as in a program whose
    /// proxies open every method but call none by name.
    pub(super) fn generic_union_boxed(&self) -> bool {
        self.hir.any_generators || !self.hir.any_call_names.is_empty()
    }
}

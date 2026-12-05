//! A generator held as `any` (#4466): what its methods called through `any` (any_glue.rs's call
//! slot) don't support yet, and what a program that holds none as `any` leaves out.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, TyKind};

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
    /// Is the generic union `d` (`IteratorResult<T>`, what every std iterator's `next()`
    /// returns, or the program's `Maybe<T>`) boxed for `any`? Only where a call through `any`
    /// may return one: the program may hold a generator as `any` (`Program::any_generators`:
    /// std's hooks call its `next()` on the program's behalf), or a method the program calls
    /// through `any` by name (`Program::any_call_names`) returns it. Elsewhere its instances
    /// would only add glue, as in a program whose proxies open every method but call none by
    /// name, or one that calls a `sort` through `any` and iterates arrays.
    pub(super) fn generic_union_boxed(&self, d: DefId) -> bool {
        if self.hir.any_generators {
            return true;
        }
        let unions = self.any_call_unions.get_or_init(|| {
            let mut out = FxHashSet::default();
            if self.hir.any_call_names.is_empty() {
                return out;
            }
            for def in &self.hir.defs {
                let hir::Def::Fn(f) = def else { continue };
                if f.self_ty.is_none() {
                    continue;
                }
                let short = f.name.rsplit('.').next().unwrap_or(&f.name);
                if !self.hir.any_call_names.iter().any(|n| n == short) {
                    continue;
                }
                // An async method's result is boxed as the promise it is.
                let ret = match self.raw_kind(f.ret) {
                    TyKind::Promise(t, ..) => *t,
                    _ => f.ret,
                };
                if let TyKind::Adt(u, args) = self.raw_kind(ret) {
                    if !args.is_empty() {
                        out.insert(*u);
                    }
                }
            }
            out
        });
        unions.contains(&d)
    }
}

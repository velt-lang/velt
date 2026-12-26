//! One glue for all function types. A function value is its code and its environment whatever it
//! takes and gives, so what copies, drops, prints or compares one, and what reads a member of one
//! held as `any`, is the same code for each type. A program that uses `any` has a table for every
//! function type it holds as one, with some 8 KB of such code each; the tables share it, under the
//! name of the type `() => void`, or of `(x: any) => any` where the trace of weak maps visits the one
//! kind of function and not the other.

use velt_sema::hir::TyKind;

use super::super::{Cx, Work};
use super::Glue;

impl Glue {
    /// Is this glue of a function type the same for every function type? Not what calls the
    /// function (`AnyApply`) or says what its type is (`AnyReflect`, the conversions).
    fn same_for_functions(self) -> bool {
        matches!(
            self,
            Glue::Drop
                | Glue::Clone
                | Glue::Share
                | Glue::Format
                | Glue::Same
                | Glue::SameValue
                | Glue::KeySame
                | Glue::Hash
                | Glue::DynDrop
                | Glue::DynClone
                | Glue::DynShare
                | Glue::DynFormat
                | Glue::DynTransfer
                | Glue::UntoldClone
                | Glue::UntoldTransfer
                | Glue::QueuedDrop
                | Glue::Transfer
                | Glue::TransferRoot
                | Glue::ManyCheck
                | Glue::ManyCheckStrict
                | Glue::ManyCheckScoped
                | Glue::ManyBoxScoped
                | Glue::AnyTruthy
                | Glue::AnySame
                | Glue::AnyNumber
                | Glue::AnyHash
                | Glue::AnyGet
                | Glue::AnyIndex
                | Glue::AnyCall
                | Glue::AnySet
                | Glue::AnySetIndex
                | Glue::AnyTrySet
                | Glue::AnyHas
                | Glue::AnyDelete
                | Glue::AnyMember
                | Glue::AnyKeys
        )
    }
}

impl Cx<'_> {
    /// `work`, or the glue of another function type that does the same (module docs).
    pub(in crate::lower) fn one_for_functions(&mut self, work: Work) -> Work {
        let Work::Glue(g, ty) = work else {
            return work;
        };
        // One of a shared instance (shape/) asks again for each type it stands for.
        let function = !self.mentions_ph(ty) && matches!(self.raw_kind(ty), TyKind::FnPtr { .. });
        // A class's object prints as its class (format.rs), which its type names.
        if !function || !g.same_for_functions() || self.class_object_tag(ty).is_some() {
            return work;
        }
        // What the trace of weak maps visits of a function's environment is told by its type, and
        // decides how its box in an interface value is held (`shared_dyn_box`).
        let refers = self.refers(ty);
        let mut ones = vec![(vec![], self.intern(TyKind::Unit))];
        if self.hir.any_impl().is_some() {
            let any = self.any_ty();
            ones.push((vec![any], any));
        }
        let throws = self.intern(TyKind::Never);
        for (params, ret) in ones {
            let one = self.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest: false,
            });
            if self.refers(one) == refers {
                return Work::Glue(g, one);
            }
        }
        work
    }
}

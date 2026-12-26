//! One glue for all function types. A function value is its code and its environment whatever it
//! takes and gives, so what copies, drops, prints or compares one, and what reads a member of one
//! held as `any`, is the same code for each type. A program that uses `any` has a table for every
//! function type it holds as one, with some 8 KB of such code each; the tables share it, under the
//! name of the first of a few types ([`Cx::functions_ones`]) that the trace of weak maps visits as it
//! visits the function: `() => void`, for most programs.
//!
//! What a value does where it lies (`Glue::of_value`: dropped, copied, handed over) doesn't depend on
//! what a trace visits, only how a box holds one does. So that glue is one for all types in every
//! program, and one more for the optional functions.

use velt_sema::hir::{TyId, TyKind};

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

    /// Is this glue of a function value where it lies, not of a box that holds one? It is the same
    /// for an optional function of every type too.
    fn of_value(self) -> bool {
        matches!(
            self,
            Glue::Drop
                | Glue::Clone
                | Glue::Share
                | Glue::Transfer
                | Glue::ManyCheck
                | Glue::ManyCheckStrict
                | Glue::ManyCheckScoped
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
        if self.mentions_ph(ty) {
            return work;
        }
        let optional = match *self.raw_kind(ty) {
            TyKind::FnPtr { .. } => None,
            TyKind::Option(e, n)
                if g.of_value() && matches!(self.raw_kind(e), TyKind::FnPtr { .. }) =>
            {
                Some(n)
            }
            _ => return work,
        };
        // A class's object prints as its class (format.rs), which its type names.
        if !g.same_for_functions() || self.class_object_tag(ty).is_some() {
            return work;
        }
        // What a trace visits of a function's environment is told by its type, and decides how its
        // box in an interface value is held (`shared_dyn_box`), but nothing of the value itself.
        let boxed = !g.of_value();
        let refers = boxed && self.refers(ty);
        for one in self.functions_ones() {
            if !boxed || self.refers(one) == refers {
                let one = match optional {
                    Some(n) => self.intern(TyKind::Option(one, n)),
                    None => one,
                };
                return Work::Glue(g, one);
            }
        }
        work
    }

    /// The types whose glue stands for that of all function types, in the order they are asked. What
    /// a type refers to is what the closures made at it hold, and those are told apart by what they
    /// throw too (boxing/cycles_keys.rs): where every error is an `Error`, a closure is of a type
    /// that throws one. No closure takes a `never`, so the last refers to nothing.
    fn functions_ones(&mut self) -> Vec<TyId> {
        let (unit, never) = (self.intern(TyKind::Unit), self.intern(TyKind::Never));
        let mut shapes = vec![(vec![], unit)];
        if self.hir.any_impl().is_some() {
            let any = self.any_ty();
            shapes.push((vec![any], any));
        }
        let mut of = vec![];
        for throws in [Some(never), self.hir.types().one_error] {
            of.extend(
                throws.into_iter().flat_map(|t| {
                    (shapes.iter()).map(move |(params, ret)| (params.clone(), *ret, t))
                }),
            );
        }
        of.push((vec![never], unit, never));
        (of.into_iter())
            .map(|(params, ret, throws)| {
                self.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest: false,
                })
            })
            .collect()
    }
}

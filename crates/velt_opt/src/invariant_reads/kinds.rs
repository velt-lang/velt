//! What the program's aggregates, externs and functions are to `invariant_reads`.

use velt_vir::simd::{Op, SimdCall};
use velt_vir::vir::{AggId, AggLayout, Callee, ExternFn, ExternId};

/// What an aggregate is to the reads here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A class object (`velt_vir::OBJECT_AGG_SUFFIX`).
    Object,
    /// The array header (`velt_vir::ARRAY_AGG_NAME`).
    Header,
    /// An `Atomic`, whose word other threads may store to.
    Atomic,
    Other,
}

/// What the program's aggregates and externs are to the pass, computed once.
pub(crate) struct Kinds {
    /// The [`Kind`] of every aggregate.
    pub(super) aggs: Vec<Kind>,
    /// Per extern: whether a call only computes values ([`computes_only`]).
    computes: Vec<bool>,
    /// The array header aggregate, if the program has arrays.
    pub(super) array: Option<AggId>,
    /// Per function: whether it is an append at an array's length (`append_versions`): a call
    /// that writes only the header it is given and the array's elements, after which the reads
    /// moved in front of the loop are made again (`front::reread_after`).
    appends: Vec<bool>,
    /// `velt_heap_alloc` and `velt_heap_free`, if the program declares them: a fresh object's
    /// address comes from the one, and the other takes it without keeping it (`fresh`).
    pub(super) alloc: Option<ExternId>,
    pub(super) free: Option<ExternId>,
}

impl Kinds {
    pub(crate) fn of(aggs: &[AggLayout], externs: &[ExternFn]) -> Kinds {
        let ext = |symbol: &str| {
            (externs.iter().position(|e| e.symbol == symbol)).map(|i| ExternId(i as u32))
        };
        Kinds {
            alloc: ext("velt_heap_alloc"),
            free: ext("velt_heap_free"),
            aggs: aggs
                .iter()
                .map(|a| match a.name.as_str() {
                    velt_vir::ARRAY_AGG_NAME => Kind::Header,
                    "Atomic" => Kind::Atomic,
                    n if n.ends_with(velt_vir::OBJECT_AGG_SUFFIX) => Kind::Object,
                    _ => Kind::Other,
                })
                .collect(),
            computes: externs.iter().map(computes_only).collect(),
            array: aggs
                .iter()
                .position(|a| a.name == velt_vir::ARRAY_AGG_NAME)
                .map(|i| AggId(i as u32)),
            appends: vec![],
        }
    }

    /// With the program's appends (`append_versions::appends`).
    pub(crate) fn with_appends(mut self, appends: Vec<bool>) -> Kinds {
        self.appends = appends;
        self
    }

    /// Whether a call of `callee` is an append, which the reads are made again after.
    pub(super) fn appends(&self, callee: &Callee) -> bool {
        matches!(callee, Callee::Func(f) if self.appends.get(f.0 as usize) == Some(&true))
    }

    pub(super) fn get(&self, id: AggId) -> Kind {
        self.aggs.get(id.0 as usize).copied().unwrap_or(Kind::Other)
    }

    /// Whether a call of `callee` only computes values.
    pub(super) fn computes(&self, callee: &Callee) -> bool {
        matches!(callee, Callee::Extern(id) if self.computes.get(id.0 as usize) == Some(&true))
    }
}

fn computes_only(ext: &ExternFn) -> bool {
    match SimdCall::of_symbol(&ext.symbol) {
        Some(SimdCall::Vector(_, op)) => {
            !matches!(op, Op::Store | Op::StorePartial | Op::LoadOptimistic)
        }
        Some(
            SimdCall::Mask(..)
            | SimdCall::Has(_)
            | SimdCall::OnArch(_)
            | SimdCall::CpuWord
            | SimdCall::CpuRequired
            | SimdCall::Cpuid
            | SimdCall::Xgetbv
            | SimdCall::Prefetch,
        ) => true,
        // A 256-bit operation writes its result through a pointer; the start-up hook's store of
        // the CPU's feature word is a store. A CPU extension's instruction stays where its
        // check put it.
        Some(SimdCall::Inst(_) | SimdCall::Arch(_) | SimdCall::Wide(..) | SimdCall::CpuWordSet)
        | None => false,
    }
}

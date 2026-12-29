//! What each function, method, constructor and named closure does to its caller beyond its
//! result, as inference decided it: what it throws (`throws` pass) and what it modifies
//! (ownership inference: a `this` or parameter passed `BorrowMut`). Captured once by the
//! snapshot so editors can show inferred facts the source does not spell out.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::display::Names;
use super::record::{Recorder, Target};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnInfo, FnKind, FnSource};
use crate::hir::{DefId, PassMode, TyId, TyKind};

/// What a function modifies (https://veltlang.com/docs/reference/memory/, "Mutation is inferred").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mutation {
    /// A method that modifies `this` (directly, through a field, a callee or a closure); never
    /// a constructor.
    pub this: bool,
    /// Parameters whose contents it modifies, in declaration order.
    pub params: Vec<String>,
}

impl Mutation {
    /// Does it modify anything its caller can see?
    pub fn any(&self) -> bool {
        self.this || !self.params.is_empty()
    }
}

/// The inferred effects of one function.
pub(crate) struct Effects {
    /// What it throws, spelled as source (`None`: nothing).
    pub throws: Option<String>,
    /// `None` for closures: their parameters are passed by a fixed convention (callbacks may
    /// modify what they receive), not inferred.
    pub mutation: Option<Mutation>,
}

/// What the functions a program's own files write or name are shown to throw, where that is not the
/// error type they have (`Names::errors`): with one for every function (`Ctx::common_error`) it would
/// say `throws Error` of one that throws nothing. A written clause as written; else what the body
/// throws for certain.
pub(crate) fn shown_errors(cx: &mut Ctx, rec: &Recorder) -> FxHashMap<DefId, Option<TyId>> {
    let own_files: FxHashSet<_> = (cx.modules.iter().filter(|m| !m.is_std))
        .map(|m| m.file)
        .collect();
    let named = (rec.refs.iter()).filter_map(|(at, t)| match t {
        Target::Def(d) if own_files.contains(&at.file) => Some(*d),
        _ => None,
    });
    let ids: FxHashSet<DefId> = named.chain(rec.closures.values().copied()).collect();
    let common = cx.common_error();
    let mut out = FxHashMap::default();
    for d in ids {
        let Some(f) = cx
            .try_fn(d)
            .filter(|f| f.throws.is_some() && f.throws == common)
        else {
            continue;
        };
        // One opened by rule, as a generator's, is no clause.
        let written = match f.source.get() {
            Some(FnSource::Decl(decl)) => decl.sig.throws.is_some(),
            Some(FnSource::Default(sig, _)) => sig.throws.is_some(),
            None => false,
        };
        let clause = f.declared_throws.filter(|t| written || t.written.is_some());
        let shown = match clause {
            Some(t) => t.written.or(t.ty),
            None => cx.certain_error(d),
        };
        out.insert(d, cx.canon_error(shown));
    }
    out
}

/// Effects of every function with a name in the source, by its declaring identifier (named
/// closures by the identifier of the variable they initialize, see `closures`).
pub(crate) fn capture(
    cx: &Ctx,
    names: &Names,
    closures: &FxHashMap<Span, DefId>,
) -> FxHashMap<Span, Effects> {
    let mut out = FxHashMap::default();
    for (i, info) in cx.info.iter().enumerate() {
        if let DefInfo::Fn(f) = info {
            if f.source.is_some() && f.name_span != Span::DUMMY {
                out.insert(f.name_span, effects(DefId(i as u32), f, names, true));
            }
        }
    }
    for (decl, d) in closures {
        if let Some(f) = cx.try_fn(*d) {
            out.insert(*decl, effects(*d, f, names, false));
        }
    }
    out
}

/// Effects of the function `d`, `f`.
fn effects(d: DefId, f: &FnInfo, names: &Names, inferred_modes: bool) -> Effects {
    let throws = names
        .thrown(d, f.throws)
        .filter(|t| !matches!(names.table.kind(*t), TyKind::Never))
        .map(|t| names.show_in(t, &f.generics.names));
    let mutation = inferred_modes.then(|| Mutation {
        // A constructor's `this` is the object it builds, not something its caller sees change.
        this: f.kind != FnKind::Ctor
            && f.this
                .as_ref()
                .is_some_and(|t| t.mode == PassMode::BorrowMut),
        params: f
            .params
            .iter()
            .filter(|p| p.mode == PassMode::BorrowMut)
            .map(|p| p.name.clone())
            .collect(),
    });
    Effects { throws, mutation }
}

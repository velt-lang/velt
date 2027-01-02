//! Whether the types a demand carries end: how deep one nests, and a type whose fields never do.

use rustc_hash::{FxHashMap, FxHashSet};

use super::MethodArgs;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::types::children;

/// How deeply what a function needs may nest its type parameters, and how deep the fields of a
/// type without one are followed before [`grows`] asks whether they end. A type may nest deeper
/// than this (#6891).
const MAX_DEPTH: u32 = 32;

/// Would the instances at `t` have no end: a type that nests a type parameter deeper and deeper,
/// or one that reaches a type whose fields never end (`crate::expansive_types`)? `depths` and
/// `finite` (types whose fields end) hold what is known.
pub(super) fn grows(
    cx: &mut Ctx,
    t: TyId,
    depths: &mut FxHashMap<TyId, u32>,
    finite: &mut FxHashSet<TyId>,
) -> bool {
    if cx.ty.mentions_param(t) {
        return depth(cx, t, depths) > MAX_DEPTH;
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut level = vec![t];
    let (mut deep, mut many) = (0, 1024);
    while !level.is_empty() {
        let mut next = vec![];
        for t in std::mem::take(&mut level) {
            if finite.contains(&t) || !seen.insert(t) {
                continue;
            }
            next.extend(parts(cx, t));
            // Fields that branch are many before they are deep.
            if seen.len() == many {
                many *= 2;
                if reaches_expansive(cx, &seen) {
                    return true;
                }
            }
        }
        deep += 1;
        if deep % MAX_DEPTH == 0 && reaches_expansive(cx, &seen) {
            return true;
        }
        level = next;
    }
    finite.extend(seen);
    false
}

/// How many levels of parts `t` has, an object type's fields among them; a type met again adds none. For a
/// type without a parameter that [`grows`] said ends.
fn levels(cx: &mut Ctx, t: TyId) -> u32 {
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let (mut level, mut deep) = (vec![t], 0);
    while !level.is_empty() {
        let mut next = vec![];
        for t in level {
            if seen.insert(t) {
                next.extend(parts(cx, t));
            }
        }
        (level, deep) = (next, deep + 1);
    }
    deep
}

/// What made the lists of type arguments that no call writes: a call of a generic method in a generic
/// function at a type made of its parameter gives a list for each that the function has, and so that one
/// may give the next. By list, the steps on its way that went deeper.
#[derive(Clone, Default)]
pub(crate) struct Lineage(FxHashMap<MethodArgs, FxHashSet<Step>>);

/// A need of a function or closure: what it needs, and at which type arguments.
pub(super) type Step = (DefId, DefId, Vec<TyId>);

impl Lineage {
    /// Is `list`, which `step` made of the list `of`, followed too? Not where the same step went deeper
    /// before on the way to `of`: that is a recursion that grows, whose lists have no end
    /// (`instantiation_cycles` reports it after this).
    pub(super) fn takes(
        &mut self,
        cx: &mut Ctx,
        list: &MethodArgs,
        from: Option<(MethodArgs, Step)>,
    ) -> bool {
        let Some((of, step)) = from else {
            self.0.entry(list.clone()).or_default();
            return true;
        };
        let mut steps = self.0.get(&of).cloned().unwrap_or_default();
        let deep = |cx: &mut Ctx, l: &MethodArgs| l.1.iter().map(|t| levels(cx, *t)).max();
        if deep(cx, list) > deep(cx, &of) && !steps.insert(step) {
            return false;
        }
        self.0.insert(list.clone(), steps);
        true
    }
}

/// Is one of `types` an instance of a type whose fields never end?
fn reaches_expansive(cx: &Ctx, types: &FxHashSet<TyId>) -> bool {
    let mut defs: FxHashSet<DefId> = FxHashSet::default();
    for t in types {
        if let TyKind::Adt(d, args) = cx.ty.kind(*t) {
            if !args.is_empty() {
                defs.insert(*d);
            }
        }
    }
    (defs.iter()).any(|d| crate::expansive_types::is_expansive(cx, *d))
}

/// The types `t` is made of, with an object type's fields.
fn parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let mut out = children(cx.ty.kind(t));
    if let TyKind::Adt(o, args) = cx.ty.kind(t).clone() {
        if cx.is_object_type(t) {
            let fields: Vec<TyId> = (cx.adt(o).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            out.extend(fields.into_iter().map(|f| match args.is_empty() {
                true => f,
                false => cx.subst(f, &args),
            }));
        }
    }
    out
}

/// How deeply `t` nests a type parameter (at most [`MAX_DEPTH`] + 1; 0 without one), an object
/// type through its fields; a type met again on the way (a recursive type) adds nothing. `memo`
/// holds what is known.
pub(crate) fn depth(cx: &mut Ctx, t: TyId, memo: &mut FxHashMap<TyId, u32>) -> u32 {
    if let Some(&d) = memo.get(&t) {
        return d;
    }
    memo.insert(t, 0);
    let mut most = 0;
    for k in parts(cx, t) {
        if cx.ty.mentions_param(k) {
            most = most.max(depth(cx, k, memo) + 1);
        }
        if most > MAX_DEPTH {
            break;
        }
    }
    memo.insert(t, most);
    most
}

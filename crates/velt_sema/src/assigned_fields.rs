//! Which object types have a field assigned anywhere (`Program::assigned_objects`): sharing such
//! a value must keep one object, while sharing an object type that is never changed in place may
//! copy it field by field (semantics stage 2, hir_encodings.md "Sharing").

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, Def, DefId, Expr, ExprKind as E, TyKind};
use crate::visit;

/// The definitions of every type whose field is the target of an assignment in some body.
pub(crate) fn assigned_objects(cx: &mut Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    // In a check by units, std's code the program has (`lazy_std::walks`), and the types of the
    // modules it loads (`lazy_std::defs_of`), asked before a definition is read (reading one
    // of std's unit decodes it): the rest never runs for the program, as lazy std doesn't load
    // it.
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        if let Some(objects) = cx.code_answer(d, |k| &k.written, |cx| written(cx, d)) {
            out.extend(objects.iter().copied());
        }
    }
    // `x[k] = v` in a generic body, at each instantiation (`Intrinsic::KeyWrite`).
    out.extend(cx.type_level.inline.written.iter().copied());
    // Anonymous object types are structural: `{ a: U }` at `U = string` and a written
    // `{ a: string }` are different defs holding the same values (`crate::anon`, and `velt_vir`
    // lays them out as one). Defs with the same field names must therefore agree, or the two
    // forms would be shared differently.
    let mut by_names: FxHashMap<Vec<String>, Vec<DefId>> = FxHashMap::default();
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        if let DefInfo::Adt(a) = &cx.info[i] {
            if a.kind == AdtKind::Anon {
                let names = a.fields.iter().map(|f| f.name.clone()).collect();
                by_names.entry(names).or_default().push(DefId(i as u32));
            }
        }
    }
    for group in by_names.values() {
        if group.iter().any(|d| out.contains(d)) {
            out.extend(group.iter().copied());
        }
    }
    out
}

/// The object types a field of which the body of function `d` assigns, if any.
pub(crate) fn written(cx: &Ctx, d: DefId) -> Option<Vec<DefId>> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let mut out = vec![];
    visit::exprs(&f.body.block, &mut |e: &Expr| {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            out.extend(written_object(cx, place));
        }
    });
    out.sort_unstable_by_key(|d| d.0);
    out.dedup();
    (!out.is_empty()).then_some(out)
}

/// Object type `d` has a field assigned by a setter made after [`assigned_objects`] ran (a
/// method setter of an upcast's implementation, `crate::iface_method_writes`): it joins
/// `Ctx::assigned_objects`, with the anonymous types of its field names (see above).
pub(crate) fn mark_assigned(cx: &mut Ctx, d: DefId) {
    if !cx.assigned_objects.insert(d) {
        return;
    }
    let names = |a: &crate::defs::AdtInfo<'_>| -> Vec<String> {
        a.fields.iter().map(|f| f.name.clone()).collect()
    };
    let Some(DefInfo::Adt(a)) = cx.info.get(d.0 as usize) else {
        return;
    };
    if a.kind != AdtKind::Anon {
        return;
    }
    let mine = names(a);
    let same: Vec<DefId> = (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT)
        .into_iter())
    .filter_map(|i| match &cx.info[i] {
        DefInfo::Adt(b) if b.kind == AdtKind::Anon && names(b) == mine => Some(DefId(i as u32)),
        _ => None,
    })
    .collect();
    cx.assigned_objects.extend(same);
}

/// The object type whose field `place` writes: directly (`x.f = …`) or a part of it held inline,
/// such as a tuple's element (`x.t[0] = …`, `x.t[1][0] = …`, also behind `!` or `as`:
/// `x.t![0] = …`), which changes the field's value.
fn written_object(cx: &Ctx, place: &Expr) -> Option<DefId> {
    let place = match &place.kind {
        E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) => {
            return written_object(cx, x)
        }
        _ => place,
    };
    let E::Field { base, .. } = &place.kind else {
        return None;
    };
    match cx.ty.kind(base.ty) {
        TyKind::Adt(d, _) => Some(*d),
        TyKind::Tuple(_) => written_object(cx, base),
        _ => None,
    }
}

//! What the lane analysis needs to know about places: their types, whether N places are N
//! consecutive fields of one aggregate, and whether two places may share bytes.

use velt_vir::vir::{AggLayout, Function, Local, Place, Proj, Rvalue, Stmt, Ty};

/// The type of `p`, if its projections are well formed.
pub(super) fn place_ty(aggs: &[AggLayout], func: &Function, p: &Place) -> Option<Ty> {
    let mut ty = func.locals.get(p.local.0 as usize)?.ty;
    for proj in &p.proj {
        ty = match (proj, ty) {
            (Proj::Field(n), Ty::Agg(id)) => aggs.get(id.0 as usize)?.fields.get(*n as usize)?.0,
            (Proj::Deref(t), Ty::Ptr) => *t,
            (Proj::Cast(id), _) => Ty::Agg(*id),
            _ => return None,
        };
    }
    Some(ty)
}

/// Where a place's bytes are: in the memory of a local (no pointer followed), or behind the
/// pointer that the projections up to the last `Deref` reach.
#[derive(Clone, Debug, PartialEq)]
enum Base<'a> {
    Local(u32),
    Pointer(u32, &'a [Proj]),
}

/// The bytes `[offset, offset + size)` of `base` that `p` names.
pub(super) struct Span<'a> {
    base: Base<'a>,
    offset: u64,
    size: u64,
}

pub(super) fn span<'a>(aggs: &[AggLayout], func: &Function, p: &'a Place) -> Option<Span<'a>> {
    let mut ty = func.locals.get(p.local.0 as usize)?.ty;
    let mut base = Base::Local(p.local.0);
    let mut offset = 0u64;
    for (i, proj) in p.proj.iter().enumerate() {
        match (proj, ty) {
            (Proj::Field(n), Ty::Agg(id)) => {
                let (t, off) = *aggs.get(id.0 as usize)?.fields.get(*n as usize)?;
                offset += u64::from(off);
                ty = t;
            }
            (Proj::Deref(t), Ty::Ptr) => {
                base = Base::Pointer(p.local.0, &p.proj[..i]);
                offset = 0;
                ty = *t;
            }
            (Proj::Cast(id), _) => ty = Ty::Agg(*id),
            _ => return None,
        }
    }
    let size = match ty {
        Ty::Agg(id) => u64::from(aggs.get(id.0 as usize)?.size),
        t => u64::from(t.scalar_size().unwrap_or(0)),
    };
    Some(Span { base, offset, size })
}

/// The local whose own memory `p` is in, and the bytes of it (offset, size); `None` for a place
/// behind a pointer.
pub(super) fn local_bytes(
    aggs: &[AggLayout],
    func: &Function,
    p: &Place,
) -> Option<(Local, u64, u64)> {
    match span(aggs, func, p)? {
        Span {
            base: Base::Local(l),
            offset,
            size,
        } => Some((Local(l), offset, size)),
        _ => None,
    }
}

/// Whether two places (`None`: not known) may share a byte. Two places behind different pointers
/// may (the pointers may be equal, or point into each other's objects); a place behind a pointer
/// and a local's own memory only when the local's address is taken (`taken`).
pub(super) fn may_overlap(taken: &[bool], a: &Option<Span>, b: &Option<Span>) -> bool {
    let (Some(x), Some(y)) = (a, b) else {
        return true;
    };
    let ranges = x.offset < y.offset + y.size && y.offset < x.offset + x.size;
    match (&x.base, &y.base) {
        (Base::Local(l), Base::Local(m)) => l == m && ranges,
        (Base::Pointer(..), Base::Pointer(..)) => x.base != y.base || ranges,
        (Base::Local(l), Base::Pointer(..)) | (Base::Pointer(..), Base::Local(l)) => {
            taken.get(*l as usize).copied().unwrap_or(true)
        }
    }
}

/// The places `p` reads a pointer from on its way: before each `Deref`, the place up to it.
pub(super) fn pointer_reads(p: &Place) -> impl Iterator<Item = Place> + '_ {
    (p.proj.iter().enumerate())
        .filter(|(_, proj)| matches!(proj, Proj::Deref(_)))
        .map(|(i, _)| Place {
            local: p.local,
            proj: p.proj[..i].to_vec(),
        })
}

/// Whether `p` is reached through a pointer, rather than being its local's own memory (an
/// alloca of this function).
pub(super) fn behind_pointer(p: &Place) -> bool {
    p.proj.iter().any(|x| matches!(x, Proj::Deref(_)))
}

/// Per local: its address is taken somewhere in `func` (`&l` or `&l.f…`), so a pointer may
/// reach its memory.
pub(super) fn address_taken(func: &Function) -> Vec<bool> {
    let mut taken = vec![false; func.locals.len()];
    for block in &func.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                if let Some(t) = taken.get_mut(p.local.0 as usize) {
                    *t = true;
                }
            }
        }
    }
    taken
}

/// When `places` are fields `k, k+1, …` (by offset) of one place, each of type `ty`: the field
/// index of the first and the aggregate's field count when the run covers all of its fields
/// (`Some(n)`), else `None` in the second slot.
pub(super) fn consecutive_fields(
    aggs: &[AggLayout],
    func: &Function,
    places: &[&Place],
    ty: Ty,
) -> Option<(u32, Option<usize>)> {
    let first = places.first()?;
    let (Some(Proj::Field(k0)), prefix) = (
        first.proj.last(),
        &first.proj[..first.proj.len().checked_sub(1)?],
    ) else {
        return None;
    };
    let parent = Place {
        local: first.local,
        proj: prefix.to_vec(),
    };
    let Ty::Agg(id) = place_ty(aggs, func, &parent)? else {
        return None;
    };
    let layout = aggs.get(id.0 as usize)?;
    let size = ty.scalar_size()?;
    let (_, off0) = *layout.fields.get(*k0 as usize)?;
    for (i, p) in places.iter().enumerate() {
        let k = *k0 + i as u32;
        let ok = p.local == first.local
            && p.proj.len() == first.proj.len()
            && p.proj[..prefix.len()] == *prefix
            && p.proj.last() == Some(&Proj::Field(k))
            && layout.fields.get(k as usize) == Some(&(ty, off0 + i as u32 * size));
        if !ok {
            return None;
        }
    }
    let whole = (*k0 == 0 && places.len() == layout.fields.len()).then_some(places.len());
    Some((*k0, whole))
}

/// The lane count of `layout` when it is an all-`f64` or all-`f32` aggregate of
/// [`super::MIN_LANES`] to 16 fields laid out back to back from offset 0 (a `Vec3`, an
/// eight-lane struct).
pub(super) fn float_lanes(layout: &AggLayout) -> Option<(Ty, usize)> {
    let (ty, _) = *layout.fields.first()?;
    let size = match ty {
        Ty::F64 | Ty::F32 => ty.scalar_size()?,
        _ => return None,
    };
    let n = layout.fields.len();
    let packed =
        (layout.fields.iter().enumerate()).all(|(i, &(t, off))| t == ty && off == i as u32 * size);
    ((super::MIN_LANES..=super::MAX_LANES).contains(&n) && packed).then_some((ty, n))
}

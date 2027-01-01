//! The unions of generic code at an instance's type arguments: the canonical type of a union def
//! applied to them (`Cx::canon_union`), and where each variant the generic body names lives in it
//! ([`VariantAt`]). A union with a `void` member (`R | Promise<R>` at `R = void`) is an option of
//! its other members.

use velt_sema::hir::{self, DefId, Nothing, TyId, TyKind};

use super::types::UNION_VIEW_VARIANT;
use super::{ice, Cx};

impl Cx<'_> {
    /// The canonical type of union def `d` at (canonical) `args` (velt_sema
    /// `anon_unions.rs`): with plain members only, the deduplicated members' union (sema's def of
    /// that member list, else a plain template for disjoint built-ins, otherwise the first
    /// type seen with it), or the single member itself. A
    /// `never` member is none: `E | A` at `E = never` is `A`, whatever `A` is, but for one that
    /// may be `undefined` (velt_sema `Ctx::canon_union`).
    pub(super) fn canon_union(&mut self, d: DefId, args: &[TyId]) -> Option<TyId> {
        let hir::Def::Enum(e) = self.hir.def(d) else {
            return None;
        };
        if !e.is_union {
            return None;
        }
        // A union view's variant (velt_sema `union_views.rs`) is no member: the unions of one
        // family each have it, with the same payload.
        let payloads: Vec<TyId> = (e.variants.iter())
            .filter(|v| v.name != UNION_VIEW_VARIANT)
            .map(|v| v.payload[0])
            .collect();
        // A union without type arguments is its own canonical type unless a member has another
        // (a field-only interface is its object type: `Mod<string> | string` is the union sema
        // made of `{ default: string } | string`, whose variants may be in another order).
        if args.is_empty() {
            // A union that reaches itself (`type Json = … | Json[]`) is itself while its members
            // are canonicalized; `canon` records the result when this returns.
            let me = self.intern(TyKind::Adt(d, vec![]));
            self.anon.memo.insert_new(me, me);
            if payloads.iter().all(|p| self.canon(*p) == *p) {
                let twin = self.union_twin(d, payloads)?;
                return Some(self.intern(TyKind::Adt(twin, vec![])));
            }
        }
        let named = payloads.len();
        let has_view = named != e.variants.len();
        let mut given: Vec<TyId> = vec![];
        for p in payloads {
            let m = self.subst_raw(p, args);
            let m = self.canon(m);
            if !self.is_never(m) {
                given.push(m);
            }
        }
        match given[..] {
            [] => return Some(self.intern(TyKind::Never)),
            [m] if named > 1 && !self.may_hold_undefined(m) => return Some(m),
            _ => {}
        }
        let mut members: Vec<TyId> = vec![];
        for m in given {
            let plain =
                !matches!(self.kind(m), TyKind::Option(..) | TyKind::Error) && !self.is_union(m);
            if !plain {
                return None;
            }
            if !members.contains(&m) {
                members.push(m);
            }
        }
        if members.len() == 1 {
            return Some(members[0]);
        }
        // A `void` member is the union's `undefined`, as sema has it.
        let void = |cx: &Self, m: TyId| matches!(cx.kind(m), TyKind::Unit);
        if members.iter().any(|&m| void(self, m)) {
            if self.hir.void_members_kept() {
                return None;
            }
            let mut rest: Vec<TyId> = vec![];
            for m in members {
                if !void(self, m) {
                    rest.push(m);
                }
            }
            rest.sort_by_key(|t| t.0);
            let inner = match rest[..] {
                [m] => m,
                // Sema made this instance's type where the program has one, and its union with it.
                _ => {
                    let u = self.concrete_union(&rest)?;
                    self.intern(TyKind::Adt(u, vec![]))
                }
            };
            return Some(self.intern(TyKind::Option(inner, Nothing::Undefined)));
        }
        members.sort_by_key(|t| t.0);
        if let Some(u) = self.concrete_union(&members) {
            return Some(self.intern(TyKind::Adt(u, vec![])));
        }
        if !has_view {
            if let Some(t) = self.builtin_union(&members) {
                return Some(t);
            }
        }
        let t = self.intern(TyKind::Adt(d, args.to_vec()));
        super::module_state::waves::wave_chose(
            "union",
            &members,
            self.anon.union_reps.contains_key(&members),
        );
        Some(*self.anon.union_reps.entry(members).or_insert(t))
    }

    /// Use sema's `canon_key` order even when no module spells the concrete union.
    /// The original definition can fix a tag (`number | U` puts number first), so
    /// apply a plain `T | U` to the ordered members. A value must fit at most one
    /// member: in particular, two numeric types can overlap.
    fn builtin_union(&mut self, members: &[TyId]) -> Option<TyId> {
        let mut ordered = [None; 4];
        for &m in members {
            let slot = match self.raw_kind(m) {
                TyKind::Bool => 0,
                TyKind::Str => 1,
                TyKind::Float(_) | TyKind::Int(_) => 2,
                TyKind::Adt(..) if self.is_bigint_type(m) => 3,
                _ => return None,
            };
            if ordered[slot].replace(m).is_some() {
                return None;
            }
        }
        let d = *self.hir.union_templates().get(&(members.len() as u32))?;
        if self.enum_def(d).variants.len() != members.len() {
            return None;
        }
        Some(self.intern(TyKind::Adt(d, ordered.into_iter().flatten().collect())))
    }

    /// Is `t` an option whose nothing is, or may be, `undefined`?
    fn may_hold_undefined(&self, t: TyId) -> bool {
        matches!(self.raw_kind(t), TyKind::Option(_, n) if n.has_undefined())
    }

    /// Another def sema made of the members `payloads` of the concrete union `d`, which stands for
    /// both (`hir::Program::union_shapes`): two function types written apart, `(x: string) => void`
    /// in `H<string>` and in a value given to it, are two types to sema until it knows what each
    /// throws, and so are the unions they are members of. A union with a view's variant and one
    /// without are not one type.
    fn union_twin(&mut self, d: DefId, mut payloads: Vec<TyId>) -> Option<DefId> {
        payloads.sort_by_key(|t| t.0);
        payloads.dedup();
        let twin = self.concrete_union(&payloads)?;
        let variants = |d: DefId| match self.hir.def(d) {
            hir::Def::Enum(e) => e.variants.len(),
            _ => 0,
        };
        (twin != d && variants(twin) == variants(d)).then_some(twin)
    }

    /// Where variant `variant` of the HIR union type `hir_ty` (of the current instance) lives in
    /// its canonical type `ty` (`canon_union`): another variant index, or the whole value when
    /// the union collapsed to that member. Unchanged for every other enum. A variant of a value
    /// that is no enum is the whole value: a union whose members erase to one type is that type
    /// (velt_sema `union_layouts`), its variants still written as variants.
    pub(super) fn union_variant(
        &mut self,
        hir_ty: TyId,
        targs: &[TyId],
        variant: u32,
        ty: TyId,
    ) -> VariantAt {
        if self.never_variant(hir_ty, targs, variant, ty) {
            return VariantAt::Never;
        }
        if let Some(at) = self.void_union_variant(hir_ty, targs, variant, ty) {
            return at;
        }
        let is_enum = match self.kind(ty) {
            TyKind::Adt(d, _) => matches!(self.hir.def(d), hir::Def::Enum(_)),
            TyKind::Result(..) => true,
            _ => false,
        };
        if !is_enum {
            return VariantAt::Whole;
        }
        let raw = self.subst_raw(hir_ty, targs);
        if raw == ty {
            return VariantAt::Index(variant);
        }
        let TyKind::Adt(d, args) = self.kind(raw) else {
            return VariantAt::Index(variant);
        };
        let payload = self.enum_def(d).variants[variant as usize].payload[0];
        let m = self.subst_raw(payload, &args);
        let m = self.canon(m);
        if m == ty {
            return VariantAt::Whole;
        }
        VariantAt::Index(self.member_index(m, ty))
    }

    /// Is the variant's member `never` in this instance, and so none of `ty`'s?
    fn never_variant(&mut self, hir_ty: TyId, targs: &[TyId], variant: u32, ty: TyId) -> bool {
        let raw = self.subst_raw(hir_ty, targs);
        let TyKind::Adt(d, args) = self.kind(raw) else {
            return false;
        };
        let payload = match self.hir.def(d) {
            hir::Def::Enum(e) if e.is_union && raw != ty => e.variants[variant as usize].payload[0],
            _ => return false,
        };
        let m = self.subst_raw(payload, &args);
        let m = self.canon(m);
        self.is_never(m)
    }

    /// Where the variant lives when `ty` is the option a union with a `void` member is
    /// (`canon_union`); `None` for any other union.
    fn void_union_variant(
        &mut self,
        hir_ty: TyId,
        targs: &[TyId],
        variant: u32,
        ty: TyId,
    ) -> Option<VariantAt> {
        let TyKind::Option(inner, _) = self.kind(ty) else {
            return None;
        };
        let raw = self.subst_raw(hir_ty, targs);
        let TyKind::Adt(d, args) = self.kind(raw) else {
            return None;
        };
        let hir::Def::Enum(e) = self.hir.def(d) else {
            return None;
        };
        let payloads: Vec<TyId> = e.variants.iter().map(|v| v.payload[0]).collect();
        let mut members = vec![];
        for p in payloads {
            let m = self.subst_raw(p, &args);
            members.push(self.canon(m));
        }
        let void = |cx: &Self, m: TyId| matches!(cx.kind(m), TyKind::Unit);
        if !members.iter().any(|&m| void(self, m)) {
            return None;
        }
        let m = members[variant as usize];
        Some(match m {
            m if void(self, m) => VariantAt::Nothing,
            m if m == inner => VariantAt::Present(None),
            m => VariantAt::Present(Some(self.member_index(m, inner))),
        })
    }

    /// The variant of canonical union `ty` that holds the (canonical) member `m`.
    fn member_index(&mut self, m: TyId, ty: TyId) -> u32 {
        let TyKind::Adt(cd, cargs) = self.kind(ty) else {
            ice("union variant of a non-union type")
        };
        let cps: Vec<TyId> = self
            .enum_def(cd)
            .variants
            .iter()
            .map(|v| v.payload[0])
            .collect();
        for (i, p) in cps.into_iter().enumerate() {
            let p = self.subst_raw(p, &cargs);
            if self.canon(p) == m {
                return i as u32;
            }
        }
        ice("union variant not in its canonical union")
    }
}

/// Where a generic union's variant lives in the canonical union (`Cx::union_variant`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VariantAt {
    Index(u32),
    /// The union collapsed to this member: the value itself.
    Whole,
    /// The union has a `void` member, which makes it an option (`Cx::canon_union`), and this is
    /// that member: the option holding nothing.
    Nothing,
    /// Another member of such a union: in the option's payload, a variant of the union there, or
    /// the payload itself (`None`).
    Present(Option<u32>),
    /// Its member is `never` here: no value is this variant.
    Never,
}

impl VariantAt {
    /// Where a [`VariantAt::Present`] variant lives in the option's payload.
    pub(super) fn in_payload(index: Option<u32>) -> VariantAt {
        index.map_or(VariantAt::Whole, VariantAt::Index)
    }
}

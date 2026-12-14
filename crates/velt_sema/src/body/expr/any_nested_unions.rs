//! A union of object types that a conversion of an `any` converts through the glue: the type of
//! a field, reached from the type written through fields that every value has (`v as Holder`
//! with `Holder { inner: X | Y }`). The glue converts an object of a member type itself to that
//! member, and an object of another type to the member its literal fields name, only where the
//! members' literal fields tell them apart (velt_vir `any_unbox_slow/union_literal_fields.rs`).
//! Where they don't, and no `any` can hold the type written, a type on the way or a member
//! (none is a type the program converts to `any`), every value throws the `TypeError`: the
//! conversion is refused, as the conversion of such a union itself is (`dynamic_members.rs`).
//! A union under an array, an optional field or another union is left alone: an empty array,
//! an absent field or another member converts. Which types the program converts to `any` is
//! the whole program's fact, so the refusal waits until every body is checked.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The unions found where the conversions are checked (`ObjectImpls::nested_unions`).
#[derive(Clone, Debug, Default)]
pub(crate) struct NestedUnions {
    pub sites: Vec<NestedUnion>,
}

/// One union whose members no run-time test tells apart, in the conversion of an `any` to
/// `target` at `span`.
#[derive(Clone, Debug)]
pub(crate) struct NestedUnion {
    pub union: TyId,
    /// The type written and the object types on the way to the union.
    pub path: Vec<TyId>,
    pub members: Vec<TyId>,
    pub target: TyId,
    pub span: Span,
}

impl FnCx<'_, '_> {
    /// The conversion of an `any` to `target` at `span`: note the unions on the way whose members
    /// no test tells apart (module docs).
    pub(super) fn note_nested_unions(&mut self, target: TyId, span: Span) {
        if !self.cx.is_object_type(target) {
            return;
        }
        let mut todo = vec![(target, vec![target])];
        let mut seen = FxHashSet::default();
        while let Some((t, path)) = todo.pop() {
            if !seen.insert(t) || seen.len() > 64 {
                continue;
            }
            for f in self.object_field_tys(t) {
                if let Some(ms) = self.cx.union_members(f) {
                    if self.untold_members(&ms) {
                        let site = NestedUnion {
                            union: f,
                            path: path.clone(),
                            members: ms,
                            target,
                            span,
                        };
                        self.cx.object_impls.nested_unions.sites.push(site);
                    }
                } else if self.cx.is_object_type(f) {
                    let mut p = path.clone();
                    p.push(f);
                    todo.push((f, p));
                }
            }
        }
    }

    /// The types of the fields of the object type `t`.
    fn object_field_tys(&mut self, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return vec![];
        };
        let tys: Vec<TyId> = (self.cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().map(|f| f.ty))
            .collect();
        tys.into_iter().map(|f| self.cx.subst(f, &args)).collect()
    }

    /// Are `members` two or more object types (no other member a value could pass) that the
    /// glue can't tell apart by their literal fields: one has none, or two share every literal
    /// they both have?
    fn untold_members(&mut self, members: &[TyId]) -> bool {
        if members.len() < 2 || !members.iter().all(|&m| self.cx.is_object_type(m)) {
            return false;
        }
        let mut fields = vec![];
        for &m in members {
            match self.literal_fields(m) {
                Some(fs) if !fs.is_empty() => fields.push(fs),
                _ => return true,
            }
        }
        for (i, mine) in fields.iter().enumerate() {
            for (j, other) in fields.iter().enumerate() {
                if i == j {
                    continue;
                }
                let apart = (mine.iter()).any(|(f, l)| other.iter().any(|(g, k)| g == f && k != l));
                if !apart {
                    return true;
                }
            }
        }
        false
    }
}

/// Refuse the conversions whose every value throws (module docs), once every body is checked.
pub(crate) fn check(cx: &mut Ctx) {
    // std's stage alone sees part of the program: its unit keeps the sites for the app's stage.
    if cx.units_stage == crate::units::Stage::Std {
        return;
    }
    let sites = std::mem::take(&mut cx.object_impls.nested_unions.sites);
    if sites.is_empty() {
        return;
    }
    let held = cx.dyn_reachable_types();
    let mut reported = FxHashSet::default();
    for s in sites {
        if s.path.iter().chain(&s.members).any(|t| held.contains(t)) {
            continue;
        }
        if !reported.insert((s.span.file, s.span.lo, s.span.hi, s.union)) {
            continue;
        }
        let (target, union) = (cx.display(s.target), cx.display(s.union));
        let d = Diagnostic::error(
            format!("converting an `any` to `{target}` is not supported yet (#924): no run-time test tells the members of `{union}` apart"),
            s.span,
        )
        .with_note("give each member a literal field with a value of its own (`kind: \"a\"`), or convert the field's value after testing it");
        cx.error(d);
    }
}

impl Ctx<'_> {
    /// The types a value converted to `any` holds anywhere: those converted, and their fields',
    /// elements', options' and union members' types.
    fn dyn_reachable_types(&mut self) -> FxHashSet<TyId> {
        let mut todo: Vec<TyId> = self.object_impls.seen.iter().copied().collect();
        let mut out = FxHashSet::default();
        while let Some(t) = todo.pop() {
            if !out.insert(t) {
                continue;
            }
            if let Some(ms) = self.union_members(t) {
                todo.extend(ms);
                continue;
            }
            match self.ty.kind(t).clone() {
                TyKind::Adt(d, args) => {
                    let tys: Vec<TyId> = (self.adt(d).into_iter())
                        .flat_map(|a| a.fields.iter().map(|f| f.ty))
                        .collect();
                    for f in tys {
                        todo.push(self.subst(f, &args));
                    }
                }
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Map(k, v) => todo.extend([k, v]),
                TyKind::Tuple(ts) => todo.extend(ts),
                _ => {}
            }
        }
        out
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    NestedUnions { sites }
    NestedUnion { union, path, members, target, span }
}

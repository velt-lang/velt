//! The object types whose objects keep the keys their type lacks (#5360,
//! `hir::Program::extra_keys`): Node's object keeps every key it was given, and a Velt object
//! type has the fields it declares, so an object a conversion from `any` builds (`v as T`, a
//! typed parameter given an `any`, the `{} as D` record's) keeps the source's other keys in a
//! hidden field of its own (velt_vir `extra_keys.rs`, std/lang/hooks/extra_keys.velt). The types
//! are those the program's conversions target, a generic one's as each site instantiating it
//! makes it, or a call or write through `any` does (`any_iface_sites::taken`), and the object types of their fields, which the same conversion fills (to the depth
//! a fill goes, velt_vir `any_record::FILL_DEPTH`). A type is one only where a value the program holds as `any`, or
//! writes through one, may have a key it lacks (`any_iface_sites::key_sources`). So are the types
//! of the objects a view adds a field to (`crate::view_refusal`, #5791), those the program writes
//! such a key to through `(o as any).k` ([`named`]), and those of the copies of class instances whose
//! types hide keys (`object_copies::whole_copies`, #6860). A program with none has the slot nowhere.

pub(crate) mod named;

use crate::units::asked::Question;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::taken::Targets;
use crate::any_iface_sites::{key_sources, KeySources};
use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Def, DefId, DynMember, DynMemberKind, Expr, ExprKind as E, FnDef, LocalId, ThisUse,
    TyId, TyKind, TyOp,
};
use crate::key_order::{plan_parts, PlanPart};
use crate::visit_ref;

pub(crate) mod alike;

/// How deep the fields of a target are followed: velt_vir's `FILL_DEPTH`.
const FILL_DEPTH: u32 = 4;

/// May a conversion the program's live code makes, to one of `targets`, build an object with keys
/// its type lacks, from what live code, std's included, holds as `any` (`held`) and the keys it
/// writes through one (`written`)? `keyed`: live code has a record or a map.
pub(crate) fn may_exceed(
    cx: &mut Ctx,
    targets: Targets,
    held: Vec<TyId>,
    written: &[Option<String>],
    keyed: bool,
) -> bool {
    let sources = KeySources::live(cx, held, written, keyed);
    // A target known per instantiation may be a type without the keys.
    let generic = targets.types.iter().any(|&t| cx.has_type_params(t));
    (generic && sources.any_key())
        || (targets_of(cx, targets).into_iter()).any(|d| sources.may_exceed(cx, d))
}

/// The types of [`may_exceed`]'s `targets` whose objects may have such keys: with one known per
/// instantiation, every type of the program's that can keep them.
pub(crate) fn keepers(
    cx: &mut Ctx,
    mut targets: Targets,
    held: Vec<TyId>,
    written: &[Option<String>],
    keyed: bool,
) -> FxHashSet<DefId> {
    let sources = KeySources::live(cx, held, written, keyed);
    targets.any |= targets.types.iter().any(|&t| cx.has_type_params(t));
    let all = targets_of(cx, targets).into_iter();
    let mut all: FxHashSet<DefId> = all.filter(|&d| sources.may_exceed(cx, d)).collect();
    all.extend(whole(cx));
    with_spreads(cx, all).0
}

/// The types of the copies of class instances whose types hide keys, and those that take the keys
/// ([`with_spreads`]).
pub(crate) fn whole_keepers(cx: &mut Ctx) -> FxHashSet<DefId> {
    let all = whole(cx).into_iter().collect();
    with_spreads(cx, all).0
}

fn whole(cx: &Ctx) -> Vec<DefId> {
    let def = |&t: &TyId| match cx.ty.kind(t) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    };
    cx.whole.to.iter().filter_map(def).collect()
}

/// [`keepers`] of `targets`, and the types of the objects the program writes such a key to or a view
/// adds one to ([`extended`]).
pub(crate) fn own_keepers(
    cx: &mut Ctx,
    targets: Targets,
    held: Vec<TyId>,
    written: &[Option<String>],
    keyed: bool,
) -> FxHashSet<DefId> {
    let mut own = match targets.types.is_empty() {
        true => FxHashSet::default(),
        false => keepers(cx, targets, held, written, keyed),
    };
    let views = cx.object_impls.views.extended.clone();
    own.extend(extended(cx));
    cx.object_impls.views.extended = views;
    with_spreads(cx, own).0
}

/// The twin `readonly::erase` gives `d`, also one holding read-only arrays.
pub(crate) fn twin_of(cx: &Ctx, d: DefId) -> Option<DefId> {
    let t = cx.readonly_twins.get(&d).map(|t| t.0);
    let t = t.map(|t| cx.array_twins.get(&t).copied().unwrap_or(t));
    t.or_else(|| cx.array_twins.get(&d).copied())
}

/// The types `keepers`, and those with the fields of one that may be seen at `never` as the same
/// object (`Arms<string, any>` as an `Arms<never, any>`, `Ctx::never_seen`): the two are laid out
/// alike, though one may be an object type of its own with the same fields.
fn with_never(cx: &Ctx, mut keepers: FxHashSet<DefId>) -> FxHashSet<DefId> {
    let names = |d: DefId| -> Option<Vec<&str>> {
        let a = cx.adt(d).filter(|a| a.kind != AdtKind::Class)?;
        Some(a.fields.iter().map(|f| f.name.as_str()).collect())
    };
    let kept: FxHashSet<Vec<&str>> = keepers.iter().filter_map(|&d| names(d)).collect();
    let seen = (cx.never_seen.iter()).filter_map(|&d| names(d));
    let alike: FxHashSet<Vec<&str>> = seen.filter(|n| kept.contains(n)).collect();
    if !alike.is_empty() {
        let defs = (0..cx.info.len() as u32).map(DefId);
        keepers
            .extend(defs.filter(|&d| keeps(cx, d) && names(d).is_some_and(|n| alike.contains(&n))));
    }
    keepers
}

/// The types `keepers`, and those of the objects the program spreads one of them into (`{ ...t }`,
/// `const { a, ...rest } = t`), which take its keys (`SpreadLit::kept`); with each, those that are
/// one with it once lowered ([`alike`]). And those among them that are such a result or a source of
/// one.
fn with_spreads(
    cx: &mut Ctx,
    mut keepers: FxHashSet<DefId>,
) -> (FxHashSet<DefId>, FxHashSet<DefId>) {
    if keepers.is_empty() {
        return Default::default();
    }
    // Each spread's result, and its sources.
    let mut spreads: Vec<(DefId, Vec<DefId>)> = vec![];
    // By units, those of the std code the program reaches: reading the others decodes them.
    for d in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        visit_ref::def_exprs(cx, DefId(d as u32), &mut |e: &Expr| {
            if let E::AdtLit { def, spread, .. } = &e.kind {
                let kept = spread.as_deref().map_or(&[][..], |s| &*s.kept);
                let into = [Some(*def), twin_of(cx, *def)].into_iter().flatten();
                for d in into.filter(|d| !kept.is_empty() && keeps(cx, *d)) {
                    spreads.push((d, crate::key_order::plan_sources(kept).collect()));
                }
            }
        });
    }
    // And those of generic code, by instantiation.
    for (from, to) in cx.whole.generic_kept() {
        if let TyKind::Adt(d, _) = *cx.ty.kind(to) {
            let into = [Some(d), twin_of(cx, d)].into_iter().flatten();
            spreads.extend(into.filter(|d| keeps(cx, *d)).map(|d| (d, vec![from])));
        }
    }
    let mut alike = alike::Alike::new(cx);
    let mut todo: Vec<DefId> = keepers.iter().copied().collect();
    loop {
        while let Some(d) = todo.pop() {
            let new = alike.of(cx, d);
            todo.extend(new.into_iter().filter(|&d| keepers.insert(d)));
        }
        for (d, from) in &spreads {
            let has = |s: &DefId| {
                keepers.contains(s) || twin_of(cx, *s).is_some_and(|t| keepers.contains(&t))
            };
            if from.iter().any(has) && keepers.insert(*d) {
                todo.push(*d);
            }
        }
        if !todo.is_empty() {
            continue;
        }
        let ends = (spreads.into_iter()).flat_map(|(d, from)| {
            let twins: Vec<DefId> = from.iter().filter_map(|&s| twin_of(cx, s)).collect();
            from.into_iter().chain(twins).chain([d])
        });
        let mut spread: FxHashSet<DefId> = ends.filter(|d| keepers.contains(d)).collect();
        let mut alike = alike::Alike::new(cx);
        for d in spread.iter().copied().collect::<Vec<_>>() {
            spread.extend(alike.of(cx, d));
        }
        return (keepers, spread);
    }
}

/// The object types of the program that can keep extra keys ([`keeps`]).
fn program_objects(cx: &Ctx) -> Vec<DefId> {
    let mut defs = cx.types_asked(Question::Pass);
    defs.retain(|&d| keeps(cx, d));
    defs
}

/// May a conversion of an `any` to `t` build an object whose type keeps extra keys: an object
/// type, a type known per instantiation, or one holding either (an option, an array, a union)?
pub(crate) fn may_keep(cx: &Ctx, t: TyId) -> bool {
    let mut seen = FxHashSet::default();
    may_keep_in(cx, t, &mut seen)
}

fn may_keep_in(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) || seen.len() > 256 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Param(_) | TyKind::Op(TyOp::Intersect, _) => true,
        TyKind::Adt(d, _) if keeps(cx, d) => true,
        TyKind::Adt(d, _) => key_sources::payloads(cx, d)
            .into_iter()
            .any(|p| may_keep_in(cx, p, seen)),
        TyKind::Array(e) | TyKind::Option(e, _) => may_keep_in(cx, e, seen),
        _ => false,
    }
}

/// The types an `any` converted to `t` (an option, an array, a union) may build: its payloads,
/// elements and members, with `t`'s arguments.
fn members(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    match cx.ty.kind(t).clone() {
        TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
        TyKind::Adt(d, args) => {
            let payloads: Vec<TyId> = key_sources::payloads(cx, d);
            payloads
                .into_iter()
                .map(|p| match args.is_empty() {
                    true => p,
                    false => cx.subst(p, &args),
                })
                .collect()
        }
        _ => vec![],
    }
}

/// May a value of the struct `d` be copied as plain bits (`Ctx::is_copy`), for some type
/// arguments? Ownership has let such copies be made without a share of what the value holds, so
/// it can hold no reference to a source.
fn may_be_bits(cx: &Ctx, d: DefId, depth: u32) -> bool {
    let bits = |t: TyId| match cx.ty.kind(t) {
        TyKind::Str
        | TyKind::Array(_)
        | TyKind::Map(..)
        | TyKind::Promise(..)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Dyn(..)
        | TyKind::Shared(_) => false,
        TyKind::Adt(d, _) => match cx.adt(*d) {
            Some(a) => a.kind == AdtKind::Struct && (depth >= 32 || may_be_bits(cx, *d, depth + 1)),
            None => true,
        },
        _ => true,
    };
    cx.adt(d)
        .is_some_and(|a| a.fields.iter().all(|f| bits(f.ty)))
}

/// Is `d` an object type of the program's (an anonymous one, a field-only interface's, a
/// `struct` that is never copied as plain bits), not a class, whose objects can keep extra keys?
/// An object literal whose methods use `this` is one too, though its hidden type is a class.
pub(crate) fn keeps(cx: &Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let object = a.kind == AdtKind::Anon
        || (a.kind == AdtKind::Struct && !may_be_bits(cx, d, 0))
        || (a.kind == AdtKind::Class && cx.literal_structs.contains(&d))
        || cx.field_only_of.contains_key(&d);
    object
        && (!a.fields.is_empty() || a.kind == AdtKind::Anon)
        && !crate::any_iface_sites::std_def(cx, d)
        && !(a.fields.iter()).any(|f| f.name.starts_with('#'))
}

/// Is `d` a class (not an object literal's), whose instances can keep a key a view adds to them
/// ([`extended`])? The field that holds them comes after all others, a base class of std's included. Not a
/// record, which has any key.
pub(crate) fn class_keeps(cx: &Ctx, d: DefId) -> bool {
    !cx.literal_structs.contains(&d)
        && cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
        && cx.prelude_adt("Record") != Some(d)
}

/// The names of the classes among `types`, which a view adds a field to, and of those that extend
/// them (`Views::added_classes`).
pub(crate) fn added_classes(cx: &Ctx, types: &[TyId]) -> Vec<String> {
    let classes = types.iter().filter_map(|&t| cx.class_of(t).map(|c| c.0));
    let classes: Vec<DefId> = classes.filter(|&d| class_keeps(cx, d)).collect();
    if classes.is_empty() {
        return vec![];
    }
    let below = crate::ownership::subclass_map(cx);
    let all = classes.iter().flat_map(|d| {
        let below = below.get(d).into_iter().flatten().copied();
        std::iter::once(*d).chain(below)
    });
    let names = all.filter_map(|d| cx.adt(d).map(|a| a.qual_name.clone()));
    let mut out: Vec<String> = names.collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Ctx<'_> {
    /// May a view add a field to an instance of class `d` ([`added_classes`])? A `no` is noted: the
    /// round may find that one does (`crate::view_refusal::early`).
    #[track_caller]
    pub(crate) fn may_gain_field(&self, d: DefId) -> bool {
        let may = self.gains_field(d);
        if !may {
            let who = std::panic::Location::caller();
            crate::view_refusal::early::told_no_field(self, d, who);
        }
        may
    }

    /// May a view add a field to an instance of class `d`, or of one that extends it? A `no` is noted, for
    /// all of them.
    #[track_caller]
    pub(crate) fn may_be_given_keys(&self, d: DefId) -> bool {
        let some = !self.object_impls.views.added_classes.is_empty();
        let may = some
            && (self.gains_field(d)
                || (crate::ownership::subclasses_now(self, d).into_iter())
                    .any(|s| self.gains_field(s)));
        if !may {
            let who = std::panic::Location::caller();
            crate::view_refusal::early::told_no_field_below(self, d, who);
        }
        may
    }

    /// [`Self::may_gain_field`], for who leaves the noting to others.
    pub(crate) fn gains_field(&self, d: DefId) -> bool {
        let names = &self.object_impls.views.added_classes;
        !names.is_empty()
            && (self.adt(d)).is_some_and(|a| names.binary_search(&a.qual_name).is_ok())
    }

    /// May an object of type `d` have keys its type lacks that a spread of it copies? A class's
    /// instance where no class extends it: the copy has the fields of the type written.
    #[track_caller]
    pub(crate) fn spreads_extra_keys(&self, d: DefId) -> bool {
        may_get_keys(self, d)
            || self.may_gain_field(d) && crate::ownership::subclasses_now(self, d).is_empty()
    }
}

/// May an object of type `d` have keys the type lacks: one that [`keeps`] them, or one a write that
/// names it gives one ([`named`]): also a function with properties, and an object literal with hidden
/// fields of its methods (`#call go`)?
pub(crate) fn may_get_keys(cx: &Ctx, d: DefId) -> bool {
    keeps(cx, d) || named::callable(cx, d) || cx.literal_structs.contains(&d)
}

/// The object types a conversion to one of `targets` builds: those that can keep extra keys
/// ([`keeps`]) among them and their fields, every one of the program's where any may be.
fn targets_of(cx: &mut Ctx, targets: Targets) -> Vec<DefId> {
    if targets.any {
        return program_objects(cx);
    }
    let mut out: Vec<DefId> = vec![];
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut todo: Vec<(TyId, u32)> = targets.types.into_iter().map(|t| (t, 0)).collect();
    while let Some((t, depth)) = todo.pop() {
        if depth > FILL_DEPTH || !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, args) if keeps(cx, d) => {
                if !out.contains(&d) {
                    out.push(d);
                }
                let fields: Vec<TyId> = (key_sources::fields(cx, d).into_iter())
                    .map(|(_, t)| t)
                    .collect();
                for f in fields {
                    let f = match args.is_empty() {
                        true => f,
                        false => cx.subst(f, &args),
                    };
                    todo.push((f, depth + 1));
                }
            }
            _ => {
                let parts = members(cx, t);
                todo.extend(parts.into_iter().map(|c| (c, depth)));
            }
        }
    }
    out
}

/// The object types whose objects keep the keys their type lacks (module docs), sorted, and the
/// object types held as `any` they may be converted from. Nothing in a program whose own code
/// converts no `any` to an object type, or holds no value as `any` that has a key such a type
/// lacks. Into `extended`, those whose objects keep them in a program with proxies too, where an
/// object a conversion gives is a view of the source.
pub(crate) fn program_types(
    cx: &mut Ctx,
    demanded: &velt_common::hook_demand::HookSet,
    extended: &mut Vec<DefId>,
) -> (Vec<DefId>, Vec<TyId>) {
    let from = velt_common::std_hooks::hook_index::extra_from;
    if !demanded.contains(from) || cx.any.is_none() {
        return Default::default();
    }
    let mut keep = |cx: &mut Ctx, t: TyId| may_keep(cx, t);
    let (targets, sources) = crate::any_iface_sites::conversions_and_keys(cx, &mut keep);
    let mut out = targets_of(cx, targets);
    out.retain(|&d| sources.may_exceed(cx, d));
    out.extend(&*extended);
    if out.is_empty() {
        return Default::default();
    }
    let all = with_never(cx, out.into_iter().collect());
    let (all, spread) = with_spreads(cx, all);
    out = all.into_iter().collect();
    // A spread reads a view's keys (velt_vir `spread_source.rs`) into an object of its own.
    extended.extend(spread);
    extended.sort_unstable();
    extended.dedup();
    out.sort_unstable();
    out.dedup();
    let mut objects = cx.whole.objects.clone();
    let others = sources.objects.into_iter();
    objects.extend(others.filter(|t| !cx.whole.objects.contains(t)));
    (out, objects)
}

fn field_names(cx: &Ctx, d: DefId) -> Vec<String> {
    (cx.adt(d).into_iter())
        .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
        .collect()
}

/// The definitions of the object types and classes that a view adds a field to (`Views::extended`)
/// or a write that names the object does ([`named`]), and of the copies of class instances whose types
/// hide keys (`object_copies::whole_copies`), with every one that is the same type once lowered, and
/// every subclass, sorted.
pub(crate) fn extended(cx: &mut Ctx) -> Vec<DefId> {
    let mut types = std::mem::take(&mut cx.object_impls.views.extended);
    types.extend(named::objects(cx));
    types.extend(&cx.whole.to);
    let mut out: Vec<DefId> = vec![];
    if types.is_empty() {
        return out;
    }
    // The types that can keep keys, by the names of their fields.
    let mut alike: FxHashMap<Vec<String>, Vec<DefId>> = FxHashMap::default();
    // Of std's unit, those of the modules the program loads (reading another one decodes it).
    crate::body::lazy_std::prepare_walk(cx);
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        if may_get_keys(cx, d) {
            alike.entry(field_names(cx, d)).or_default().push(d);
        }
    }
    let mut below = None;
    for t in types {
        let TyKind::Adt(own, args) = cx.ty.kind(t).clone() else {
            continue;
        };
        out.push(own);
        // An instance of a class may be one of a class that extends it.
        if class_keeps(cx, own) {
            let below = below.get_or_insert_with(|| crate::ownership::subclass_map(cx));
            out.extend(below.get(&own).into_iter().flatten());
            continue;
        }
        for &d in alike.get(&field_names(cx, own)).into_iter().flatten() {
            // `D<number>` is lowered as the shape `{ a: T }` at `number`, or as `{ a: number }`.
            if d == own {
                continue;
            }
            let Some(other) = instance_like(cx, d, (own, &args)) else {
                continue;
            };
            if cx.one_type(other, t) {
                out.push(d);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The instance of object type `d` whose fields are of the types those of `own` have at `args`, which
/// has fields of the same names: a shape names its type parameters in the order its fields do.
fn instance_like(cx: &mut Ctx, d: DefId, (own, args): (DefId, &[TyId])) -> Option<TyId> {
    let params = cx.adt(d)?.generics.names.len();
    let mut given: Vec<Option<TyId>> = vec![None; params];
    if params > 0 {
        let of = |cx: &Ctx, d: DefId| -> Option<Vec<TyId>> {
            Some(cx.adt(d)?.fields.iter().map(|f| f.ty).collect())
        };
        for (p, t) in of(cx, d)?.into_iter().zip(of(cx, own)?) {
            let t = cx.subst(t, args);
            bind(cx, p, t, &mut given, 0);
        }
    }
    // One no field has: at its own place.
    let given = (given.into_iter().enumerate()).map(|(i, g)| g.or(args.get(i).copied()));
    let given = given.collect::<Option<Vec<TyId>>>()?;
    Some(cx.ty.intern(TyKind::Adt(d, given)))
}

/// Gives each type parameter in `p` the type `t` has in its place.
fn bind(cx: &Ctx, p: TyId, t: TyId, given: &mut [Option<TyId>], depth: u32) {
    if let TyKind::Param(i) = *cx.ty.kind(p) {
        if let Some(slot) = given.get_mut(i as usize) {
            slot.get_or_insert(t);
        }
        return;
    }
    let (ps, ts) = (
        crate::types::contents(cx.ty.kind(p)),
        crate::types::contents(cx.ty.kind(t)),
    );
    if depth < 16 && ps.len() == ts.len() {
        for (p, t) in ps.into_iter().zip(ts) {
            bind(cx, p, t, given, depth + 1);
        }
    }
}

/// `hir::Program::source_members`, of `members` (`Program::dyn_members`) in a program whose types
/// `keepers` keep extra keys.
pub(crate) fn source_members(
    cx: &Ctx,
    members: &FxHashMap<DefId, Vec<DynMember>>,
    keepers: &[DefId],
) -> Vec<(DefId, ThisUse)> {
    let mut out: Vec<(DefId, ThisUse)> = vec![];
    for (&d, ms) in members {
        if crate::any_iface_sites::std_def(cx, d) {
            continue;
        }
        for m in ms {
            match (m.kind, this_use(cx, m.def, keepers)) {
                (DynMemberKind::Getter, uses) => out.push((m.def, uses)),
                (DynMemberKind::Setter, _) => out.push((m.def, ThisUse::Yes)),
                (DynMemberKind::Method, uses) if uses != ThisUse::No => out.push((m.def, uses)),
                _ => {}
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// How the code of the method or accessor `f` uses its object, its first parameter.
fn this_use(cx: &Ctx, f: DefId, keepers: &[DefId]) -> ThisUse {
    const THIS: LocalId = LocalId(0);
    /// `fields`: the names of its fields read or written. `seen`: how often it is named.
    struct This<'c, 'a> {
        cx: &'c Ctx<'a>,
        fields: Vec<String>,
        seen: usize,
        captured: bool,
    }
    impl This<'_, '_> {
        /// The name of the object's field that `e` is.
        fn field(&self, e: &Expr) -> Option<String> {
            let E::Field { base, index, .. } = &e.kind else {
                return None;
            };
            if !matches!(base.kind, E::Local(THIS, _)) {
                return None;
            }
            let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
                return None;
            };
            let f = self.cx.adt(*d)?.fields.get(*index as usize)?;
            Some(f.name.clone())
        }
    }
    impl visit_ref::Visit for This<'_, '_> {
        fn local(&mut self, l: LocalId) {
            self.seen += usize::from(l == THIS);
        }
        fn expr(&mut self, e: &Expr) {
            if let Some(name) = self.field(e) {
                self.fields.push(name);
            }
            // A closure's captures are its own: one of the object uses it.
            if let E::Closure(c) = &e.kind {
                self.captured |=
                    fn_def(self.cx, *c).is_none_or(|c| c.captures.iter().any(|k| k.outer == THIS));
            }
        }
    }
    fn fn_def<'c>(cx: &'c Ctx, d: DefId) -> Option<&'c FnDef> {
        match cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) => Some(f),
            _ => None,
        }
    }
    let Some(f) = fn_def(cx, f) else {
        return ThisUse::Yes;
    };
    let mut v = This {
        cx,
        fields: vec![],
        seen: 0,
        captured: false,
    };
    visit_ref::block(&f.body.block, &mut v);
    let kept = |name: &String| {
        (keepers.iter()).all(|&d| {
            cx.adt(d)
                .is_some_and(|a| a.fields.iter().all(|f| f.name != *name))
        })
    };
    match v.seen {
        _ if v.captured => ThisUse::Yes,
        0 => ThisUse::No,
        n if n == v.fields.len() && v.fields.iter().all(kept) => ThisUse::KeptKeys,
        _ => ThisUse::Yes,
    }
}

/// The fields, of the `n` of a spread literal with the parts `kept` (`SpreadLit::kept`), that a key
/// some source keeps may be the value of: those the source's type lacks, given no value after it.
pub fn claimable(kept: &[u32], n: u32) -> Vec<u32> {
    let mut claimed: Vec<u32> = vec![];
    for p in plan_parts(kept) {
        match p {
            PlanPart::Source { pairs, .. } => {
                claimed.extend((0..n).filter(|i| pairs.iter().all(|p| p[0] != *i)));
            }
            PlanPart::Key(i) => claimed.retain(|c| *c != i),
            PlanPart::Proxy { .. } => {}
        }
    }
    claimed.sort_unstable();
    claimed.dedup();
    claimed
}

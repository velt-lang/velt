//! The object types whose objects keep the keys their type lacks (#5360,
//! `hir::Program::extra_keys`): Node's object keeps every key it was given, and a Velt object
//! type has the fields it declares, so an object a conversion from `any` builds (`v as T`, a
//! typed parameter given an `any`, the `{} as D` record's) keeps the source's other keys in a
//! hidden field of its own (velt_vir `extra_keys.rs`, std/lang/hooks/extra_keys.velt). The types
//! are those the program's conversions target, a generic one's as each site instantiating it
//! makes it, or a call or write through `any` does (`any_iface_sites::taken`), and the object types of their fields, which the same conversion fills (to the depth
//! a fill goes, velt_vir `any_record::FILL_DEPTH`). A type is one only where a value the program holds as `any`, or
//! writes through one, may have a key it lacks (`any_iface_sites::key_sources`). A program with
//! none has the slot nowhere.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::any_iface_sites::taken::Targets;
use crate::any_iface_sites::{key_sources, KeySources};
use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Def, DefId, DynMember, DynMemberKind, Expr, ExprKind as E, FnDef, LocalId, ThisUse,
    TyId, TyKind, TyOp,
};
use crate::visit_ref;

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
    if std::env::var_os("PLANA").is_some() {
        return true;
    }
    let sources = KeySources::live(cx, held, written, keyed);
    // A target known per instantiation may be a type without the keys.
    let generic = targets.types.iter().any(|&t| cx.has_type_params(t));
    (generic && sources.any_key())
        || (targets_of(cx, targets).into_iter()).any(|d| sources.may_exceed(cx, d))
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
fn keeps(cx: &Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let object = a.kind == AdtKind::Anon
        || (a.kind == AdtKind::Struct && !may_be_bits(cx, d, 0))
        || cx.field_only_of.contains_key(&d);
    object
        && !a.fields.is_empty()
        && !crate::any_iface_sites::std_def(cx, d)
        && !(a.fields.iter()).any(|f| f.name.starts_with('#'))
}

/// The object types a conversion to one of `targets` builds: those that can keep extra keys
/// ([`keeps`]) among them and their fields, every one of the program's where any may be.
fn targets_of(cx: &mut Ctx, targets: Targets) -> Vec<DefId> {
    if targets.any {
        let defs = (0..cx.info.len() as u32).map(DefId);
        return defs.filter(|&d| keeps(cx, d)).collect();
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
/// lacks.
pub(crate) fn program_types(
    cx: &mut Ctx,
    demanded: &velt_common::hook_demand::HookSet,
) -> (Vec<DefId>, Vec<TyId>) {
    let from = velt_common::std_hooks::hook_index::extra_from;
    if !demanded.contains(from) || cx.any.is_none() {
        return Default::default();
    }
    let mut keep = |cx: &mut Ctx, t: TyId| may_keep(cx, t);
    let (targets, sources) = crate::any_iface_sites::conversions_and_keys(cx, &mut keep);
    let any_all = targets.any;
    let mut out = targets_of(cx, targets);
    if std::env::var_os("PLANA").is_some() {
        plan_a(cx, &out, any_all, &sources);
    }
    out.retain(|&d| sources.may_exceed(cx, d));
    if out.is_empty() {
        return Default::default();
    }
    out.sort_unstable();
    (out, sources.objects)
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

fn plan_a(cx: &mut Ctx, targets: &[DefId], any_all: bool, sources: &KeySources) {
    struct W<'c, 'a> {
        cx: &'c Ctx<'a>,
        out: Vec<(DefId, String)>,
        anyw: usize,
    }
    impl visit_ref::Visit for W<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            let place = match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => place,
                E::Call { callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::AnySet), .. } => {
                    self.anyw += 1;
                    return;
                }
                _ => return,
            };
            let mut p = &**place;
            while let E::UnwrapSome(b, _) | E::UnwrapVariant { expr: b, .. } | E::Downcast(b) = &p.kind {
                p = b;
            }
            if let E::Field { base, index, .. } = &p.kind {
                if let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) {
                    if let Some(f) = self.cx.adt(*d).and_then(|a| a.fields.get(*index as usize)) {
                        self.out.push((*d, f.name.clone()));
                    }
                }
            }
        }
    }
    let units: Vec<DefId> = crate::any_iface_sites::collect(cx).into_iter().map(|u| u.0).collect();
    let mut w = W { cx, out: vec![], anyw: 0 };
    for d in units {
        if crate::any_iface_sites::std_def(cx, d) {
            continue;
        }
        if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
            visit_ref::block(&f.body.block, &mut w);
        }
    }
    let kept = targets.iter().filter(|&&d| sources.may_exceed(cx, d)).count();
    let mut lines = vec![];
    for &d in targets {
        let a = cx.adt(d).unwrap();
        let direct: Vec<&String> = w.out.iter().filter(|x| x.0 == d).map(|x| &x.1).collect();
        let any: Vec<&String> = a.fields.iter().map(|f| &f.name).filter(|n| sources.writes(n)).collect();
        if !direct.is_empty() || !any.is_empty() {
            lines.push(format!("PLANA-T {} fields={} kept={} direct={:?} any={:?}", a.fields.iter().map(|f| f.name.as_str()).take(6).collect::<Vec<_>>().join(","), a.fields.len(), sources.may_exceed(cx, d), direct, any));
        }
    }
    eprintln!("PLANA targets={} all={} kept={} open={} anysets={} join={}", targets.len(), any_all, kept, sources.writes("\0none"), w.anyw, lines.len());
    for l in lines { eprintln!("{l}"); }
}

//! Giving a check the table's answers ([`super`]'s rules).

use std::ops::Range;

use rustc_hash::{FxHashMap, FxHashSet};

use super::file::{Record, CLOSED, CLOSED_BEYOND, KEEPS_THIS, NEW, PLAIN, SKIPS, SKIPS_BEYOND};
use super::{set_modes, tag, StdKnown};
use crate::ctx::{Ctx, Item};
use crate::defs::{AdtInfo, BodyState, DeclaredThrows, DefInfo, FnKind, RetSource};
use crate::hir::{DefId, TyId, TyKind};
use crate::{CheckOptions, Loads, SourceModule};

/// What a check has from the table so far.
#[derive(Clone, Default)]
pub(crate) struct Applied {
    /// The program can use the table ([`plan`]).
    pub(super) on: bool,
    /// Only for the functions a value of the program's can't reach ([`PLAIN`]): it has objects
    /// that do more than hold their fields.
    pub(super) plain_only: bool,
    /// The program changes nothing of what std's own check makes of std ([`install`]).
    pub(super) usable: bool,
    /// In a check by units, per set of classes the unit's functions depend on: whether the
    /// program extends one of it (`super::unit`).
    pub(super) unit_changed: Vec<bool>,
    /// Per function whose body needn't be checked: its modes, a name of the table.
    skips: FxHashMap<DefId, Record>,
    /// The std classes a class of the program extends, through any number of classes, by name.
    extended: FxHashSet<String>,
    /// Per set of the table asked for: whether [`Applied::extended`] has a name of it.
    has_extended: FxHashMap<u16, bool>,
    /// Per set of error classes asked for: the classes, and their type; `None` when the check
    /// lacks one.
    errors: FxHashMap<u16, Option<Errors>>,
}

/// Error classes, and what throwing any of them is (`None`: nothing is thrown).
type Errors = (Vec<DefId>, Option<TyId>);

/// What a program's source tells of it: its modules, the brands and global namespaces it defines,
/// and whether it has an object without a prototype, `constructor` reads, accessors in objects
/// and calls of a generator's `throw`.
type Source<'a> = (
    &'a [SourceModule],
    &'a crate::defined_props::Brands,
    &'a crate::namespaces::GlobalNamespaces,
    [bool; 5],
);

/// Gives check `cx` its `loads`, with the table only when the program can use it as far as its
/// source tells: not when it changes what std's own check makes of std
/// (`units::disk::shaped_by_program`). One whose objects std's code reads differently (without a
/// prototype, asked for their `constructor`, with accessors, given properties by
/// `Object.defineProperty`) uses it for the functions such an object can't reach ([`PLAIN`]). So
/// does one with a global namespace: std's own names hide it (`namespaces::lookup`), and what
/// comes nearest to one, the `JSX` of a runtime, is of objects. And one that calls a generator's
/// `throw`, with which a `yield` of any generator may throw.
pub(crate) fn install<'m>(
    cx: &mut Ctx<'m>,
    loads: Option<Loads<'m>>,
    opts: CheckOptions,
    (modules, brands, global_namespaces, found): Source<'_>,
) {
    let usable = || {
        opts.check_only
            && !crate::units::disk::shapes_std(modules, &Default::default(), &Default::default())
    };
    cx.std_known.plain_only = plain_only(brands, global_namespaces, found);
    cx.std_known.usable = opts.units && usable();
    cx.unit_objects = loads.filter(|l| !l.serves && opts.units && !opts.check_only);
    cx.loads = loads.filter(|l| l.serves).map(|l| Loads {
        known: l.known.filter(|_| usable()),
        ..l
    });
    cx.make_std_known = opts.make_std_known;
    cx.entry.world = opts.entry_world;
}

/// Is the table good for the plain functions only, as far as the program's source tells ([`install`])?
pub(super) fn plain_only(
    brands: &crate::defined_props::Brands,
    global_namespaces: &crate::namespaces::GlobalNamespaces,
    found: [bool; 5],
) -> bool {
    let defines = !brands.sites.is_empty() || !brands.added.is_empty();
    // The last one changes nothing std's facts tell.
    found[..4].contains(&true) || defines || !global_namespaces.is_empty()
}

/// Take the table's answers for the definitions from `from` on (`lazy_std::plan`).
pub(crate) fn plan(cx: &mut Ctx, from: u32) {
    let Some(table) = cx.loads.and_then(|l| l.known) else {
        return;
    };
    if from == 0 {
        cx.std_known = Applied {
            on: !crate::body::lazy_std::lowers(cx) && !brings_code(cx),
            plain_only: cx.std_known.plain_only || cx.prelude_adt("Proxy").is_some(),
            extended: extended(cx),
            ..Applied::default()
        };
    }
    if !cx.std_known.on {
        return;
    }
    let mut functions: FxHashMap<usize, Range<usize>> = FxHashMap::default();
    for i in from as usize..cx.info.len() {
        let d = DefId(i as u32);
        let (module, position, name) = match &cx.info[i] {
            DefInfo::Fn(f) if f.source.is_some() => (f.module, f.name_span.lo, Some(tag(&f.name))),
            DefInfo::Iface(f) => (f.module, f.span.lo, None),
            _ => continue,
        };
        if !cx.modules[module].is_std {
            continue;
        }
        let of = (functions.entry(module))
            .or_insert_with(|| table.functions(&cx.modules[module].path))
            .clone();
        if of.is_empty() {
            continue;
        }
        match name {
            Some(tag) if owned_by_std(cx, d) => {
                if let Some(r) = table.find(&of, position, tag, false) {
                    function(cx, table, d, r);
                }
            }
            Some(_) => {}
            // What a slot throws may be the program's to say.
            None if cx.std_known.plain_only => {}
            None => slots(cx, table, d, (&of, position)),
        }
    }
}

/// Where the definitions start that can be the program's: after the unit in a check over one,
/// which keeps the answers of the packages it holds (`super::unit`).
fn first_of_program(cx: &Ctx) -> u32 {
    match cx.units_stage {
        crate::units::Stage::App => cx.unit_base,
        _ => 0,
    }
}

/// The definitions that can be the program's.
fn programs<'a, 'm>(cx: &'a Ctx<'m>) -> impl Iterator<Item = (DefId, &'a DefInfo<'m>)> {
    let from = first_of_program(cx) as usize;
    (from..cx.info.len()).map(|i| (DefId(i as u32), &cx.info[i]))
}

/// Does the program bring code std runs without naming it: C code that may call back
/// ([`calls_back`]), a host function, or an `extend` block of a type that isn't the program's own,
/// whose methods std's code could find? (`Proxy`, whose traps any access of an object can run,
/// leaves the functions no object reaches: [`Applied::plain_only`].)
///
/// Methods of an `extend` block of the program's own class are as the class's own: a function of
/// std that a value of the class can reach is told from the types of its parameters.
pub(super) fn brings_code(cx: &Ctx) -> bool {
    let own = |module: usize| !cx.modules[module].is_std;
    let host = (programs(cx))
        .any(|(_, d)| matches!(d, DefInfo::Fn(f) if f.host.is_some() && own(f.module)));
    let of_program = |t: TyId| match cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| own(a.module)),
        _ => false,
    };
    let extends = (cx.extensions.iter())
        .filter(|x| !of_program(x.target))
        .flat_map(|x| x.methods.values())
        .filter(|m| m.def.0 >= first_of_program(cx))
        .any(|m| cx.try_fn(m.def).is_some_and(|f| own(f.module)));
    host || extends || calls_back(cx) || cx.wasm32
}

/// Can C code the program declares call a function of the program's? Only one it is given: the
/// address of an `@export` function, or a pointer to a function (`CFunction`, `NativeCallback`),
/// which a module that makes one, or has a C function that takes one, names.
fn calls_back(cx: &Ctx) -> bool {
    let own = |f: &crate::defs::FnInfo<'_>| !cx.modules[f.module].is_std;
    let c = programs(cx).any(|(_, d)| matches!(d, DefInfo::Fn(f) if f.c.is_some() && own(f)));
    let exports = || (cx.c_exports.iter()).any(|e| cx.try_fn(e.def).is_some_and(own));
    c && (exports() || names_c_pointers(cx))
}

/// Has a module of the program a name for a pointer to a function C can call, its own or a
/// namespace's (`ffi.CFunction`)?
fn names_c_pointers(cx: &Ctx) -> bool {
    let pointers = [
        velt_common::std_hook!(ffi_c_function_type),
        velt_common::std_item!(ffi_native_callback, "NativeCallback"),
    ]
    .map(|n| cx.std_def(n));
    let named = |i: &Item| pointers.contains(&Some(*i));
    (0..cx.modules.len())
        .filter(|&m| !cx.modules[m].is_std)
        .any(|m| cx.scopes[m].items.values().any(named))
}

/// `Proxy`'s module came in while the program was checked with all of the table: it is refused, so
/// the driver loads it up front and the check starts again, with the part of the table that holds
/// then ([`Applied::plain_only`]).
pub(crate) fn refuse_proxy(cx: &Ctx) {
    if !cx.std_known.on || cx.std_known.plain_only {
        return;
    }
    let module = (cx.prelude_adt("Proxy").and_then(|d| cx.adt(d))).map(|a| a.module);
    if let (Some(m), Some(loads)) = (module, cx.loads) {
        loads.kept.refuse_served(&cx.modules[m].path);
    }
}

/// The std classes whose methods the program's classes may change, with the classes those extend:
/// the bases of each class of the program, but for an error class with nothing of its own to run
/// but a constructor (`class AppError extends Error { constructor(readonly code: number) … }`): to
/// std's code it is as its base is, since a call on it runs the base's methods, and only the
/// program makes one. Of another class std can make one, with its constructor (`speciesNew`).
pub(super) fn extended(cx: &Ctx) -> FxHashSet<String> {
    let own = |module: usize| !cx.modules[module].is_std;
    // The classes with a method, an accessor or what a decorator or a mixin made of one.
    let runs: FxHashSet<DefId> = programs(cx)
        .filter_map(|(_, d)| match d {
            DefInfo::Fn(f) if own(f.module) && f.kind != FnKind::Ctor => f.owner,
            _ => None,
        })
        .collect();
    let error = cx.prelude_adt("Error");
    let mut out = FxHashSet::default();
    for (d, info) in programs(cx) {
        let DefInfo::Adt(a) = info else {
            continue;
        };
        if !own(a.module) {
            continue;
        }
        let is_error = error.is_some_and(|e| cx.class_extends(d, e));
        if is_error && !runs.contains(&d) && !hides_a_member(cx, a) {
            continue;
        }
        let mut base = a.base;
        while let Some(TyKind::Adt(b, _)) = base.map(|b| cx.ty.kind(b)) {
            let Some(b) = cx.adt(*b) else {
                break;
            };
            if !out.insert(b.qual_name.clone()) {
                break;
            }
            base = b.base;
        }
    }
    out
}

/// Has class `a` a field in the place of a method or an accessor of a class it extends? One that
/// gives a field it has from there another first value (`name = "AppError"`) is not one of its own
/// (`AdtInfo::redefined`).
fn hides_a_member(cx: &Ctx, a: &AdtInfo<'_>) -> bool {
    let fields = &a.fields[a.own_fields_start..];
    let mut hides = false;
    let mut base = a.base;
    while let Some(TyKind::Adt(b, _)) = base.map(|b| cx.ty.kind(b)).filter(|_| !hides) {
        let Some(b) = cx.adt(*b) else {
            break;
        };
        let is = |key: &String, name: &str| {
            key == name || key.strip_prefix("set ").is_some_and(|k| k == name)
        };
        hides = (fields.iter()).any(|f| b.methods.keys().any(|k| is(k, &f.name)));
        base = b.base;
    }
    hides
}

/// Is `d` a function of std's own, not a copy of one for a class of the program?
fn owned_by_std(cx: &Ctx, d: DefId) -> bool {
    let owner = cx.try_fn(d).and_then(|f| f.owner);
    let std = |module: usize| cx.modules[module].is_std;
    owner.is_none_or(|o| match &cx.info[o.0 as usize] {
        DefInfo::Adt(a) => std(a.module),
        DefInfo::Iface(i) => std(i.module),
        // Nothing copies an enum's functions.
        DefInfo::Enum(_) => true,
        _ => false,
    })
}

/// Std function `d` is as `r` says.
fn function(cx: &mut Ctx, table: &StdKnown, d: DefId, r: Record) {
    if cx.std_known.plain_only && r.flags & PLAIN == 0 {
        return;
    }
    let Some((classes, thrown)) = errors(cx, table, r.throws) else {
        return;
    };
    let (closed, skips) = match table.knows_beyond() {
        true => (CLOSED_BEYOND, SKIPS_BEYOND),
        false => (CLOSED, SKIPS),
    };
    if r.flags & closed == 0 || is_extended(cx, table, r.classes) {
        if cx.fn_info(d).declared_throws.is_none() {
            cx.first_guess(d, None, &classes);
        }
        return;
    }
    let f = cx.fn_info_mut(d);
    match f.declared_throws {
        // As the inference would give it, had the body been checked.
        Some(t) => f.throws = t.ty,
        None => {
            f.declared_throws = Some(DeclaredThrows {
                ty: thrown,
                span: f.name_span,
                from_body: false,
                written: None,
                by_c: false,
            });
            f.throws = thrown;
        }
    }
    if r.flags & skips != 0 {
        cx.std_known.skips.insert(d, r);
    }
}

/// First guesses for the calls through the slots of interface `d`.
fn slots(cx: &mut Ctx, table: &StdKnown, d: DefId, (of, position): (&Range<usize>, u32)) {
    let DefInfo::Iface(i) = &cx.info[d.0 as usize] else {
        return;
    };
    for slot in 0..i.methods.len() as u32 {
        let known = table.find(of, position, slot, true);
        if let Some((classes, _)) = known.and_then(|r| errors(cx, table, r.throws)) {
            cx.first_guess(d, Some(slot), &classes);
        }
    }
}

/// Set `id` of the table as error classes of this check; `None` when it lacks one.
fn errors(cx: &mut Ctx, table: &StdKnown, id: u16) -> Option<Errors> {
    if let Some(known) = cx.std_known.errors.get(&id) {
        return known.clone();
    }
    let class = |cx: &Ctx, name: &str| match cx.std_def(name) {
        Some(Item::Def(d)) if cx.adt(d).is_some() => Some(d),
        _ => None,
    };
    let classes: Option<Vec<DefId>> =
        (table.set(id)).and_then(|names| names.into_iter().map(|n| class(cx, n)).collect());
    let found = classes.map(|classes| {
        let types: Vec<TyId> = (classes.iter())
            .map(|&d| cx.ty.intern(TyKind::Adt(d, vec![])))
            .collect();
        let thrown = cx.error_union(&types);
        (classes, thrown)
    });
    cx.std_known.errors.insert(id, found.clone());
    found
}

/// Does the program extend a class of set `id`? A set that can't be read counts as one with such
/// a class.
fn is_extended(cx: &mut Ctx, table: &StdKnown, id: u16) -> bool {
    let known = &mut cx.std_known;
    if known.extended.is_empty() {
        return false;
    }
    let extended = &known.extended;
    *(known.has_extended.entry(id)).or_insert_with(|| {
        (table.set(id)).is_none_or(|names| names.into_iter().any(|n| extended.contains(n)))
    })
}

/// Does the check do without the code of JSON of plain data (`generated::plain_data`)? Not when an
/// object of the program can do more than hold its fields: that code reads it.
pub(crate) fn in_use(cx: &Ctx) -> bool {
    cx.std_known.on && !cx.std_known.plain_only
}

/// Can the check do without hook `h`, which only lowering calls? When the check takes the table's
/// answers and the hook's module, with all it imports, is still the one std's own check passed:
/// it has no error to report, and what the hook throws is no program's to know. A program whose
/// objects do more than hold their fields has them loaded: hooks work on values held as `any`.
pub(crate) fn unneeded(cx: &Ctx, h: &velt_common::std_hooks::Hook) -> bool {
    let same = |l: Loads| l.known.is_some() && l.same.is_some_and(|same| same(&h.module()));
    // Std's unit is of all of std's modules, as they are.
    let unit = cx.units_stage == crate::units::Stage::App;
    cx.std_known.on && !cx.std_known.plain_only && (unit || cx.loads.is_some_and(same))
}

/// Can the check do without std function `d`'s body?
pub(crate) fn skips(cx: &Ctx, d: DefId) -> bool {
    cx.std_known.skips.contains_key(&d) || super::unit::left_out(cx, d)
}

/// Is the result of std function `d`, whose body the check doesn't have, a new value, or what
/// constructor `d` makes one nothing else has yet?
pub(crate) fn gives_new(cx: &Ctx, d: DefId) -> bool {
    (cx.std_known.skips.get(&d)).is_some_and(|r| r.flags & NEW != 0)
}

/// Does std method `d`, whose body the check doesn't have, keep its `this` to itself?
pub(crate) fn keeps_this(cx: &Ctx, d: DefId) -> bool {
    (cx.std_known.skips.get(&d)).is_some_and(|r| r.flags & KEEPS_THIS != 0)
}

/// Leaves out of `refs`, from `from` on what the live code of definition `d` calls, the functions
/// the check can do without, when `d` is std's: they stay unchecked. The program's own calls of
/// one have its body checked (`returns::ret_of`), as has one whose result comes from its body.
pub(crate) fn leave_out(cx: &Ctx, d: DefId, refs: &mut Vec<DefId>, from: usize) {
    if !cx.std_known.on {
        return;
    }
    if !super::unit::of_std(cx, d) {
        return;
    }
    let called = refs.split_off(from);
    refs.extend(called.into_iter().filter(|&r| !unseen(cx, r)));
}

/// Can the check leave std function `d` unchecked where no code of the program names it: one that
/// std's code calls ([`leave_out`]), or that is live with its class or because C calls it?
pub(crate) fn unseen(cx: &Ctx, d: DefId) -> bool {
    let written = |f: &crate::defs::FnInfo<'_>| matches!(f.ret_source, RetSource::Known);
    // The unit has the result of each of its functions, written or not.
    cx.std_known.on
        && (super::unit::left_out(cx, d)
            || cx.std_known.skips.contains_key(&d) && cx.try_fn(d).is_some_and(written))
}

/// Gives the functions whose bodies were not checked the modes theirs would have
/// (`ownership::infer_modes`, before the bodies that call them are looked at).
pub(crate) fn modes(cx: &mut Ctx) {
    let Some(table) = cx.loads.and_then(|l| l.known) else {
        return;
    };
    #[cfg(test)]
    super::tests::note(
        (cx.std_known.skips.keys())
            .map(|&d| cx.fn_info(d).name.clone())
            .collect(),
    );
    let modes = |(&d, r): (&DefId, &Record)| (d, u32::from(r.modes));
    let skips: Vec<(DefId, u32)> = cx.std_known.skips.iter().map(modes).collect();
    for (d, modes) in skips {
        let text = table.name(modes).unwrap_or_default();
        let f = cx.fn_info_mut(d);
        if f.state == BodyState::Unchecked {
            set_modes(f, text);
        }
    }
}

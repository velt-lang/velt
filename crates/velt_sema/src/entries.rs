//! The functions of std's prebuilt object beside its hooks (velt_common `std_hooks/prebuilt.rs`
//! "Entries", #5249): which functions can be entries, in the object's world and in a program.

use std::sync::OnceLock;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::hook_sig::Sig;
use velt_common::std_hooks::prebuilt::{self, entry_module};
use velt_common::std_hooks::HOOKS;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind};
use crate::hir::{self, Def, DefId, Entry, PassMode, TyId, TyKind};

/// What the check of a program tells of the functions it takes from std's prebuilt objects, beside
/// `Ctx::entries` itself.
#[derive(Clone, Default)]
pub(crate) struct EntryFacts {
    /// The functions that are no entries in this program ([`keep`]).
    kept: rustc_hash::FxHashSet<DefId>,
    /// `hir::Program::entry_facts`.
    pub(crate) facts: Vec<String>,
    /// In a check by units: the objects whose functions the program doesn't call though the build
    /// could link them ([`conflict`]).
    off: Vec<&'static str>,
    /// In a check by units: what [`unit_links`] said of each object asked about, for as long as
    /// `off` is what it was.
    links: std::cell::RefCell<Vec<(&'static str, bool)>>,
    /// In a check by units: the hooks of the executor's object lowering may call, once the program
    /// calls one of it ([`take_from_unit`]).
    executor_hooks: Vec<DefId>,
    /// The executor's exports are its object's ([`leave_exports`]).
    exports_left: bool,
    /// `CheckOptions::entry_world`.
    pub(crate) world: bool,
}

/// The functions a program always defines itself: those std's objects call in it
/// (`prebuilt::calls_out`), those the optimizer finds by their symbol (velt_opt `heap_calls`), and
/// the one whose code tells lowering that the workers have isolates (velt_vir `module_state.rs`).
fn program_s_own(name: &str) -> bool {
    const BY_SYMBOL: [&str; 6] = [
        velt_common::std_hook!(sched_isolate_ask),
        velt_common::std_hook!(heap_alloc),
        velt_common::std_hook!(heap_realloc),
        velt_common::std_hook!(heap_free),
        velt_common::std_hook!(heap_exit),
        velt_common::std_hook!(process_exit),
    ];
    // Asked of every function of std a check reads.
    static CALLS_OUT: std::sync::OnceLock<rustc_hash::FxHashSet<&str>> = std::sync::OnceLock::new();
    let calls_out = CALLS_OUT.get_or_init(|| {
        (velt_common::std_hooks::prebuilt::calls_out().map(|h| h.qualified())).collect()
    });
    BY_SYMBOL.contains(&name) || calls_out.contains(name)
}

/// Does a value of type `t` cross as a parameter or a result of a prebuilt hook does?
fn crosses(kind: &TyKind, result: bool) -> bool {
    match kind {
        // An address (velt/ffi), a word as a number is.
        TyKind::Ptr(..) => true,
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => true,
        TyKind::Unit | TyKind::Never => result,
        _ => false,
    }
}

/// Can function `d` be an entry by its signature, before its body is checked?
pub(crate) fn may_be(cx: &Ctx, d: DefId) -> bool {
    let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
        return false;
    };
    let ty = |t: TyId, result| crosses(cx.ty.kind(t), result);
    f.kind == FnKind::Free
        && f.owner.is_none()
        && f.generics.names.is_empty()
        && !f.is_async
        && !f.is_generator
        && f.intrinsic.is_none()
        && entry_module(&cx.modules[f.module].path)
        && !program_s_own(&f.name)
        && ty(f.ret, true)
        && f.params.iter().all(|p| ty(p.ty, false))
}

/// Function `d`, whose body is about to be checked, is an entry of the object the build links: its
/// stub, never checked, is all the program has of it, and lowering declares it. A string crosses
/// borrowed, and nothing is thrown ([`is_entry`] held in the object's world, compiled from the
/// same std files). Only in a program that has the executor, which is most of the object: another's
/// executable would grow by what it never runs.
pub(crate) fn take(cx: &mut Ctx, d: DefId) {
    let Some(entry) = cx.loads.and_then(|l| l.entries) else {
        return;
    };
    let unchecked =
        matches!(&cx.info[d.0 as usize], DefInfo::Fn(f) if f.state == BodyState::Unchecked);
    if !unchecked || cx.entry.kept.contains(&d) || !may_be(cx, d) {
        return;
    }
    if !crate::body::lazy_std::entries_linked(cx) {
        return;
    }
    let Some(sites) = entry(&cx.fn_info(d).name) else {
        return;
    };
    let modes: Vec<PassMode> = (cx.fn_info(d).params.iter())
        .map(|p| match cx.ty.kind(p.ty) {
            TyKind::Str => PassMode::Borrow,
            _ => PassMode::Copy,
        })
        .collect();
    let f = cx.fn_info_mut(d);
    for (p, mode) in f.params.iter_mut().zip(modes) {
        p.mode = mode;
    }
    f.fixed_modes = true;
    f.throws = None;
    f.state = BodyState::Done;
    let stub = crate::body::lazy_std::fn_stub(cx, d);
    cx.defs[d.0 as usize] = Some(stub);
    if cx.entries.is_empty() {
        // What the object's code notes: the program's own code takes the paths for it.
        let facts = cx
            .loads
            .and_then(|l| l.entry_facts)
            .map_or_else(Vec::new, |f| f());
        crate::body::lazy_std::note_facts(cx, &facts);
        cx.entry.facts = facts;
    }
    cx.entries.insert(d, entry_kind(sites));
}

fn entry_kind(sites: bool) -> Entry {
    match sites {
        true => Entry::Sites,
        false => Entry::Plain,
    }
}

/// The object that defines entry `d`, taken as `kind`.
fn object_of(cx: &Ctx, d: DefId, kind: Entry) -> &'static str {
    match kind {
        Entry::Hook => match hook_of(&cx.fn_info(d).name) {
            Some(i) => prebuilt::object_of(HOOKS[i].module_entry, false),
            None => panic!("ICE: a hook's entry that is no hook"),
        },
        Entry::Plain | Entry::Sites => prebuilt::EXECUTOR,
    }
}

/// The prebuilt hook named `name` (its index in `HOOKS`), told once for every hook.
fn hook_of(name: &str) -> Option<usize> {
    static BY_NAME: OnceLock<FxHashMap<&'static str, usize>> = OnceLock::new();
    let by_name = BY_NAME.get_or_init(|| {
        (HOOKS.iter().enumerate())
            .filter(|(_, h)| h.prebuilt && matches!(h.sig, Sig::Fn(_)))
            .map(|(i, h)| (h.qualified(), i))
            .collect()
    });
    by_name.get(name).copied()
}

/// In a check by units, does the build link `object` and those it calls for this program? The walk
/// of what is live asks it of nearly every function of std it reaches.
fn unit_links(cx: &Ctx, object: &'static str) -> bool {
    let told = |&(o, links): &(&str, bool)| (o == object).then_some(links);
    if let Some(links) = cx.entry.links.borrow().iter().find_map(told) {
        return links;
    }
    let links = all_linked(cx, object);
    cx.entry.links.borrow_mut().push((object, links));
    links
}

/// [`unit_links`], looked up.
fn all_linked(cx: &Ctx, object: &str) -> bool {
    let Some(linked) = cx.unit_objects.and_then(|l| l.prebuilt) else {
        return false;
    };
    let there = |o: &str| {
        !cx.entry.off.contains(&o)
            && (prebuilt::of_module(o).next()).is_some_and(|(i, _)| linked(i))
    };
    there(object) && (prebuilt::calls_objects(object, false).iter()).all(|o| there(o))
}

/// Is live function `d` of std's unit one that an object the build links defines, a plain function
/// or a prebuilt hook? Then the program declares it and none of its code is live. Std's unit has
/// it checked, so what [`is_entry`] asks is asked of its record.
pub(crate) fn take_from_unit(cx: &mut Ctx, d: DefId) -> bool {
    if cx.unit_objects.is_none() || cx.wasm32 || d.0 >= cx.unit_base {
        return false;
    }
    let kind = match cx.entries.get(&d) {
        Some(&kind) => kind,
        None if cx.entry.kept.contains(&d) => return false,
        None => match unit_entry(cx, d) {
            Some(kind) => {
                cx.entries.insert(d, kind);
                kind
            }
            None => {
                cx.entry.kept.insert(d);
                return false;
            }
        },
    };
    if kind != Entry::Hook {
        if cx.entry.facts.is_empty() {
            let facts = cx.unit_objects.and_then(|l| l.entry_facts);
            cx.entry.facts = facts.map_or_else(Vec::new, |f| f());
        }
        let facts = std::mem::take(&mut cx.entry.facts);
        crate::body::lazy_std::note_new_facts(cx, &facts);
        cx.entry.facts = facts;
    } else if object_of(cx, d, kind) == prebuilt::EXECUTOR {
        // Lowering may call the others then, as where a program declares one (`hook_stubs`).
        if cx.entry.executor_hooks.is_empty() {
            cx.entry.executor_hooks = (prebuilt::of_object(prebuilt::EXECUTOR, false, false))
                .filter(|(_, h)| h.lowered)
                .filter_map(|(_, h)| cx.prelude_fn(h.qualified()))
                .collect();
        }
        let hooks = std::mem::take(&mut cx.entry.executor_hooks);
        crate::body::lazy_std::mark_hooks(cx, &hooks);
        cx.entry.executor_hooks = hooks;
    }
    true
}

fn unit_entry(cx: &Ctx, d: DefId) -> Option<Entry> {
    let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
        return None;
    };
    if let Some(i) = hook_of(&f.name) {
        let object = prebuilt::object_of(HOOKS[i].module_entry, false);
        let linked = cx.unit_objects.and_then(|l| l.prebuilt)?;
        if linked(i) && unit_links(cx, object) {
            return Some(Entry::Hook);
        }
    }
    let as_given = |p: &crate::defs::ParamSig| match cx.ty.kind(p.ty) {
        TyKind::Str => p.mode == PassMode::Borrow,
        _ => p.mode == PassMode::Copy,
    };
    let entry = cx.unit_objects.and_then(|l| l.entries)?;
    (may_be(cx, d)
        && f.throws.is_none_or(|t| t == cx.ty.never)
        && f.params.iter().all(as_given)
        && unit_links(cx, prebuilt::EXECUTOR))
    .then(|| entry(&f.name).map(entry_kind))
    .flatten()
}

/// In a check by units whose live code is `live`: the object that keeps state of its own
/// (velt_common `std_hooks/prebuilt.rs` "State") of which the program both calls a hook and has
/// code, so that the state would be in two copies. Nothing of it is called then, nor of an object
/// that calls it: the program is walked again.
pub(crate) fn conflict(cx: &mut Ctx, live: &FxHashSet<DefId>) -> bool {
    let mut objects: Vec<&'static str> = (cx.entries.iter())
        .map(|(&d, &kind)| object_of(cx, d, kind))
        .filter(|&o| o != prebuilt::EXECUTOR)
        .collect();
    objects.sort_unstable();
    objects.dedup();
    let has_code = |object: &str| {
        let modules: Vec<usize> = (prebuilt::private(object).iter())
            .filter_map(|m| crate::collect::exports::std_module(cx, m))
            .collect();
        !modules.is_empty()
            && live.iter().any(|d| match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => modules.contains(&f.module) && !cx.entries.contains_key(d),
                DefInfo::Global(g) => modules.contains(&g.module),
                _ => false,
            })
    };
    let off: Vec<&'static str> = objects.into_iter().filter(|o| has_code(o)).collect();
    if off.is_empty() {
        return false;
    }
    crate::units_say(format_args!(
        "compiled into the program: {}",
        off.join(", ")
    ));
    cx.entry.off.extend(off);
    cx.entry.links.get_mut().clear();
    let gone: Vec<DefId> = (cx.entries.iter())
        .filter(|(&d, &kind)| !unit_links(cx, object_of(cx, d, kind)))
        .map(|(&d, _)| d)
        .collect();
    for d in gone {
        cx.entries.remove(&d);
    }
    true
}

/// Leaves out of `exported` (the functions C calls by name, `@export`, which are live whatever the
/// program calls) those of the executor's modules, where the build links the object: it has its
/// own, its threads' functions, which only its code hands to the system. One whose address the
/// program's code takes is live by that.
pub(crate) fn leave_exports(cx: &mut Ctx, exported: &mut rustc_hash::FxHashSet<DefId>) {
    let its = prebuilt::private(prebuilt::EXECUTOR);
    let own: Vec<DefId> = (exported.iter().copied())
        .filter(|&d| {
            (cx.try_fn(d)).is_some_and(|f| its.contains(&cx.modules[f.module].path.as_str()))
        })
        .collect();
    // Asked first: a program without the executor doesn't look for its object.
    if own.is_empty() {
        return;
    }
    let start = velt_common::std_hook!(sched_start);
    let there = match cx.unit_objects {
        // Std's unit has every module: one the program doesn't load has no live export anyway.
        Some(l) => {
            !cx.wasm32
                && unit_links(cx, prebuilt::EXECUTOR)
                && l.entries.is_some_and(|entry| entry(start).is_some())
        }
        None => match cx.loads {
            Some(l) => {
                crate::body::lazy_std::entries_linked(cx)
                    && l.entries.is_some_and(|entry| entry(start).is_some())
            }
            // A kept check's reload has no build to ask: what its check was told.
            None => cx.entry.exports_left,
        },
    };
    cx.entry.exports_left = there;
    if there {
        for d in own {
            exported.remove(&d);
        }
    }
}

/// Function `d` is the program's own, checked and compiled with it, though the object defines it
/// too: what it does decides something of the program (is a module constant it initializes a
/// value?), which must not depend on the object. Its stub goes, if it was taken already.
pub(crate) fn keep(cx: &mut Ctx, d: DefId) {
    if cx.unit_objects.is_some() {
        // Std's unit has the function's body beside its stub: only the walk goes by it.
        cx.entry.kept.insert(d);
        if cx.entries.remove(&d).is_some() {
            crate::body::lazy_std::forget_walk(cx);
        }
        return;
    }
    if cx.loads.and_then(|l| l.entries).is_none() || !cx.entry.kept.insert(d) {
        return;
    }
    if cx.entries.remove(&d).is_some() {
        cx.fn_info_mut(d).state = BodyState::Unchecked;
        cx.defs[d.0 as usize] = None;
        crate::body::lazy_std::walk_again(cx, d);
    }
}

/// Is checked function `d` an entry of the object: its signature crosses, it throws nothing, and
/// it neither keeps nor changes a string it is given?
pub fn is_entry(p: &hir::Program, d: DefId) -> bool {
    let Some(Def::Fn(f)) = p.defs.get(d.0 as usize) else {
        return false;
    };
    let module = f.name.split_once("::").map_or("", |(m, _)| m);
    let ty = |t: TyId, result| crosses(p.types.kind(t), result);
    let plain = |t: TyId| matches!(p.types.kind(t), TyKind::Never);
    f.generics == 0
        && !f.is_async
        && !f.is_generator
        && f.self_ty.is_none()
        && f.captures.is_empty()
        && !f.name.contains('{')
        && entry_module(module)
        && !program_s_own(&f.name)
        && f.throws.is_none_or(plain)
        && ty(f.ret, true)
        && f.params.iter().all(|a| {
            ty(a.ty, false)
                && match p.types.kind(a.ty) {
                    TyKind::Str => a.mode == PassMode::Borrow,
                    _ => a.mode == PassMode::Copy,
                }
        })
}

/// The facts of a program (`noteStdUse`, `stdUsed`) std's code in `p` notes, each with the name of
/// the function that does, and those it reads.
pub fn facts(p: &hir::Program) -> (Vec<(String, String)>, Vec<String>) {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let (mut noted, mut read) = (vec![], vec![]);
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(i @ (I::NoteStdUse | I::StdUsed)),
                args,
            } = &e.kind
            else {
                return;
            };
            if let Some(E::Lit(hir::Lit::Str(n))) = args.first().map(|a| &a.kind) {
                match i {
                    I::NoteStdUse => noted.push((f.name.clone(), n.clone())),
                    _ => read.push(n.clone()),
                }
            }
        });
    }
    noted.sort_unstable();
    noted.dedup();
    read.sort_unstable();
    read.dedup();
    (noted, read)
}

/// The functions whose address the checked code of `p` takes (`fnAddress`), by name: std tells
/// what a word is by comparing it with one, so a program has one copy of each.
pub fn addressed(p: &hir::Program) -> Vec<String> {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(I::FnAddress),
                args,
            } = &e.kind
            else {
                return;
            };
            if let Some(E::FnRef(d, _)) = args.first().map(|a| &a.kind) {
                if let Some(Def::Fn(f)) = p.defs.get(d.0 as usize) {
                    out.push(f.name.clone());
                }
            }
        });
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The functions of `p` whose checked code reads a symbol of a module constant, by name: a
/// symbol is the address of its record, of which a program has one copy.
pub fn symbolic(p: &hir::Program) -> Vec<String> {
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        let mut reads = false;
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            reads |= matches!(e.kind, hir::ExprKind::Global(_))
                && matches!(p.types.kind(e.ty), TyKind::Symbol);
        });
        if reads {
            out.push(f.name.clone());
        }
    }
    out
}

/// The functions of `p` whose checked code keeps an object of a class, or a value with one in it,
/// at an address (`slotPut`, `slotTake` and theirs), by name: the program lays its classes out by
/// what it does with them, so an object made by its copy of the function can't be read by another.
pub fn laid_out(p: &hir::Program) -> Vec<String> {
    use crate::hir::{Callee, ExprKind as E, Intrinsic as I};
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        let mut keeps = false;
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            let E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } = &e.kind
            else {
                return;
            };
            let value = match i {
                I::SlotTake => Some(e.ty),
                I::SlotPut | I::SlotStore => args.get(1).map(|a| a.ty),
                _ => None,
            };
            keeps |= value.is_some_and(|t| holds_object(p, t));
        });
        if keeps {
            out.push(f.name.clone());
        }
    }
    out
}

/// Is a value of type `t` an object of a class, or one with such an object in its elements?
fn holds_object(p: &hir::Program, t: TyId) -> bool {
    match p.types.kind(t) {
        TyKind::Adt(..) => true,
        TyKind::Array(e) | TyKind::Shared(e) => holds_object(p, *e),
        TyKind::Option(e, _) => holds_object(p, *e),
        TyKind::Tuple(ts) => ts.iter().any(|&t| holds_object(p, t)),
        _ => false,
    }
}

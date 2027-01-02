//! The names live code notes for `stdUsed` (`noteStdUse`, and what the check notes itself:
//! [`super::ANY_BIGINT`], [`super::ANY_COLLECTIONS`], [`super::OWN_TO_JSON`]), and the definitions with
//! a block that waits for one.

use rustc_hash::FxHashSet;

use super::{def_name, live_classes, OWN_TO_JSON};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, TyId, TyKind};

/// Record the `noteStdUse` names a walk found, and the definitions whose `if (stdUsed(name) …)`
/// blocks it left out: such a definition is walked again, whole, once live code notes its name
/// (lowering compiles the block only then, `velt_vir` `std_used`; what lowering notes is in code
/// it builds, which is live, so it never compiles a block this left out).
pub(super) fn note_std_uses(cx: &mut Ctx, noted: Vec<String>, guarded: Vec<(String, DefId)>) {
    let own_json = noted.iter().any(|n| n == OWN_TO_JSON);
    if own_json && !cx.lazy.live.std_noted.contains(OWN_TO_JSON) {
        cx.note_dyn_members(None);
    }
    let made = noted.iter().any(|n| n == THROWN_MADE);
    let made = made && !cx.lazy.live.std_noted.contains(THROWN_MADE);
    let live = &mut cx.lazy.live;
    let mut new = false;
    for n in noted {
        new |= live.std_noted.insert(n);
    }
    live.std_guarded.extend(guarded);
    if new
        || live
            .std_guarded
            .iter()
            .any(|(n, _)| live.std_noted.contains(n))
    {
        let (now, still): (Vec<_>, Vec<_>) = std::mem::take(&mut live.std_guarded)
            .into_iter()
            .partition(|(n, _)| live.std_noted.contains(n));
        live.std_guarded = still;
        live.todo.extend(now.into_iter().map(|(_, d)| d));
    }
    // `Error` found live before took it for no subclass ([`lives_with_its_base`]).
    let error = cx.prelude_adt("Error");
    if made && error.is_some_and(|e| cx.lazy.live.adts.contains(&e)) {
        live_thrown_value(cx);
    }
}

/// The versions of a running program since the kept check, which a reload goes on from, used the parts `names` of
/// std: lowering builds their code for the next version too, so it is live there ([`walk_since`]).
pub(crate) fn used_before(cx: &mut Ctx, names: &[String]) {
    let noted = &cx.lazy.live.std_noted;
    let had = |n: &&String| noted.contains(*n) || cx.for_reload.std_before.contains(*n);
    let since: Vec<String> = names.iter().filter(|n| !had(n)).cloned().collect();
    if !since.is_empty() {
        let before = std::sync::Arc::make_mut(&mut cx.for_reload.std_before);
        before.extend(since.iter().cloned());
        cx.for_reload.std_since = since;
    }
}

/// The definitions with a block that waited for a name of [`used_before`] are walked again.
pub(super) fn walk_since(cx: &mut Ctx) {
    let since = std::mem::take(&mut cx.for_reload.std_since);
    let live = &mut cx.lazy.live;
    if !since.is_empty() {
        let (now, still): (Vec<_>, Vec<_>) = std::mem::take(&mut live.std_guarded)
            .into_iter()
            .partition(|(n, _)| since.contains(n));
        live.std_guarded = still;
        live.todo.extend(now.into_iter().map(|(_, d)| d));
    }
}

/// The names std's own code notes (`noteStdUse(name)` in a function of std), of those its code waits
/// for (`stdUsed(name)`): the walk that finds such a note is one that still checks what it reaches,
/// so what waits for the name may stay unchecked until then ([`enter_unnoted`]). Every other name is
/// noted by the check itself once its passes have run (`addedKeys`, `stringTag`, `ownToJSON`), or
/// by lowering alone (`accessors`): then nothing can be checked any more, so what stands behind
/// such a name is checked with the function around it. Sorted; `names_tests` holds it to std.
pub(super) const NOTED_BY_STD: &[&str] = &[
    "Date",
    "ThisFn",
    "askedSymbol",
    "catchesPanics",
    "classStatics",
    "environment",
    "errorCause",
    "extraSource",
    "fetch-pool-reactor",
    "foreignCalls",
    "foreignLoop",
    "frozenTarget",
    "handedRejections",
    "hostPromises",
    "inputInPoll",
    "isolates",
    "jsonKeyList",
    "library",
    "nodeTimers",
    "orderDeliverPause",
    "orderFlightPause",
    "orderGrantPause",
    "orderTakePause",
    "proxy",
    "proxyArrayHoles",
    "proxyPrimitive",
    "reactorTls",
    "recordAccessors",
    "requestUrl",
    "spawns",
    "watchedClosures",
    "yields",
];

/// The block after condition `cond`, or what follows it after `&&`, is checked next: when it is one
/// of std's that waits for a name (`stdUsed(name)`, [`super::walk::std_guard`]) nothing noted yet,
/// and the name is one std's code notes ([`NOTED_BY_STD`]; or [`THROWN_MADE`], which has a round of
/// its own), the functions it calls stay unchecked ([`in_unnoted`]). The walk checks them when it
/// walks the code, a block once its name is noted. What to give [`leave_unnoted`] after it.
pub(crate) fn enter_unnoted(cx: &mut Ctx, cond: &hir::Expr) -> Option<DefId> {
    let before = cx.lazy.unnoted;
    let waits = super::walk::std_guard(cond).is_some_and(|n| {
        (n == THROWN_MADE || NOTED_BY_STD.binary_search(&n).is_ok())
            && !cx.lazy.live.std_noted.contains(n)
    });
    if waits {
        cx.lazy.unnoted = cx.checking.last().copied();
    }
    before
}

/// The block [`enter_unnoted`] was asked about is checked.
pub(crate) fn leave_unnoted(cx: &mut Ctx, before: Option<DefId>) {
    cx.lazy.unnoted = before;
}

/// Is the code being checked in a block nothing compiles as far as is known ([`enter_unnoted`])?
/// Not that of a function checked from inside one.
pub(crate) fn in_unnoted(cx: &Ctx) -> bool {
    cx.lazy.unnoted.is_some() && cx.lazy.unnoted == cx.checking.last().copied()
}

/// Does live function `f` call `d` only where nothing compiles it, behind a name std's own code would note
/// ([`NOTED_BY_STD`])? It knows `d` as nobody checked it then, though it may be checked: what throws is asked through
/// such a block too. Not where `f` waits for another name besides, which may be noted once nobody asks.
pub(crate) fn never_runs_in(cx: &Ctx, f: DefId, d: DefId) -> bool {
    use super::super::{deferred, is_live};
    if is_live(cx, d) || !is_live(cx, f) || !deferred(cx, d) {
        return false;
    }
    let guards = &cx.lazy.live.std_guarded;
    let mut names = guards.iter().filter(|(_, of)| *of == f).peekable();
    names.peek().is_some() && names.all(|(n, _)| NOTED_BY_STD.binary_search(&&**n).is_ok())
}

/// Was function `d` of std never checked? Then only a block nothing compiles calls it
/// ([`in_unnoted`]), and it never runs: a live one is checked by the walk.
pub(crate) fn left_unchecked(cx: &Ctx, d: DefId) -> bool {
    super::super::deferred(cx, d)
        && (cx.try_fn(d)).is_some_and(|f| f.state == crate::defs::BodyState::Unchecked)
}

/// Only a failed assertion needs the separate throw helper. Other implicit
/// TypeErrors (for example a symbol in a join) still use the ordinary path.
pub(super) fn assertion(cx: &mut Ctx, w: &mut super::Walk) -> bool {
    if !std::mem::take(&mut w.asserts) {
        return false;
    }
    // A conversion adapter can first reach this panic after the passes. The
    // preferred hook may already be live. Otherwise ask the next round for
    // the fallback before those passes run, just like other late hooks.
    use velt_common::std_hooks::hook_index::{assertion_failed, text_type_error};
    if !super::super::lowers(cx) {
        return true;
    }
    if cx.lazy.live.finishing {
        let live = |i| {
            super::constructs::hook_class(cx, i).is_some_and(|d| cx.lazy.live.live.contains(&d))
        };
        if !live(text_type_error) && !live(assertion_failed) {
            cx.lazy.live.late.hooks.push(assertion_failed);
        }
    } else {
        super::constructs::mark_hook(cx, assertion_failed);
    }
    true
}

/// What `throw new TypeError(message)` makes live, for the one lowering writes where a type assertion of
/// the program fails, where a symbol is joined ([`joins_symbols`]) or where a record has no text
/// ([`has_bare_records`]; velt_vir `throw_type_error`): the program may have no other error.
pub(super) fn live_type_error(cx: &mut Ctx, w: &mut super::Walk) {
    let Some(class) = cx.prelude_adt("TypeError") else {
        return;
    };
    let t = cx.ty.intern(TyKind::Adt(class, vec![]));
    w.types.push(t);
    w.formats.push(t);
    w.thrown.push(t);
    w.refs.extend(cx.adt(class).and_then(|a| a.ctor));
}

/// May live definition `d` join an array with a symbol in it (`xs.join()`, `xs.toString()`, `${xs}`)?
/// Lowering writes that join in the program's code and throws the `TypeError` there (velt_vir
/// template/symbol_join.rs). `d`'s part of `w` is from `from` on: the type arguments it gives, the
/// elements' type among them or that of the generic function which joins them, and what it prints or
/// makes a text of.
pub(super) fn joins_symbols(
    cx: &mut Ctx,
    d: DefId,
    w: &super::Walk,
    (targs, prints): (usize, usize),
) -> bool {
    if cx.ty.table.one_error.is_none() || !super::program_code(cx, d) {
        return false;
    }
    let texts = w.prints[prints..].iter().filter(|p| p.1).map(|p| p.0);
    let holds = |t: TyId| {
        if cx.lazy.live.without_symbol.contains(&t) {
            return false;
        }
        let found = holds_symbol(cx, t, 0);
        if !found {
            cx.lazy.live.without_symbol.insert(t);
        }
        found
    };
    (w.targs[targs..].iter().copied().chain(texts)).any(holds)
}

/// Is live definition `d` of a program with records without a prototype (`Object.create(null)`)? Lowering
/// tests each record it makes a text of there (`String(o)`), its own code's and std's for it, and throws
/// the `TypeError` itself (velt_vir js_string.rs `push_object_tag`).
pub(super) fn has_bare_records(cx: &Ctx, d: DefId) -> bool {
    cx.objects.null_proto_records && cx.ty.table.one_error.is_some() && super::program_code(cx, d)
}

/// Can a value of type `t` be a symbol, or an array, a tuple or a union with one?
fn holds_symbol(cx: &mut Ctx, t: TyId, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let parts = match cx.ty.kind(t) {
        TyKind::Symbol => return true,
        TyKind::Option(x, _) | TyKind::Array(x) | TyKind::Shared(x) => vec![*x],
        TyKind::Tuple(xs) => xs.clone(),
        TyKind::Adt(..) => cx.union_members(t).unwrap_or_default(),
        _ => return false,
    };
    parts.into_iter().any(|x| holds_symbol(cx, x, depth + 1))
}

/// Notes the facts std's prebuilt object notes in its code, which no walk sees (`crate::entries`).
pub(crate) fn note_facts(cx: &mut Ctx, facts: &[String]) {
    note_std_uses(cx, facts.to_vec(), vec![]);
    // std's prebuilt object, whose code no walk sees, may make one.
    if facts.iter().any(|f| f == THROWN_MADE) {
        live_thrown_value(cx);
    }
}

/// [`note_facts`], for each entry met: nothing where they are noted.
pub(crate) fn note_new_facts(cx: &mut Ctx, facts: &[String]) {
    let noted = &cx.lazy.live.std_noted;
    if !facts.iter().all(|f| noted.contains(f)) {
        note_facts(cx, facts);
    }
}

/// Makes the hooks `hooks` live, as those a construct demands (`crate::entries`).
pub(crate) fn mark_hooks(cx: &mut Ctx, hooks: &[DefId]) {
    for &d in hooks {
        super::mark(cx, d);
    }
}

/// Walks live definition `d` again: its body is another than the one walked (`crate::entries`).
pub(crate) fn walk_again(cx: &mut Ctx, d: DefId) {
    if cx.lazy.live.live.contains(&d) {
        cx.lazy.live.todo.push(d);
    }
}

/// The class of a thrown value that is no `Error` (std/lang/hooks/thrown.velt), a subclass of `Error`.
/// A live class's subclasses are live with it, as its values' glue dispatches over them. This one
/// reads what it holds through `any`, which makes most of std's code for `any` live; so where
/// nothing makes one, as in most programs, it is no subclass: a program with a `throw` or a function
/// value would check all of that otherwise (#7066). Only std's `thrownError` makes one, in a program
/// whose own code may throw such a value ([`note_thrown`]).
const THROWN_VALUE: &str = velt_common::std_item!(lang_hooks_thrown, "ThrownValue");
/// What says so (`stdUsed`), to std's code and to lowering ([`super::program_notes`]).
pub(super) const THROWN_MADE: &str = "thrownValue";
/// What says that the program keeps a rejecter (`crate::rejecters`), and that it calls what may be one
/// with a value that is no `Error`.
const KEPT: &str = "rejecterKept";
const GIVEN: &str = "rejecterGiven";
/// What says to lowering that live code calls `thrownError`: a program may give std a value to throw
/// and never throw one itself. Lowering calls it for an `any` only where the program does.
pub(super) const THROWN_CALLED: &str = "thrownError";

/// Notes it where live definition `d`, the program's own, may throw a value that is no `Error` or
/// give std one to throw (`crate::values_thrown`). `types`: those of its expressions. Std takes a value
/// to throw as an `any`, so where none of them holds one, nor a type parameter, it gives none, and its
/// body isn't looked through again.
pub(super) fn note_thrown(cx: &mut Ctx, d: DefId, types: &[TyId], noted: &mut Vec<String>) {
    let there = cx.lazy.live.std_noted.contains(THROWN_MADE);
    // (std's own tests are programs.)
    let module = |m: usize| &cx.modules[m];
    let own = match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => !module(f.module).is_std || module(f.module).path.ends_with(".test"),
        _ => !crate::any_iface_sites::std_def(cx, d),
    };
    if there || !own {
        return;
    }
    // (A class's defaults are no body.)
    let body = !matches!(cx.info[d.0 as usize], DefInfo::Adt(_));
    let may = !body || types.iter().any(|&t| !told(cx, t));
    debug_assert!(
        may || !crate::values_thrown::throws_value(cx, d)
            && !crate::values_thrown::may_reject_with_value(cx, d),
        "ICE: a body without an `any` throws a value"
    );
    if may && crate::values_thrown::throws_value(cx, d) {
        return noted.push(THROWN_MADE.to_string());
    }
    // A rejecter kept, and a call that may be one of it: either may be met first.
    let mut both = true;
    for (name, asked, here) in [
        (
            KEPT,
            true,
            crate::rejecters::keeps as fn(&Ctx, DefId) -> bool,
        ),
        (GIVEN, may, crate::values_thrown::may_reject_with_value),
    ] {
        let known = cx.lazy.live.std_noted.contains(name) || noted.iter().any(|n| n == name);
        let now = !known && asked && here(cx, d);
        if now {
            noted.push(name.to_string());
        }
        both &= known || now;
    }
    if both {
        noted.push(THROWN_MADE.to_string());
    }
}

/// Does type `t` hold no `any` and no type parameter, wherever it is in it: what a value of it is, or a
/// function of it takes, is told?
fn told(cx: &mut Ctx, t: TyId) -> bool {
    if cx.lazy.live.told.contains(&t) {
        return true;
    }
    let (mut seen, mut todo) = (FxHashSet::default(), vec![t]);
    while let Some(t) = todo.pop() {
        if cx.lazy.live.told.contains(&t) || !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        if cx.dynamic(t).is_some() || matches!(kind, TyKind::Param(_) | TyKind::Op(..)) {
            return false;
        }
        todo.extend(crate::types::contents(kind));
        todo.extend(cx.union_members(t).into_iter().flatten());
    }
    cx.lazy.live.told.extend(seen);
    true
}

fn is_thrown_value(cx: &Ctx, d: DefId) -> bool {
    def_name(cx, d).as_deref() == Some(THROWN_VALUE)
}

/// The subclasses of live class `d` that are live with it.
pub(super) fn subclasses(cx: &Ctx, d: DefId) -> Vec<DefId> {
    (cx.lazy.subclasses.get(&d).into_iter().flatten().copied())
        .filter(|&s| lives_with_its_base(cx, s))
        .collect()
}

/// Is class `s` live where its base is? Every subclass is, but [`THROWN_VALUE`] where none is made.
pub(super) fn lives_with_its_base(cx: &Ctx, s: DefId) -> bool {
    cx.lazy.live.std_noted.contains(THROWN_MADE) || !is_thrown_value(cx, s)
}

/// Is `d` a class that no code of the program makes a value of, whose methods weren't checked?
pub(crate) fn never_made(cx: &Ctx, d: DefId) -> bool {
    if !is_thrown_value(cx, d) {
        return false;
    }
    // By units, what the walk over the program found is kept.
    if let Some((_, _, live)) = &cx.lazy.units_live_memo {
        return !live.contains(&d);
    }
    let lazy = !cx.lazy.modules.is_empty() || cx.lazy.live.units;
    lazy && !cx.lazy.live.adts.contains(&d)
}

/// The class [`THROWN_VALUE`] is live.
fn live_thrown_value(cx: &mut Ctx) {
    let error = cx.prelude_adt("Error");
    let below = error.and_then(|e| cx.lazy.subclasses.get(&e));
    let class = below.and_then(|s| s.iter().copied().find(|&s| is_thrown_value(cx, s)));
    live_classes(cx, class);
}

#[cfg(test)]
mod names_tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    /// The names in the calls of `call` (`stdUsed("name")`) in the files under `dir` but its tests,
    /// which no program has.
    fn names(dir: &Path, call: &str, out: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                names(&path, call, out);
            } else if path.extension().is_some_and(|e| e == "velt")
                && !path.to_string_lossy().ends_with(".test.velt")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                for rest in text.split(call).skip(1) {
                    if let Some(name) = rest.strip_prefix("(\"").and_then(|r| r.split('"').next()) {
                        out.insert(name.to_string());
                    }
                }
            }
        }
    }

    /// [`super::NOTED_BY_STD`] is the names std waits for that its own code notes, no more and no
    /// fewer: a name only the check or lowering notes must not leave code unchecked (`writeAdded`
    /// behind `addedKeys` was left so, and lowering built it), and one std notes need not be checked.
    #[test]
    fn the_names_that_may_wait_are_those_std_notes() {
        let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        let (mut asked, mut noted) = (BTreeSet::new(), BTreeSet::new());
        names(&std, "stdUsed", &mut asked);
        names(&std, "noteStdUse", &mut noted);
        let both: Vec<&str> = asked.intersection(&noted).map(String::as_str).collect();
        assert_eq!(both, super::NOTED_BY_STD);
    }
}

//! Swap or restart: compares two versions' [`Facts`] per function key (docs/internals/design/hot-reload.md,
//! "Which edits hot-swap").
//!
//! A restart is needed when live state could meet code built for another shape of it:
//! - the module state's layout changed (a module-level `let` added or removed, or a slot's type
//!   changed): unchanged functions would read the running block by the old layout;
//! - a layout live data may have changed (a struct/class gained or lost a field, a closure's
//!   captures changed): some layout name lost a structure *and* gained another;
//! - the table of a type values may be held by changed (an `any` table's entries);
//! - a function's signature changed (frames on the stack would call it with the old ABI);
//! - `main` changed (its synchronous part already ran and will not run again);
//! - a function whose address live data may hold (closure, function value, vtable slot) was
//!   removed, or closures were inserted before existing ones (their numbers shifted);
//! - an ambiguous key changed.
//!
//! Otherwise the version is swapped in. The functions to compile are the changed and new ones,
//! plus every function that refers to a pinned function being recompiled (a parent poll
//! embedding a changed child's state, an async function's entry creating its new state, a handler
//! descriptor), transitively. Module state carries over when its key is the same
//! ([`shares_module_state`]): every edit that leaves the module-level declarations alone. An edit
//! that keeps the block's layout but changes an initializer also swaps: the changed initializers
//! run over the running block, and those that read what they make ([`super::refresh`]). An edit
//! that changes the layout restarts (`module_state_change`).

use rustc_hash::FxHashSet;
use velt_vir::fingerprint::Fingerprint;

use super::facts::{Facts, FunctionFacts};
use super::roles;

/// What to do with a new version.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Restart the program; the reason, for the user.
    Restart(String),
    /// Swap in these functions (keys of the new version).
    Swap(Vec<String>),
}

/// Compare the running version `old` with `new`.
pub(crate) fn classify(old: &Facts, new: &Facts) -> Decision {
    let of_an_edit: [Check; 2] = [main_change, removed_entry_point];
    decide(old, new, &of_an_edit)
}

/// [`classify`] where `new` is no edit, but what the sources of `old` give: `main` goes on as it is, whatever
/// `new` has for it, and so does a function that only `old` has, for the values that may still call it.
pub(crate) fn classify_same_sources(old: &Facts, new: &Facts) -> Decision {
    decide(old, new, &[])
}

/// Does the `main` of either use the modules' state? Left as it runs beside a version with a state of its own, it
/// would go on with the old one's.
pub(crate) fn main_has_state(old: &Facts, new: &Facts) -> bool {
    [old, new].iter().any(|f| {
        let mut users = f.module_state.iter().flat_map(|m| &m.users);
        users.any(|u| f.main.contains(u))
    })
}

type Check = fn(&Facts, &Facts) -> Option<String>;

fn decide(old: &Facts, new: &Facts, of_an_edit: &[Check]) -> Decision {
    let first: [Check; 5] = [
        ambiguous_change,
        layout_change,
        table_change,
        module_state_change,
        signature_change,
    ];
    let checks = (first.iter().chain(of_an_edit)).chain(&[shifted_closures as Check]);
    for check in checks {
        if let Some(reason) = check(old, new) {
            return Decision::Restart(reason);
        }
    }
    Decision::Swap(to_compile(old, new))
}

fn changed(old: &Facts, new: &Facts, key: &str) -> bool {
    match (old.funcs.get(key), new.funcs.get(key)) {
        (Some(a), Some(b)) => a.fingerprint != b.fingerprint,
        _ => true,
    }
}

fn ambiguous_change(old: &Facts, new: &Facts) -> Option<String> {
    let mut keys: Vec<&String> = new
        .funcs
        .keys()
        .chain(old.funcs.keys())
        .filter(|k| roles::is_ambiguous(k) && changed(old, new, k))
        .collect();
    keys.sort();
    keys.first().map(|k| ambiguous(k))
}

/// Why a version is not swapped in where one before the running one had another table.
pub(crate) const TABLES_CHANGED: &str = "the tables of some types changed";

/// Why a version is not swapped in, as [`classify`] and `kept::Kept::change` say it.
pub(crate) const MAIN_CHANGED: &str = "main changed (it already ran)";

pub(crate) fn ambiguous(key: &str) -> String {
    format!("`{}` has an ambiguous name", roles::display(key))
}

pub(crate) fn other_signature(key: &str) -> String {
    format!("the signature of {} changed", roles::display(key))
}

pub(crate) fn closures_shifted(parent: &str) -> String {
    format!("closures in {parent} were added or reordered")
}

/// A value made before the swap points at the table its version had for its type, and code tells
/// the type by that address and calls through its entries: where the edit changes a table (the
/// program's first `JSON.stringify` of an `any` adds an entry to each), no code takes both.
fn table_change(old: &Facts, new: &Facts) -> Option<String> {
    let mut names: Vec<&String> = (old.type_tables.iter())
        .filter(|(name, before)| {
            (new.type_tables.get(*name))
                .is_some_and(|after| !before.is_subset(after) && !after.is_subset(before))
        })
        .map(|(name, _)| name)
        .collect();
    // Another function or number in a slot; and one is filled in the one table there is of its contents:
    // where a program has two, neither is it.
    let other = |print: &Fingerprint| {
        let (Some(had), Some(now)) = (old.asked.get(print), new.asked.get(print)) else {
            return false;
        };
        let twice = new.repeated.contains(print) || old.repeated.contains(print);
        (now.iter()).any(|(at, what)| had.get(at).map_or(twice, |was| was != what))
    };
    let others: FxHashSet<&Fingerprint> = new.asked.keys().filter(|p| other(p)).collect();
    if !others.is_empty() {
        let of = |prints: &FxHashSet<Fingerprint>| prints.iter().any(|p| others.contains(p));
        names.extend((new.type_tables.iter()).filter(|t| of(t.1)).map(|t| t.0));
    }
    names.sort();
    (names.first()).map(|name| format!("the table of {} changed", roles::display_type(name)))
}

/// `module state gained a slot`, … when the state tuple's layout changed ([`layout_change`]
/// leaves it out: it would call it an anonymous `tuple`).
fn module_state_change(old: &Facts, new: &Facts) -> Option<String> {
    let before = old.module_state.as_ref()?.layout.as_ref()?;
    let after = new.module_state.as_ref()?.layout.as_ref()?;
    if before.0 == after.0 {
        return None;
    }
    Some(match after.1.cmp(&before.1) {
        std::cmp::Ordering::Greater => "module state gained a slot".to_string(),
        std::cmp::Ordering::Less => "module state lost a slot".to_string(),
        std::cmp::Ordering::Equal => "the type of a module state slot changed".to_string(),
    })
}

fn layout_change(old: &Facts, new: &Facts) -> Option<String> {
    let mut names: Vec<&String> = old.layouts.keys().collect();
    names.sort();
    for name in names {
        let (Some(before), Some(after)) = (old.layouts.get(name), new.layouts.get(name)) else {
            continue;
        };
        let lost = before
            .keys()
            .find(|s| !after.contains_key(*s) && !is_state(old, s));
        let gained = after
            .keys()
            .find(|s| !before.contains_key(*s) && !is_state(new, s));
        if let (Some(lost), Some(gained)) = (lost, gained) {
            return Some(describe_layout_change(name, before[lost], after[gained]));
        }
    }
    None
}

/// Is `spelling` the layout of `facts`' module state (`module_state_change`)?
fn is_state(facts: &Facts, spelling: &str) -> bool {
    (facts.module_state.as_ref())
        .is_some_and(|m| m.layout.as_ref().is_some_and(|l| l.0 == spelling))
}

/// `Point gained a field`, `the captures of main::{closure#0} changed`, … (from the field
/// counts of a lost and a gained layout).
fn describe_layout_change(name: &str, before: usize, after: usize) -> String {
    if let Some(closure) = name.strip_suffix(" env") {
        return format!("the captures of {closure} changed");
    }
    let shown = name.strip_suffix(" object").unwrap_or(name);
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => format!("{shown} gained a field"),
        std::cmp::Ordering::Less => format!("{shown} lost a field"),
        std::cmp::Ordering::Equal => format!("the layout of {shown} changed"),
    }
}

fn signature_change(old: &Facts, new: &Facts) -> Option<String> {
    let mut keys: Vec<&String> = new.funcs.keys().collect();
    keys.sort();
    keys.into_iter()
        .find(|k| {
            old.funcs
                .get(*k)
                .is_some_and(|f| f.signature != new.funcs[*k].signature)
        })
        .map(|k| other_signature(k))
}

fn main_change(old: &Facts, new: &Facts) -> Option<String> {
    let mut keys: Vec<&String> = old.main.union(&new.main).collect();
    keys.sort();
    let other = |k: &String| {
        let code = old.main_code.get(k).zip(new.main_code.get(k));
        changed(old, new, k) && code.is_none_or(|(a, b)| a != b)
    };
    keys.into_iter()
        .find(|k| other(k))
        .map(|_| MAIN_CHANGED.to_string())
}

fn removed_entry_point(old: &Facts, new: &Facts) -> Option<String> {
    let gone = |k: &str| !new.funcs.contains_key(k) || new.unused.contains(k);
    removed(old, gone)
}

/// What is said where a function whose address `old` takes is `gone` from the version after it: of
/// one of the program's rather than of one made for it. A closure that captures something else now is
/// another one from then on: a value of the one before runs its old code, which knows its environment
/// (`Facts::leaving`). So does one of std's own, which no edit changes (what the program gave the cycle
/// collector to call at a task's end), and glue: it is made from its type alone, and values of a type that
/// is another now restart the program anyway.
pub(crate) fn removed(old: &Facts, gone: impl Fn(&str) -> bool) -> Option<String> {
    let key = (old.address_taken.iter().map(String::as_str))
        .filter(|k| !roles::is_pinned(k) && !old.unused.contains(*k) && gone(k))
        .filter(|k| {
            let name = roles::display(roles::within(k));
            !old.leaving.iter().any(|of| name.starts_with(of.as_str()))
        })
        .filter(|k| !k.starts_with("_G") && !roles::is_stds_own(k))
        // (One in a slot that the program asks for no more is called by nobody.)
        .filter(|k| !velt_vir::asked_slots::fills_one(k))
        .min_by_key(|k| (k.starts_with("_G"), *k))?;
    let name = roles::display(roles::within(key));
    Some(format!(
        "{name} was removed, but live values may still call it"
    ))
}

/// A live closure would run another closure's code where one of them is now what another was
/// ([`moved_closures`]). Each keeps its number over the versions (velt_sema `ClosureNames`), so an
/// edit seldom does that.
fn shifted_closures(old: &Facts, new: &Facts) -> Option<String> {
    let both = (new.funcs.iter()).filter_map(|(k, now)| {
        let was = old.funcs.get(k)?;
        (was.fingerprint != now.fingerprint).then_some((k.as_str(), was, now))
    });
    moved_closures(both).map(|parent| closures_shifted(&parent))
}

/// The parent, in order of names, of a closure whose code is now what another one of it that
/// changed too had: two changed places, or one was removed before it and one added after. `changed`:
/// the functions both versions have with other code, before and now. (One moved and edited in the
/// same save can't be told from an edit.)
pub(crate) fn moved_closures<'a>(
    changed: impl Iterator<Item = (&'a str, &'a FunctionFacts, &'a FunctionFacts)>,
) -> Option<String> {
    let mut was: FxHashSet<(String, Fingerprint)> = FxHashSet::default();
    let mut now = vec![];
    for (key, before, after) in changed {
        let (Some(b), Some(a)) = (before.unnumbered, after.unnumbered) else {
            continue;
        };
        let closure = roles::closure_code(key).filter(|_| a != b);
        if let Some((parent, _)) = closure.and_then(roles::closure_slot) {
            was.insert((parent.clone(), b));
            now.push((parent, a));
        }
    }
    let moved = now.into_iter().filter(|closure| was.contains(closure));
    moved.map(|(parent, _)| parent).min()
}

/// Whether `new` keeps the module state block of `old`, the running version: both have module
/// state with the same layout and slot names (`facts::ModuleState::key`). The values in the block
/// are then what `new`'s code would have made of them (#2654), but for the slots whose
/// initializers changed ([`super::refresh`]). Otherwise `new`'s code gets a block of its own,
/// initialized by its own initializers when first reached.
pub(crate) fn shares_module_state(old: &Facts, new: &Facts) -> bool {
    match (&old.module_state, &new.module_state) {
        (Some(a), Some(b)) => a.key == b.key,
        _ => false,
    }
}

/// The functions both versions have, with code that may make other values: not those that only call
/// std's hooks in the hook library now, or in the program again ([`FunctionFacts::makes`]).
///
/// [`FunctionFacts::makes`]: super::facts::FunctionFacts::makes
pub(crate) fn changed_functions(old: &Facts, new: &Facts) -> Vec<String> {
    (new.funcs.iter())
        .filter(|(k, f)| (old.funcs.get(*k)).is_some_and(|o| o.makes != f.makes))
        .map(|(k, _)| k.clone())
        .collect()
}

/// Changed and new functions plus, transitively, the functions referring to a pinned function
/// that is recompiled.
fn to_compile(old: &Facts, new: &Facts) -> Vec<String> {
    let mut dirty: FxHashSet<&String> = new.funcs.keys().filter(|k| changed(old, new, k)).collect();
    if !shares_module_state(old, new) {
        dirty.extend(new.module_state.iter().flat_map(|m| &m.users));
    }
    loop {
        let more: Vec<&String> = new
            .funcs
            .iter()
            .filter(|(k, f)| !dirty.contains(k) && f.pinned_refs.iter().any(|r| dirty.contains(r)))
            .map(|(k, _)| k)
            .collect();
        if more.is_empty() {
            break;
        }
        dirty.extend(more);
    }
    let mut keys: Vec<String> = dirty.into_iter().cloned().collect();
    keys.sort();
    keys
}

//! Swap or restart: compares two versions' [`Facts`] per function key (docs/internals/design/hot-reload.md,
//! "Which edits hot-swap").
//!
//! A restart is needed when live state could meet code built for another shape of it:
//! - the module state's layout changed otherwise than by slots at its end (`facts::ModuleState::takes`):
//!   unchanged functions would read the running block by the old layout;
//! - a layout live data may have changed (a struct/class gained or lost a field, a closure's
//!   captures changed): some layout name lost a structure *and* gained another;
//! - the table of a type values may be held by changed (an `any` table's entries);
//! - the signature of a function whose address live data may hold changed (old values would call it with the
//!   old ABI; one that is only called by name gets a new slot, and frames on the stack keep the old);
//! - `main` changed (its synchronous part already ran and will not run again);
//! - a function of the program's own whose address live data may hold (closure, function value, vtable
//!   slot) was removed, or closures were inserted before existing ones (their numbers shifted);
//! - something an earlier version had is there again, and otherwise ([`super::left`]);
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
use super::left::{Layouts, Tables};
use super::roles;

/// What to do with a new version.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Restart the program; the reason, for the user.
    Restart(String),
    /// Swap in these functions (keys of the new version).
    Swap(Vec<String>),
}

/// Why the function of this key gets no slot of its own where it is called otherwise
/// ([`super::left::Left::shares_slot`]); `None`: it gets one.
type Shares<'a> = &'a dyn Fn(&str) -> Option<Shared>;

/// See [`Shares`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Shared {
    /// A value may call it, a promise it made may be held, or it is known by its code.
    Held,
    /// A loop that may still run calls it.
    Again,
}

/// Compare the running version `old` with `new`. `same_sources`: `new` is no edit, but what the sources of `old`
/// give. `main` goes on as it is then, whatever `new` has for it, and so does a function that only `old` has, for
/// the values that may still call it. `shares`: which functions get no slot of their own where they are called
/// otherwise? `callers`: those of the ones that do.
pub(crate) fn classify(
    old: &Facts,
    new: &Facts,
    same_sources: bool,
    (shares, callers): (Shares, &[String]),
) -> Decision {
    let first: [Check; 4] = [
        ambiguous_change,
        layout_change,
        table_change,
        module_state_change,
    ];
    let of_an_edit: &[Check] = match same_sources {
        true => &[],
        false => &[main_change, removed_entry_point],
    };
    let why = (first.iter().find_map(|check| check(old, new)))
        .or_else(|| signature_change(old, new, shares))
        .or_else(|| of_an_edit.iter().find_map(|check| check(old, new)))
        .or_else(|| shifted_closures(old, new));
    match why {
        Some(why) => Decision::Restart(why),
        None => Decision::Swap(to_compile(old, new, callers)),
    }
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

/// Every reason for a restart: one of each kind, and all functions with another signature.
pub(crate) fn reasons(old: &Facts, new: &Facts, shares: Shares) -> Vec<String> {
    let checks: [Check; 7] = [
        ambiguous_change,
        layout_change,
        table_change,
        module_state_change,
        main_change,
        removed_entry_point,
        shifted_closures,
    ];
    let mut all: Vec<String> = checks.iter().filter_map(|of| of(old, new)).collect();
    let held =
        other_signatures(old, new).filter_map(|key| Some(other_signature(key, shares(key)?)));
    all.extend(held);
    all
}

/// The functions both have, of which each has another signature.
fn other_signatures<'a>(old: &'a Facts, new: &'a Facts) -> impl Iterator<Item = &'a String> {
    (new.funcs.iter())
        .filter(|(key, now)| {
            old.funcs
                .get(*key)
                .is_some_and(|f| f.signature != now.signature)
        })
        .map(|(key, _)| key)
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

/// Why a version is not swapped in, as [`classify`] and `kept::Kept::change` say it.
pub(crate) const MAIN_CHANGED: &str = "main changed (it already ran)";

pub(crate) fn ambiguous(key: &str) -> String {
    format!("`{}` has an ambiguous name", roles::display(key))
}

pub(crate) fn other_signature(key: &str, shared: Shared) -> String {
    let name = roles::display(roles::within(key));
    match shared {
        Shared::Held => format!("the signature of {name} changed"),
        Shared::Again => {
            format!("the signature of {name} changed, which a loop that may still run calls")
        }
    }
}

pub(crate) fn closures_shifted(parent: &str) -> String {
    format!("closures in {parent} were added or reordered")
}

/// A value made before the swap points at the table its version had for its type, and code tells
/// the type by that address and calls through its entries: where the edit changes a table (the
/// program's first `JSON.stringify` of an `any` adds an entry to each), no code takes both.
fn table_change(old: &Facts, new: &Facts) -> Option<String> {
    other_table(&old.type_tables, &new.type_tables)
}

/// [`table_change`] of the types both have.
pub(super) fn other_table(old: &Tables, new: &Tables) -> Option<String> {
    let name = (old.iter())
        .filter(|(name, before)| {
            (new.get(*name))
                .is_some_and(|after| !before.is_subset(after) && !after.is_subset(before))
        })
        .map(|(name, _)| name)
        .min();
    name.map(|name| format!("the table of {} changed", roles::display_type(name)))
}

/// Why an edit of what module-level variables start with restarts a program with isolates.
pub(super) const COPIED: &str = "workers have copies of the module state that the edit changes";

/// `module state gained a slot`, … when the state tuple's layout changed ([`layout_change`]
/// leaves it out).
fn module_state_change(old: &Facts, new: &Facts) -> Option<String> {
    let (old, new) = (old.module_state.as_ref()?, new.module_state.as_ref()?);
    if old.takes(new).is_some() {
        return None;
    }
    if (old.copied() || new.copied()) && old.key != new.key {
        return Some(COPIED.to_string());
    }
    let (before, after) = (old.layout.as_ref()?, new.layout.as_ref()?);
    // (A slot less may leave its place: velt_sema `closure_names/slots.rs`. Other names in the same layout are other
    // variables: a block of their own would start all others over.)
    if before == after && old.names() == new.names() {
        return None;
    }
    Some(match after.1.cmp(&before.1) {
        std::cmp::Ordering::Greater => "module state gained a slot".to_string(),
        std::cmp::Ordering::Less => "module state lost a slot".to_string(),
        std::cmp::Ordering::Equal => "the type of a module state slot changed".to_string(),
    })
}

fn layout_change(old: &Facts, new: &Facts) -> Option<String> {
    other_layout(&old.layouts, &new.layouts)
}

/// A name both have, of which each has a layout the other hasn't; not the module state's.
pub(super) fn other_layout(old: &Layouts, new: &Layouts) -> Option<String> {
    let both = |name: &&String| new.contains_key(*name) && *name != velt_vir::STATE_AGG_NAME;
    let mut names: Vec<&String> = old.keys().filter(both).collect();
    names.sort();
    names.into_iter().find_map(|name| {
        let (before, after) = (&old[name], &new[name]);
        let lost = (before.iter()).find(|(s, _)| !after.contains_key(*s))?;
        let gained = (after.iter()).find(|(s, _)| !before.contains_key(*s))?;
        Some(describe_layout_change(name, *lost.1, *gained.1))
    })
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

fn signature_change(old: &Facts, new: &Facts, shares: Shares) -> Option<String> {
    let first = other_signatures(old, new).filter_map(|key| Some((key, shares(key)?)));
    first
        .min()
        .map(|(key, shared)| other_signature(key, shared))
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
    removed(old, |k| is_gone(new, k))
}

pub(super) fn is_gone(new: &Facts, key: &str) -> bool {
    !new.funcs.contains_key(key) || new.unused.contains(key)
}

/// Are the values of closure `key` counted, and those made before the version after `old` keep its code?
pub(super) fn leaves(old: &Facts, key: &str) -> bool {
    let name = roles::display(roles::within(key));
    old.leaving.iter().any(|of| name.starts_with(of.as_str()))
}

/// The functions of the program's own whose address `old` takes and that are `gone`, but for those it counts.
pub(super) fn given_away<'a>(
    old: &'a Facts,
    gone: &'a dyn Fn(&str) -> bool,
) -> impl Iterator<Item = &'a String> {
    (old.address_taken.iter())
        .filter(|k| !roles::is_pinned(k) && !old.unused.contains(*k) && gone(k))
        .filter(|k| !roles::is_of_std(k) && !leaves(old, k))
}

/// What is said where a function whose address `old` takes is `gone` from the version after it. Of the
/// program's own alone: a handler that was taken out would go on being called, with no word. The rest stays
/// for the values that may call it ([`super::left`]). A closure that captures something else now is another one
/// from then on: a value of the one before runs its old code, which knows its environment (`Facts::leaving`).
pub(crate) fn removed(old: &Facts, gone: impl Fn(&str) -> bool) -> Option<String> {
    let first = given_away(old, &gone).min_by_key(|k| (k.starts_with("_G"), *k))?;
    let key = match old.notes_gone {
        true => super::gone::stands(old, &gone)?,
        false => first,
    };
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
/// `callers`: those of functions that get another slot ([`super::left::callers`]).
fn to_compile(old: &Facts, new: &Facts, callers: &[String]) -> Vec<String> {
    let mut dirty: FxHashSet<&String> = new.funcs.keys().filter(|k| changed(old, new, k)).collect();
    dirty.extend(callers);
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

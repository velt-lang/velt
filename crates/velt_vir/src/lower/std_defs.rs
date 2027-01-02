//! How lowering finds std's definitions: the hooks of velt_common's table (`std_hook!`) and the
//! few other std items it names (`std_item!`), all by qualified name (#2197).
//!
//! A hook is in a program in one of three ways, and lowering asks for it through the function
//! that says which one it needs:
//! - [`Cx::std_hook`]: lowering cannot do without it, so it is an internal error when std lacks it.
//! - [`Cx::std_hook_if_loaded`]: the feature it implements is in the program only when its module
//!   is (a program without `Proxy` has no array prototype to read). Its module not loaded, the
//!   feature is off; its module loaded *without* it (a renamed or removed hook) is an internal
//!   error naming both, never a silent switch to other code.
//! - [`Cx::std_hook_live`]: as `std_hook_if_loaded`, and only where sema checked it (lazy std
//!   leaves a hook unchecked where no live code needs it: velt_sema `lazy_std`).
//!
//! A module loaded under a second name (#3731: `std/../../…/std/lang/hooks/sched_all`, a path
//! that reached std by another spelling) has its definitions under that name, so its canonical
//! module is not loaded. A hook missing under its canonical name whose item is there under such a
//! name (a module the loader named as std's, `std/../…`, whose path ends in `/` and the canonical
//! module) is an internal error naming both, in each of the three, and not a feature switched
//! off (#3745). A program's own module under a `std` directory is not such a name.
//!
//! The built-in methods of an `any` are the hook table's `method(…)` rows, found as above. A std
//! function named by a receiver's prefix without a row (`anyStr_trimLeft`), which lowering would
//! never call, is an internal error in any program that loads its module (`unlisted_method`).

#[path = "not_there.rs"]
pub(super) mod not_there;
use not_there::By;

use std::cell::OnceCell;
use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::whole::Whole;
use super::{ice, Cx};
use crate::lower::record::Overview;

/// std's definitions by qualified name, and the modules they come from. It borrows nothing of the
/// program: a save that changes only values of literals keeps it (kept.rs).
#[derive(Default)]
pub(super) struct StdDefs {
    by_name: ByName,
    /// The modules (`std/lang/hooks/array_view`) with at least one function or class here.
    modules: FxHashSet<String>,
    /// Modules loaded under a second name: the canonical std module (`std/lang/hooks/sched_all`)
    /// to the name it has here (`std/../../…/std/lang/hooks/sched_all`).
    second_names: FxHashMap<String, String>,
    /// What holds an error's `cause` ([`Cx::no_cause`]), in a program that gives none: the class,
    /// and the type of its options.
    no_cause: Option<(DefId, Option<DefId>)>,
    /// The prelude's `JsonError` (json.rs), once asked for.
    pub(super) json_error: OnceCell<Option<DefId>>,
}

/// The first function or class of each name, as a scan finds it: by the hash of the name, which the
/// definition itself has.
#[derive(Default, PartialEq)]
struct ByName {
    first: FxHashMap<u64, DefId>,
    /// Those whose hash another name had first.
    others: Vec<DefId>,
}

fn hash_of(name: &str) -> u64 {
    let mut hasher = FxHasher::default();
    name.hash(&mut hasher);
    hasher.finish()
}

/// The name of a function or a class that is there.
fn name_of(def: &hir::Def) -> Option<&str> {
    match def {
        hir::Def::Fn(f) => Some(&f.name),
        hir::Def::Adt(a) if !a.absent => Some(&a.name),
        _ => None,
    }
}

impl ByName {
    /// Adds the definition `d` of `defs`, named `name`, unless one before it has that name.
    fn add(&mut self, defs: &hir::Defs, name: &str, d: DefId) {
        let named = |d: &DefId| name_of(&defs[d.0 as usize]) == Some(name);
        match self.first.entry(hash_of(name)) {
            Entry::Vacant(e) => _ = e.insert(d),
            Entry::Occupied(e) if named(e.get()) || self.others.iter().any(named) => {}
            Entry::Occupied(_) => self.others.push(d),
        }
    }

    fn get(&self, defs: &hir::Defs, name: &str) -> Option<DefId> {
        let named = |d: &&DefId| name_of(&defs[d.0 as usize]) == Some(name);
        let first = self.first.get(&hash_of(name))?;
        (Some(first).filter(named))
            .or_else(|| self.others.iter().find(named))
            .copied()
    }
}

/// The canonical std module whose second name `module` is: what follows its last `/std/`, for a
/// module the loader named as std's (`std/…`) by a path that leaves std's root
/// (`std/../../x/std/lang/a` → `std/lang/a`, #3731). A program's own module under a `std`
/// directory (`vendor/std/lang/a`) is not std's: the loader names it from the program's root.
fn canonical_std_module(module: &str) -> Option<&str> {
    if !module.starts_with("std/../") {
        return None;
    }
    let at = module.rfind("/std/")?;
    Some(&module[at + 1..])
}

/// std function `name` (its item `item`) named as a built-in method of an `any` (`anyStr_trim`)
/// without a row of the hook table: an internal error, since lowering takes a receiver's methods
/// from its rows only and would leave this one silently not there. Only std's modules are asked:
/// a program's own function may have any name (the loader reserves `std/…` for std).
fn unlisted_method(name: &str, item: &str) {
    if let Some(r) = velt_common::std_hooks::any_methods::unlisted(item) {
        ice(format_args!(
            "std function `{name}` is named as a built-in method of an `any` ({r:?}) but is no \
             `method({r:?})` row of the hook table (velt_common std_hooks/any_methods.rs)"
        ));
    }
}

/// The module and the item of a definition's `name` (`std/fs::open`), as `split_once("::")` says;
/// `last` is a module it may well be of.
pub(super) fn module_of<'n>(name: &'n str, last: &str) -> Option<(&'n str, &'n str)> {
    let rest = name.strip_prefix(last).filter(|_| !last.is_empty());
    if let Some(item) = rest.and_then(|r| r.strip_prefix("::")) {
        return Some((&name[..last.len()], item));
    }
    split(name)
}

/// `name.split_once("::")`, by the first colon where that is it: each search for a text sets up a
/// searcher, and lowering asks for hooks thousands of times.
fn split(name: &str) -> Option<(&str, &str)> {
    let (module, rest) = name.split_once(':')?;
    match rest.strip_prefix(':') {
        Some(item) => Some((module, item)),
        None => name.split_once("::"),
    }
}

/// `ErrorExtras` (std/prelude/errors.velt) and the type of its `given`, `ErrorOptions` as it is laid
/// out: an interface of fields alone is an object type of its own.
fn cause_holders(
    hir: Whole<'_>,
    defs: &StdDefs,
    o: Overview<'_>,
) -> Option<(DefId, Option<DefId>)> {
    let name = velt_common::std_item!(prelude_error, "ErrorExtras");
    let extras = defs.by_name.get(hir.all_defs(o), name)?;
    let hir::Def::Adt(a) = hir.def(extras) else {
        return None;
    };
    let given = a.fields.iter().find(|f| f.name == "given").map(|f| f.ty);
    let class = |t: TyId| match hir.types().kind(t) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    };
    let options = given.and_then(|t| match hir.types().kind(t) {
        TyKind::Option(t, _) => class(*t),
        _ => class(t),
    });
    Some((extras, options))
}

impl StdDefs {
    /// Is there a function or a class of this name among `defs`, the program's?
    pub(super) fn has(&self, defs: &hir::Defs, name: &str) -> bool {
        self.by_name.get(defs, name).is_some()
    }

    /// Is the module of the qualified name `name` loaded?
    pub(super) fn has_module(&self, name: &str) -> bool {
        self.modules.contains(split(name).map_or(name, |(m, _)| m))
    }

    /// Is it what `other` is, but for what was asked for since?
    pub(super) fn same(&self, other: &StdDefs) -> bool {
        self.by_name == other.by_name
            && self.modules == other.modules
            && self.second_names == other.second_names
            && self.no_cause == other.no_cause
    }

    /// Those of the program `hir`.
    pub(super) fn of(hir: Whole<'_>, o: Overview<'_>) -> StdDefs {
        let all = hir.all_defs(o);
        let mut defs = StdDefs::default();
        // The module of the definition before: a module's definitions follow each other.
        let mut last = "";
        for (i, d) in all.iter().enumerate() {
            let Some(name) = name_of(d) else {
                continue;
            };
            defs.by_name.add(all, name, DefId(i as u32));
            // A hook its prebuilt object defines: declared, its module not loaded for it.
            if hir.is_hook_entry(DefId(i as u32)) {
                continue;
            }
            if let Some((module, item)) = module_of(name, last) {
                // A module's own functions only: not a closure in one (`anyArr_sort::{closure#0}`).
                if item.starts_with("any")
                    && matches!(d, hir::Def::Fn(_))
                    && module.starts_with("std/")
                    && !item.contains("::")
                {
                    unlisted_method(name, item);
                }
                if std::mem::replace(&mut last, module) == module {
                    continue;
                }
                if defs.modules.insert(module.to_string()) {
                    if let Some(canonical) = canonical_std_module(module) {
                        (defs.second_names.entry(canonical.to_string()))
                            .or_insert_with(|| module.to_string());
                    }
                }
            }
        }
        if !hir.gives_cause() {
            defs.no_cause = cause_holders(hir, &defs, o);
        }
        defs
    }
}

impl Cx<'_> {
    pub(super) fn std_defs(&self, o: Overview<'_>) -> &StdDefs {
        self.prelude_defs.get_or_init(|| StdDefs::of(self.hir, o))
    }

    /// Is `d` a type that holds the `cause` of an error, in a program that gives no error one: what
    /// an error keeps of it, or the options its constructor takes? Nothing the program makes is in
    /// a value of it, so it refers to no object and runs no code when it goes.
    pub(super) fn no_cause(&self, d: DefId) -> bool {
        crate::lower::record::answer("no_cause", d, |o| {
            let holders = self.std_defs(o).no_cause;
            holders.is_some_and(|(extras, options)| extras == d || options == Some(d))
        })
    }

    /// Is `t` the type of the options an error's constructor takes, in a program that gives no error
    /// a cause? It has no value of it: code that needs one never runs.
    pub(super) fn never_made(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        self.never_made_def(*d)
    }

    /// [`Self::never_made`] of the type `d` defines.
    pub(super) fn never_made_def(&self, d: DefId) -> bool {
        crate::lower::record::answer("never_made", d, |o| {
            let holders = self.std_defs(o).no_cause;
            holders.is_some_and(|(_, options)| options == Some(d))
        })
    }

    /// The function or class named `name` (qualified: `std/lang/hooks/array_view::ArrayView`),
    /// if the program has one. Lowering asks for a hook through [`Self::std_hook`],
    /// [`Self::std_hook_if_loaded`] or [`Self::std_hook_live`], which say what its absence means.
    pub(in crate::lower) fn prelude_def(&self, name: &str) -> Option<DefId> {
        let found =
            crate::lower::record::answer("std_def", name, |o| self.find_prelude_def(name, o));
        self.note_asked(By::Name, name, found)
    }

    fn find_prelude_def(&self, name: &str, o: Overview<'_>) -> Option<DefId> {
        (self.std_defs(o).by_name).get(self.hir.all_defs(o), name)
    }

    /// The method with the qualified name `name` (`Map.set`).
    pub(in crate::lower) fn method_named(&self, name: &str) -> Option<DefId> {
        let found = super::record::answer("method_named", name, |o| {
            self.def_where(
                o,
                |d| matches!(d, hir::Def::Fn(f) if f.name == name && f.self_ty.is_some()),
            )
        });
        self.note_asked(By::Method, name, found)
    }

    /// The function with the qualified name `name`, a closure in one too.
    pub(in crate::lower) fn fn_named(&self, name: &str) -> Option<DefId> {
        let found = super::record::answer("fn_named", name, |o| {
            self.def_where(o, |d| matches!(d, hir::Def::Fn(f) if f.name == name))
        });
        self.note_asked(By::Function, name, found)
    }

    /// The type with fields and the qualified name `name`, loaded or not.
    pub(in crate::lower) fn class_named(&self, name: &str) -> Option<DefId> {
        let found = super::record::answer("class_named", name, |o| {
            self.def_where(o, |d| matches!(d, hir::Def::Adt(a) if a.name == name))
        });
        self.note_asked(By::Class, name, found)
    }

    /// [`Self::class_named`] whose module the program loads.
    pub(in crate::lower) fn class_loaded(&self, name: &str) -> Option<DefId> {
        let found = super::record::answer("class_loaded", name, |o| {
            self.def_where(
                o,
                |d| matches!(d, hir::Def::Adt(a) if !a.absent && a.name == name),
            )
        });
        self.note_asked(By::Class, name, found)
    }

    /// `found`, asked for `by` the name `name`; that it isn't there is noted (not_there.rs).
    fn note_asked(&self, by: By, name: &str, found: Option<DefId>) -> Option<DefId> {
        if found.is_none() {
            self.note_not_there(by, name);
        }
        found
    }

    /// The first definition that `is` it.
    fn def_where(&self, o: Overview<'_>, is: impl Fn(&hir::Def) -> bool) -> Option<DefId> {
        let i = self.hir.all_defs(o).iter().position(is)?;
        Some(DefId(i as u32))
    }

    /// Does the program load the module of the qualified name `name`?
    pub(in crate::lower) fn std_module_loaded(&self, name: &str) -> bool {
        let ask = |o: Overview<'_>| self.find_std_module_loaded(name, o);
        let loaded = crate::lower::record::answer("std_module", name, ask);
        if !loaded {
            self.note_not_there(By::Module, name);
        }
        loaded
    }

    fn find_std_module_loaded(&self, name: &str, o: Overview<'_>) -> bool {
        self.std_defs(o).has_module(name)
    }

    /// Hook `name`, missing under its canonical name, found under a second name of its module:
    /// an internal error naming both.
    fn under_second_name(&self, name: &str) {
        let (defs, all) = super::record::table(|o| (self.std_defs(o), self.hir.all_defs(o)));
        if defs.second_names.is_empty() {
            return;
        }
        let Some((module, item)) = split(name) else {
            return;
        };
        let Some(second) = defs.second_names.get(module) else {
            return;
        };
        let found = format!("{second}::{item}");
        if defs.by_name.get(all, &found).is_some() {
            ice(format_args!(
                "std hook `{name}` missing, found as `{found}`: its module is loaded under a \
                 second name"
            ));
        }
    }

    /// std's definition `name` (a qualified name from `std_hook!` or `std_item!`), which lowering
    /// cannot do without.
    pub(super) fn std_hook(&self, name: &str) -> DefId {
        self.prelude_def(name).unwrap_or_else(|| {
            self.under_second_name(name);
            ice(format_args!("std hook `{name}` missing"))
        })
    }

    /// Hook `name` where the program loads its module; `None` where it doesn't (the feature is
    /// not in the program). Its module loaded without it, or the hook found only under a second
    /// name of its module, is an internal error.
    pub(super) fn std_hook_if_loaded(&self, name: &str) -> Option<DefId> {
        match self.prelude_def(name) {
            Some(d) => Some(d),
            None if self.std_module_loaded(name) => ice(format_args!(
                "std hook `{name}` missing from its module, which the program loads"
            )),
            None => {
                self.under_second_name(name);
                None
            }
        }
    }

    /// Does `work` have no version for the lock's read mode: the program has no lock set, or it is
    /// found by its symbol?
    pub(super) fn has_one_version(&self, work: &super::Work) -> bool {
        let declared = matches!(work, super::Work::Fn(d, _) | super::Work::Tracked(d, ..)
            if self.hir.entry_of(*d).is_some());
        !self.has_lock_set() || declared || self.found_by_symbol(work)
    }

    /// Is `work` one of the hooks the optimizer or a backend finds by their plain symbol (velt_opt
    /// `heap_calls`: the allocator's, and the ends of the process; `==`, the order and the hash of
    /// strings, which velt_codegen_llvm `strings.rs` and velt_opt `map_probe` know)? They have one
    /// version, also in a program with a lock set: none counts an object, and a version of another name
    /// would not be found. The program would call the runtime's allocator and skip the checking
    /// allocator's end (`heapAlloc_K`), and call `strEquals_R` for each key a reader looks up.
    fn found_by_symbol(&self, work: &super::Work) -> bool {
        const HOOKS: [&str; 8] = [
            velt_common::std_hook!(heap_alloc),
            velt_common::std_hook!(heap_realloc),
            velt_common::std_hook!(heap_free),
            velt_common::std_hook!(heap_exit),
            velt_common::std_hook!(process_exit),
            crate::math::STR_EQUALS,
            crate::math::STR_HASH,
            crate::math::STR_COMPARE,
        ];
        match work {
            super::Work::Fn(d, targs) if targs.is_empty() => {
                HOOKS.contains(&self.fn_def(*d).name.as_str())
            }
            _ => false,
        }
    }

    /// [`Self::std_hook_if_loaded`], and `None` too where sema left it unchecked.
    pub(super) fn std_hook_live(&self, name: &str) -> Option<DefId> {
        self.std_hook_if_loaded(name).filter(|d| self.has_code(*d))
    }
}

#[cfg(test)]
mod tests {
    use super::{module_of, split};

    #[test]
    fn a_name_is_split_where_split_once_does() {
        let names = [
            "std/fs::open",
            "std/lang/hooks/any_array::anyArr_sort::{closure#0}",
            "main",
            "a:b::c",
            "a:b",
            "::x",
            "x::",
            "std/fs",
            "std/fs2::open",
            "",
        ];
        for name in names {
            assert_eq!(split(name), name.split_once("::"), "{name}");
            for last in ["", "std/fs", "std/lang/hooks/any_array", "a", "x", "main"] {
                assert_eq!(
                    module_of(name, last),
                    name.split_once("::"),
                    "{name} {last}"
                );
            }
        }
    }
}

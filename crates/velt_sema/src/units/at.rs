//! Where std's unit is kept on disk (`super::disk`, `super::std_facts`), and whether a check by
//! units says what it did with it.
//!
//! With `VELT_UNITS=2` that is `VELT_UNITS_DISK`, and the check says on the standard error when
//! no unit serves it. In a debug build, and with `VELT_UNITS=auto` also in a check and a release
//! build, the driver gives the directory ([`units_auto`]), the build cache's. Such a check is
//! silent, as the program's user asked for nothing (`VELT_UNITS_SAY` makes it speak).
//!
//! A toolchain carries a unit of its std in a directory of its own, which is only read: the driver
//! names it for the key it is kept under ([`units_shipped`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static AUTO: OnceLock<Option<PathBuf>> = OnceLock::new();

/// This process checks by units where `dir` keeps a unit of std that serves the check
/// (a debug build, `VELT_UNITS=auto`), and as a whole program otherwise, without a word about it.
pub fn units_auto(dir: Option<PathBuf>) {
    let _ = AUTO.set(dir);
}

/// A key of std's sources (`CheckOptions::std_key`) whose unit is a toolchain's.
struct Shipped {
    key: u64,
    /// The key of the same std in the directory of units.
    own: u64,
    /// The toolchain's directory.
    dir: PathBuf,
}

static SHIPPED: Mutex<Vec<Shipped>> = Mutex::new(Vec::new());

/// What is kept under the key `std_key` is in `dir`, a toolchain's, where nothing is written. `own`
/// is the key of the same std in the directory of units.
pub fn units_shipped(std_key: u64, own: u64, dir: &Path) {
    let mut shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    if !shipped.iter().any(|s| s.key == std_key) {
        shipped.push(Shipped {
            key: std_key,
            own,
            dir: dir.to_path_buf(),
        });
    }
}

/// The key a unit of the std of `std_key` that isn't the toolchain's is kept under: one with
/// packages, which this machine makes.
pub(crate) fn own_key(std_key: u64) -> u64 {
    let shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    let found = shipped.iter().find(|s| s.key == std_key);
    found.map_or(std_key, |s| s.own)
}

/// Is `path` in a toolchain's directory of units ([`units_shipped`])?
pub(crate) fn read_only(path: &Path) -> bool {
    let shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    shipped.iter().any(|s| path.starts_with(&s.dir))
}

/// std checked as a check of its own (its rounds and passes), then the app's rounds from a copy
/// of it: `VELT_UNITS=2` and [`units_auto`].
pub(crate) fn stage2() -> bool {
    AUTO.get().is_some() || std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
}

/// The packages of the package store that the program depends on ([`UnitPackages`]) are checked with
/// std, in its unit, before the program (#7066 part B): where checks and builds start from std's unit
/// by themselves ([`units_auto`]), and with `VELT_UNITS_PACKAGES=1`; not with `off`.
/// That unit is kept under a key of the packages' code too (`disk::packages_key`), so another
/// program with the same packages takes it. `all`: also those whose files can be edited, for
/// measuring and tests: an edit of one makes the unit again.
fn packages() -> Option<Packages> {
    if !stage2() {
        return None;
    }
    let of = std::env::var_os("VELT_UNITS_PACKAGES").unwrap_or_default();
    match of.to_str() {
        Some("") => AUTO.get().map(|_| Packages::Stored),
        Some("1") => Some(Packages::Stored),
        Some("all") => Some(Packages::All),
        _ => None,
    }
}

/// May this check have packages in its unit?
pub(crate) fn may_have_packages() -> bool {
    packages().is_some() && !which().left_out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Packages {
    Stored,
    All,
}

/// What a check by units does with the packages of the program.
struct Which {
    /// Those of the package store ([`UnitPackages::of_check`]).
    stored: BTreeSet<String>,
    /// The unit of this check is std's alone.
    left_out: bool,
    /// The modules of packages that are in the unit of this check, where not all are ([`take_part`]).
    part: Option<BTreeSet<String>>,
    /// The unit of this check has packages in it.
    used: bool,
    /// Is this check to be made again, over std's unit alone?
    again: Again,
}

/// Is a check whose unit had packages in it to be made again, with them left out ([`check_again`])?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    No,
    /// For what it says: the program has errors, which an edit takes away.
    ForErrors,
    /// For what the program, or a package, is: its next check will find the same.
    ForTheProgram,
}

/// Of the process's one check by units: `velt test` checks its files one after another, `velt dev`
/// has one thread that checks, and the language server's checks take no units. One made in the middle
/// of another puts that one's back ([`UnitPackages`]).
static WHICH: std::sync::Mutex<Which> = std::sync::Mutex::new(Which {
    stored: BTreeSet::new(),
    left_out: false,
    part: None,
    used: false,
    again: Again::No,
});

fn which() -> std::sync::MutexGuard<'static, Which> {
    WHICH.lock().unwrap_or_else(|e| e.into_inner())
}

/// The packages the check made while this lives may have in std's unit. A check made in the middle
/// of another (a generator's program) has its own, and the outer one's stand again after it.
pub struct UnitPackages {
    outer: Option<Which>,
}

impl UnitPackages {
    /// Those of the package store whose files nobody edits, by name (vpm
    /// `PackageGraph::stored`); with `left_out` none, std's unit alone.
    pub fn of_check(stored: Option<BTreeSet<String>>, left_out: bool) -> Self {
        let which = &mut *which();
        let check = Which {
            stored: stored.unwrap_or_default(),
            left_out,
            part: None,
            used: false,
            again: Again::No,
        };
        UnitPackages {
            outer: Some(std::mem::replace(which, check)),
        }
    }

    /// The check is over: is it to be made again, with the packages left out ([`check_again`])?
    pub fn left_out_next(self) -> Again {
        let again = which().again;
        drop(self);
        again
    }
}

impl Drop for UnitPackages {
    fn drop(&mut self) {
        if let Some(outer) = self.outer.take() {
            *which() = outer;
        }
    }
}

/// The check that starts has packages in its unit, or not.
pub(crate) fn note_packages(used: bool) {
    which().used = used;
}

/// This check's unit is std's alone: there is none on disk with the packages in it, and no check
/// waits for one to be made.
pub(crate) fn leave_out_packages() {
    let mut which = which();
    (which.left_out, which.part) = (true, None);
}

/// This check's unit has `modules` of the packages in it, by their paths, and the others are checked with the
/// program: there is no unit on disk with all of them, and one with these (`disk::part`).
pub(crate) fn take_part(modules: BTreeSet<String>) {
    which().part = Some(modules);
}

/// The check that ended is to be made again over std's unit alone, whose answer stands, when its
/// unit had packages in it: it found errors, or the program makes a function type of a package
/// throw more (`Ctx::note_package_site`). The unit has the errors such a type throws as its own
/// check inferred them, so the program could be refused, or accepted with a `catch` that knows
/// too little. Goes with the errors change (#7066), after which no type has inferred errors.
pub(crate) fn check_again(why: std::fmt::Arguments) {
    ask_again(Again::ForTheProgram, why);
}

/// [`check_again`] for the errors the check found.
pub(crate) fn check_again_for_errors() {
    ask_again(Again::ForErrors, format_args!("it has errors"));
}

/// TRIAL: a unit with packages is used whatever is known against it, and each reason is said.
pub(crate) fn trial() -> bool {
    std::env::var_os("VELT_TRIAL_FIT").is_some()
}

/// TRIAL: no body of the unit is checked again for what the program answers otherwise.
pub(crate) fn trial_no_glue() -> bool {
    std::env::var_os("VELT_TRIAL_GLUE").is_some()
}

/// TRIAL: says each reason that holds.
pub(crate) fn say_all(of: &str, all: &[(bool, &str)]) {
    if trial() {
        for (_, what) in all.iter().filter(|(is, _)| *is) {
            units_say(format_args!("TRIAL reason, {of}: {what}"));
        }
    }
}

fn ask_again(again: Again, why: std::fmt::Arguments) {
    if trial() {
        units_say(format_args!("TRIAL would check again: {why}"));
        return;
    }
    let mut w = which();
    if w.used && w.again == Again::No {
        // With a part of the packages in the unit it says nothing of the unit with all of them.
        let part = w.part.is_some() && again == Again::ForTheProgram;
        w.again = if part { Again::ForErrors } else { again };
        drop(w);
        if part {
            super::made::refuse_part();
        }
        units_say(format_args!(
            "the packages are checked with the program: {why}"
        ));
    }
}

/// A package in the unit being made has what only a check with the program can settle: the check is
/// made again with the packages out of the unit ([`check_again`]), and no unit with them is kept.
/// Says why.
pub(crate) fn refuse_packages(why: std::fmt::Arguments) {
    if trial() {
        units_say(format_args!("TRIAL would refuse the packages: {why}"));
        return;
    }
    super::made::refuse(why.to_string());
    check_again(why);
}

/// Is this check to be made again with the packages out of the unit?
pub(crate) fn again() -> bool {
    which().again != Again::No
}

/// Will the packages of the program be looked for in the unit of the check that starts next, one
/// by units? Generated code is another program's part then: a package's own instances are the
/// unit's.
pub fn units_with_packages() -> bool {
    may_have_packages()
}

/// May this process's checks have packages in std's unit (`VELT_UNITS_PACKAGES`)?
pub fn units_packages_asked() -> bool {
    packages().is_some()
}

/// Does this check make a unit that is not on disk (`VELT_UNITS_MAKE`)? No other one waits for a
/// unit to be made.
pub(crate) fn making() -> bool {
    std::env::var_os("VELT_UNITS_MAKE").is_some_and(|v| v != "0")
}

/// Which of `modules` are of the unit checked before the program's: std's, and with [`packages`]
/// those of the packages it is for, or a part of them ([`take_part`]). A package that imports a file of the
/// program has none (the tests in a package's own directory, which name its files by their paths): then std's
/// alone. So has a part that imports a module left outside.
pub(crate) fn first_unit(modules: &[crate::SourceModule]) -> Vec<bool> {
    let std = || modules.iter().map(|m| m.is_std).collect();
    let which = which();
    let Some(of) = packages().filter(|_| !which.left_out) else {
        return std();
    };
    let is = |name: &String| of == Packages::All || which.stored.contains(name);
    let within = |m: &crate::SourceModule| which.part.as_ref().is_none_or(|p| p.contains(&m.path));
    let first: Vec<bool> = (modules.iter())
        .map(|m| m.is_std || m.package.as_ref().is_some_and(is) && within(m))
        .collect();
    match is_apart(modules, &first) {
        true => first,
        false => std(),
    }
}

/// Does no package's module among the `first` ones import, or take its JSX from, a module that isn't?
fn is_apart(modules: &[crate::SourceModule], first: &[bool]) -> bool {
    let program: rustc_hash::FxHashSet<&str> = (modules.iter().zip(first))
        .filter(|(_, first)| !**first)
        .map(|(m, _)| m.path.as_str())
        .collect();
    (modules.iter().zip(first))
        .filter(|(m, first)| **first && !m.is_std)
        .all(|(m, _)| {
            let mut to = m.imports.iter().map(|(_, to)| to).chain(&m.jsx_runtime);
            to.all(|to| !program.contains(to.as_str()))
        })
}

/// The directory std's unit is kept in: `VELT_UNITS_DISK`, or that of [`units_auto`].
pub(crate) fn dir() -> Option<PathBuf> {
    match std::env::var_os("VELT_UNITS_DISK") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => AUTO.get().cloned().flatten(),
    }
}

/// Is std's unit of this process's checks by units kept on disk?
pub fn units_on_disk() -> bool {
    stage2() && dir().is_some()
}

/// Where file `name`, of what is kept under `std_key`, is; `None` when std's unit is not kept on
/// disk.
pub(crate) fn path(std_key: u64, name: &str) -> Option<PathBuf> {
    let shipped = SHIPPED.lock().unwrap_or_else(|e| e.into_inner());
    let of_key = shipped.iter().find(|s| s.key == std_key);
    match of_key {
        Some(s) => Some(s.dir.join(name)),
        None => Some(dir()?.join(name)),
    }
}

/// With `VELT_UNITS_LISTS`, say which fields of the context a unit does not save hold something
/// (`codec::unit::left_out`): once the bodies of the unit being made are checked, before a pass
/// takes what they noted. What a package's code notes there is lost to the program's check, unless
/// it is known not to matter (veltc `tests/units_packages_lists.rs`).
pub(crate) fn say_lists(cx: &crate::ctx::Ctx) {
    if !cx.makes_unit() || std::env::var_os("VELT_UNITS_LISTS").is_none() {
        return;
    }
    for (field, shape) in super::codec::unit::left_out(cx) {
        let shape = shape.unwrap_or_else(|| "unknown".into());
        units_say(format_args!("list {field}: {shape}"));
    }
    NOTED.set(super::codec::unit::saved_lists(cx));
}

thread_local! {
    /// How many entries each list a unit saves had at [`say_lists`].
    static NOTED: std::cell::RefCell<Vec<(String, usize)>> = const { std::cell::RefCell::new(vec![]) };
}

/// With `VELT_UNITS_LISTS`, say which lists of the finished unit `cx` hold less than they did once
/// its bodies were checked: a pass used them up. One that decides over the whole program has only
/// the unit there, and the program's check doesn't get what it took. And which flags are set in it:
/// what some code of the unit does, which a program needn't have.
pub(super) fn say_taken(cx: &crate::ctx::Ctx) {
    let before = NOTED.take();
    if before.is_empty() {
        return;
    }
    let now: rustc_hash::FxHashMap<String, usize> =
        super::codec::unit::saved_lists(cx).into_iter().collect();
    let mut set: Vec<&str> = (now.iter())
        .filter(|(at, n)| at.ends_with('?') && **n == 1)
        .map(|(at, _)| at.trim_end_matches('?'))
        .collect();
    set.sort_unstable();
    units_say(format_args!("set {}", set.join(" ")));
    let mut held: Vec<(&str, usize)> = (now.iter())
        .filter(|(at, n)| !at.ends_with('?') && **n > 0)
        .map(|(at, n)| (at.as_str(), *n))
        .collect();
    held.sort_unstable();
    for (at, n) in held {
        units_say(format_args!("holds {at}: {n}"));
    }
    for (list, had) in before {
        let has = now.get(&list).copied().unwrap_or(0);
        if has < had {
            units_say(format_args!("taken {list}: {has} of {had}"));
        }
    }
}

/// Does a check by units say nothing about them?
pub(crate) fn quiet() -> bool {
    AUTO.get().is_some() && std::env::var_os("VELT_UNITS_SAY").is_none()
}

/// Say `text` on the standard error, unless the check is [`quiet`].
pub fn units_say(text: std::fmt::Arguments) {
    if !quiet() {
        eprintln!("velt-units: {text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(path: &str, imports: &[&str], jsx: Option<&str>) -> crate::SourceModule {
        let parsed = velt_syntax::parse_with(velt_common::FileId(0), "", &Default::default());
        let to = |to: &&str| (to.to_string(), to.to_string());
        crate::SourceModule {
            path: path.into(),
            is_std: false,
            package: Some("lib".into()),
            worker_class: Default::default(),
            extra: false,
            file: velt_common::FileId(0),
            ast: std::sync::Arc::new(parsed.module),
            imports: imports.iter().map(to).collect::<Vec<_>>().into(),
            jsx_runtime: jsx.map(str::to_string),
            lazy_bodies: Default::default(),
        }
    }

    #[test]
    fn a_unit_imports_nothing_outside_it() {
        let modules = [
            module("lib", &["lib/helper"], None),
            module("lib/helper", &[], None),
            module("lib/more", &["lib", "lib/helper"], None),
            module("lib/view", &[], Some("lib/more")),
        ];
        assert!(is_apart(&modules, &[true, true, false, false]));
        assert!(is_apart(&modules, &[true, true, true, true]));
        // Its import, or its JSX runtime, is the program's.
        assert!(!is_apart(&modules, &[true, false, false, false]));
        assert!(!is_apart(&modules, &[true, true, false, true]));
    }
}

/// TRIAL: who asks for a round of grown sets (`VELT_TRIAL_GREW`).
pub(crate) fn grew(line: u32, file: &str, what: &str) {
    if std::env::var_os("VELT_TRIAL_GREW").is_some() {
        eprintln!("velt-grew: {file}:{line} {what}");
    }
}

/// TRIAL: the functions of a unit that note what a call of theirs throws in a type (a `catch`), where a program
/// can make that call throw more: what it can change (glue, what asked something of the program, methods it may
/// override, slots it may implement) and what calls it. With why.
pub(crate) fn open_catches(cx: &crate::ctx::Ctx) -> Vec<(crate::hir::DefId, String)> {
    use crate::defs::{DefInfo, ThrowSrc};
    use crate::hir::DefId;
    let mut why: rustc_hash::FxHashMap<DefId, String> = Default::default();
    let fns: Vec<DefId> = (0..cx.info.len())
        .filter(|&i| matches!(cx.info[i], DefInfo::Fn(_)))
        .map(|i| DefId(i as u32))
        .collect();
    for &d in &fns {
        let declared = cx.fn_info(d).declared_throws.is_some_and(|t| !t.from_body);
        let of = match () {
            _ if declared => continue,
            _ if cx.glue_bodies.contains(&d) => "glue",
            _ if crate::ownership::by_program::may_override(cx, d) => "overridable",
            _ if cx.unit_sums.asked.contains_key(&d) => "asked",
            _ => continue,
        };
        why.insert(d, of.to_string());
    }
    let open = |s: &ThrowSrc, why: &rustc_hash::FxHashMap<DefId, String>| match s {
        ThrowSrc::Call(g, ..) => why.get(g).map(|w| format!("{} ({w})", cx.fn_info(*g).name)),
        ThrowSrc::Slot { iface, slot, .. } => {
            let i = cx.iface(*iface)?;
            let m = i.methods.get(*slot as usize)?;
            m.throws.is_none().then(|| format!("{}.{} (slot)", i.name, m.name))
        }
        _ => None,
    };
    loop {
        let before = why.len();
        for &d in &fns {
            let f = cx.fn_info(d);
            if why.contains_key(&d) || f.declared_throws.is_some_and(|t| !t.from_body) {
                continue;
            }
            if let Some(w) = f.throw_srcs.iter().find_map(|s| open(s, &why)) {
                why.insert(d, format!("calls {}", w.chars().take(90).collect::<String>()));
            }
        }
        if why.len() == before {
            break;
        }
    }
    (cx.unit_sums.typed_throws.iter())
        .filter_map(|(d, srcs)| Some((*d, srcs.iter().find_map(|(s, _)| open(s, &why))?)))
        .collect()
}

pub(super) fn say_open(cx: &crate::ctx::Ctx) {
    if std::env::var_os("VELT_TRIAL_OPEN").is_none() {
        return;
    }
    let mut lines: Vec<String> = (open_catches(cx).into_iter())
        .map(|(d, why)| {
            let f = cx.fn_info(d);
            let std = if cx.modules[f.module].is_std { "std" } else { "package" };
            format!("{std} {}: {why}", f.name)
        })
        .collect();
    lines.sort();
    let all = cx.unit_sums.typed_throws.len();
    eprintln!("velt-open: {} of {all} that note what a call throws", lines.len());
    for l in lines {
        eprintln!("velt-open: {l}");
    }
}

/// TRIAL (`VELT_TRIAL_KEEP`): a unit that is made notes no such call as throwing nothing.
pub(crate) fn trial_keep() -> bool {
    std::env::var_os("VELT_TRIAL_KEEP").is_some()
}

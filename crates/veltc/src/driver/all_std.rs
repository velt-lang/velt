//! The program with every std file: `VELT_STD_SUMMARY_EAGER` (the std identity oracle's
//! whole-std mode) and a check by units (`VELT_UNITS`, velt_sema `units`, which checks std whole
//! as its own unit). `velt check`, `velt build`, `velt run` and `velt test` take this scope alike
//! when either is set, so a build by units lowers the program the check by units checked.

mod beside;

use crate::commands::test::discover::Stat;
use std::path::{Path, PathBuf};

use super::{BuildError, BuildOptions, CheckScope};

/// Is a check by units or the oracle's whole-std mode asked for?
pub(crate) fn wanted() -> bool {
    std::env::var_os("VELT_STD_SUMMARY_EAGER").is_some() || by_units()
}

/// What `VELT_UNITS` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// `off`, `0`, `no` or `false`: nothing goes by units, and `velt cache warm` makes no unit.
    Off,
    /// Unset or empty: checks and debug builds go by units where a unit of std on disk serves and
    /// that pays. Not a release build: what it makes must not depend on whether there is a unit.
    Nothing,
    /// `auto`: checks and builds of every kind go by units where a unit of std on disk serves.
    Auto,
    /// `always`: as `auto`, also a program that costs more so (`units_pay` isn't asked), for tests
    /// of the way such builds take. Unlike with `2`, they call what std's prebuilt objects define.
    Always,
    /// `1` or `2`: every check and build goes by units, with std and the program in one context or
    /// std a unit of its own (velt_sema `units::at`).
    All,
}

impl Asked {
    /// What is asked now. A value that is none of them asks for nothing: `velt` refused it at its
    /// start ([`check_setting`]).
    fn now() -> Asked {
        Asked::of(std::env::var_os("VELT_UNITS").as_deref()).unwrap_or(Asked::Nothing)
    }

    /// `None` for a value that is none of them.
    fn of(value: Option<&std::ffi::OsStr>) -> Option<Asked> {
        Some(match value.map_or(Some(""), |v| v.to_str())? {
            "" => Asked::Nothing,
            "off" | "0" | "no" | "false" => Asked::Off,
            "auto" => Asked::Auto,
            "always" => Asked::Always,
            "1" | "2" => Asked::All,
            _ => return None,
        })
    }
}

/// `Err` with what to write instead where `VELT_UNITS` is set to a value that is none of its own: a
/// slip (`on`, `alwyas`) must not choose how a program is checked.
pub(crate) fn check_setting() -> Result<(), String> {
    let value = std::env::var_os("VELT_UNITS");
    match Asked::of(value.as_deref()) {
        Some(_) => Ok(()),
        None => Err(format!(
            "`VELT_UNITS` is `{}`; it takes `off` (or `0`, `no`, `false`), `auto`, `always`, `1` or `2`",
            value.unwrap_or_default().to_string_lossy()
        )),
    }
}

/// Is every check and build asked to go by units (`VELT_UNITS=1` or `2`)?
pub(crate) fn by_units() -> bool {
    Asked::now() == Asked::All
}

/// Are checks and builds, a `release` one or not, to go by units where a unit of std on disk serves
/// them and that pays (`units_lowering::load`)?
pub(crate) fn auto(release: bool) -> bool {
    match Asked::now() {
        // What a release build makes depends on the toolchain and the program alone, so it goes by the
        // unit the toolchain carries or by none (docs/internals/README.md "The same bytes").
        Asked::Nothing => !release || super::units_key::carried(),
        _ => auto_asked(),
    }
}

/// Is `VELT_UNITS` set?
pub(super) fn asked() -> bool {
    Asked::now() != Asked::Nothing
}

/// Does `VELT_UNITS` say so (`auto`, `always`), also for a release build?
fn auto_asked() -> bool {
    matches!(Asked::now(), Asked::Auto | Asked::Always)
}

/// Does a program go by units whatever that costs (`VELT_UNITS=always`)?
pub(crate) fn always() -> bool {
    Asked::now() == Asked::Always
}

/// Does nothing go by units, so that no unit of std is to be made?
pub(crate) fn off() -> bool {
    Asked::now() == Asked::Off
}

/// The directory that keeps std's unit: `VELT_UNITS_DISK`, or the build cache's (none with the
/// cache off), where `velt cache warm` makes it.
pub(crate) fn units_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VELT_UNITS_DISK") {
        return Some(PathBuf::from(dir));
    }
    let root = crate::build_cache::root()?;
    Some(velt_build_cache::Cache::new(&root, u64::MAX).own_dir("std-unit"))
}

/// The scope of a `velt check` or a build with [`auto`]: by units when a unit of std is on disk, which
/// [`load`] or the check may still refuse for the whole-program check `scope` is (another std,
/// target or compiler, a damaged file, a program that shapes std). It never makes one: `velt
/// cache warm` does. Whichever check runs, it says the same.
pub(crate) fn auto_units(scope: CheckScope) -> CheckScope {
    velt_sema::units_auto(units_dir().or_else(super::units_key::carried_for_release));
    if !super::units_key::kept_any() {
        // `auto` takes the whole-program check without a word.
        if always() {
            say_unserved();
        }
        return scope;
    }
    CheckScope {
        eager_std: true,
        units: true,
        std_stubs: true,
        whole: Some(Box::new(scope.clone())),
        ..scope
    }
}

/// Say that no unit on disk is of this std, once: on the standard error where a check by units was
/// asked for (`VELT_UNITS=2` or `always`), with `auto` as `velt_sema::units_say`.
pub(super) fn say_unserved() {
    const NONE: &str = "no std unit on disk for these std sources: checked whole-program";
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| match always() {
        true => eprintln!("velt-units: {NONE}"),
        false => velt_sema::units_say(format_args!("{NONE}")),
    });
}

/// `scope` with every std file, each std definition checked whether or not the program reaches
/// it, as a cache of checked std holds std; by units when `VELT_UNITS` asks for it. A source
/// generator's host is built apart and doesn't see it.
pub(crate) fn with_all_std(
    mut scope: CheckScope,
    opts: &BuildOptions,
) -> Result<CheckScope, BuildError> {
    let (_, files) = target_std_files(opts)?;
    scope.extra_roots.extend(files);
    scope.eager_std = true;
    scope.units = by_units() || auto_asked();
    scope.std_stubs = false;
    Ok(scope)
}

/// The scope of a check by units or of the oracle's whole-std mode ([`wanted`]): with std as a
/// unit of its own kept on disk (`VELT_UNITS=2`, `VELT_UNITS_DISK`), the program and the std
/// it reaches, the rest of std as stubs ([`add_stubs`]) that std's unit on disk serves, or the
/// whole-program check it came from when the disk keeps no unit and the check makes none
/// ([`making`]); otherwise [`with_all_std`].
pub(crate) fn for_units(
    mut scope: CheckScope,
    opts: &BuildOptions,
) -> Result<CheckScope, BuildError> {
    if by_units() || auto_asked() {
        scope.whole = Some(Box::new(scope.clone()));
    }
    let disk = std::env::var_os("VELT_UNITS").is_some_and(|v| v == "2")
        && std::env::var_os("VELT_UNITS_DISK").is_some()
        && std::env::var_os("VELT_STD_SUMMARY_EAGER").is_none();
    if !disk {
        return with_all_std(scope, opts);
    }
    // No unit on disk for any std (a cold check that makes none): the whole-program check from the
    // start, without the load with stubs it would throw away ([`load`]), which loads std eagerly
    // and costs more than the whole-program check's own load.
    if !making() && !super::units_key::kept_any() {
        say_unserved();
        let mut whole = scope.clone();
        whole.whole = None;
        return Ok(whole);
    }
    scope.eager_std = true;
    scope.units = true;
    scope.std_stubs = true;
    Ok(scope)
}

/// Does this check make std's unit when none on disk serves it (`VELT_UNITS_MAKE`), checking std
/// whole with the program and keeping the unit for the next check? Without it such a check is a
/// whole-program check ([`CheckScope::whole`]): std's unit is made by `velt cache warm`.
pub(crate) fn making() -> bool {
    by_units() && std::env::var_os("VELT_UNITS_MAKE").is_some_and(|v| v != "0")
}

/// The scope a check by units is checked with instead when std's unit can't serve it: with all of
/// std when it has stubs and makes std's unit ([`making`]), else the whole-program check it came
/// from ([`CheckScope::whole`]; all of std for one that came from none). A check with all of std
/// that is refused too (`get message()`) is so a whole-program check.
pub(crate) fn unserved(scope: &CheckScope, opts: &BuildOptions) -> Result<CheckScope, BuildError> {
    match &scope.whole {
        Some(whole) if !(making() && scope.std_stubs) => {
            let mut whole = (**whole).clone();
            whole.preload = scope.preload.clone();
            Ok(whole)
        }
        _ => with_all_std(scope.clone(), opts),
    }
}

/// The std root and std's files a build for `opts`' target uses: every file of the standard
/// library ([`std_files`]) but the `#name` variants the target does not use.
fn target_std_files(opts: &BuildOptions) -> Result<(PathBuf, Vec<PathBuf>), BuildError> {
    let std = velt_loader::std_root().ok_or_else(|| {
        BuildError::Failed("cannot find the standard library; set VELT_STD".into())
    })?;
    let imports = std.join(vpm::imports::STD_IMPORTS_FILE);
    let mut files = std_files(&std)?;
    if let Ok(src) = std::fs::read_to_string(&imports) {
        let map = vpm::manifest::read::read_std_imports(velt_common::FileId(0), &src);
        let unused = unselected_variants(&std, &map.unwrap_or_default(), &opts.target(), false);
        // Only a file named as an unused variant is resolved and compared (thousands of std
        // files, a handful of variants).
        let names: std::collections::HashSet<&std::ffi::OsStr> =
            unused.iter().filter_map(|u| u.file_name()).collect();
        let named = |f: &Path| f.file_name().is_some_and(|n| names.contains(n));
        files.retain(|f| !(named(f) && unused.contains(&file_key(f))));
    }
    Ok((std, files))
}

/// Load the program: of a scope with [`CheckScope::std_stubs`], with stubs where std's unit on
/// disk has what the load lacks ([`add_stubs`], `Session::stubbed`). With no unit on disk for it,
/// the load as it is, for a whole-program check (`Session::units_unserved`, [`unserved`]), or, when
/// the check makes std's unit ([`making`]), loaded again with every std file, numbered as the
/// first load numbered its files.
pub(crate) fn load(
    sess: &mut super::Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<velt_loader::Loaded, BuildError> {
    let before = (sess.diagnostics.len(), sess.sm.files().count());
    let mut load = super::load_options(sess.generator_build, opts, scope);
    // `velt dev`: a check kept for the next save leaves room for its edits; a warm reload that
    // loads the program again fits its files into the room the kept check has.
    load.edit_room = (sess.edit_room.clone()).or_else(|| sess.keep_check.then(Default::default));
    let next = std::mem::take(&mut sess.next_load);
    load.parsed = next.parsed.into();
    load.stop_above = next.stop_above;
    let packages = super::units_pay::packages::find(opts);
    load.apart = packages.as_ref().map(|p| p.apart.clone());
    sess.packages = packages.into();
    let diags = &mut sess.diagnostics;
    let mut loaded = velt_loader::load_program(&mut sess.sm, &opts.input, load, diags)
        .map_err(BuildError::Failed)?;
    if let Some(before) = next.before {
        // Of all its loads, whatever this one was handed.
        loaded.state.parses += before;
        // Asked for alone: a whole check loads again too, for what of std it finds it needs, and says nothing.
        if std::env::var_os("VELT_UNITS_SAY").is_some() {
            let files = loaded.modules.iter().filter(|m| !m.is_std).count();
            velt_sema::units_say(format_args!(
                "loaded again, {} files of the program parsed again",
                loaded.state.parses.saturating_sub(files)
            ));
        }
    }
    if loaded.stopped {
        return Ok(loaded);
    }
    sess.stubbed = scope.std_stubs && add_stubs(sess, scope, &mut loaded)?;
    velt_sema::set_program_load(None);
    let unserved = scope.std_stubs && !sess.stubbed && scope.whole.is_some() && !making();
    sess.units_unserved = unserved.then_some(before.0);
    if unserved {
        say_unserved();
    }
    if sess.stubbed || !scope.std_stubs || unserved {
        return Ok(loaded);
    }
    // The load again with all of std resolves re-exports of std's modules that only std modules
    // this load lacks ask a name of: the modules the program loads are told by this one's.
    let program_load = (loaded.modules.iter())
        .map(|m| {
            (
                m.path.clone(),
                m.imports.iter().map(|(s, _)| s.clone()).collect(),
            )
        })
        .collect();
    velt_sema::set_program_load(Some(program_load));
    let later = std::mem::take(&mut loaded.later);
    sess.load_again(&mut loaded, before.1);
    sess.diagnostics.truncate(before.0);
    let all = with_all_std(scope.clone(), opts)?;
    let mut load = super::load_options(sess.generator_build, opts, &all);
    load.parsed = std::mem::take(&mut sess.next_load).parsed.into();
    let all = velt_loader::load_program(&mut sess.sm, &opts.input, load, &mut sess.diagnostics)
        .map_err(BuildError::Failed)?;
    // What the program's own load left out, its generated code doesn't see here either.
    Ok(velt_loader::Loaded { later, ..all })
}

/// With [`CheckScope::std_stubs`], a stub for every module of std's unit on disk for this
/// key of std's sources (`velt_sema::units_std_modules`) that `loaded` lacks: its module path,
/// `is_std`, and a file of the session with its text (std spans in notes and lowering's line
/// tables need it), read from std's snapshot without decoding its parse; no items, no imports
/// (std's unit has its imports). `false` when no unit is kept for the key: the check then loads
/// all of std.
pub(crate) fn add_stubs(
    sess: &mut super::Session,
    scope: &CheckScope,
    loaded: &mut velt_loader::Loaded,
) -> Result<bool, BuildError> {
    let Some(key) = super::units_key::units_std_key(sess, scope, loaded) else {
        return Ok(false);
    };
    let Some(modules) = velt_sema::units_std_modules(key) else {
        return Ok(false);
    };
    let std = velt_loader::std_root().ok_or_else(|| {
        BuildError::Failed("cannot find the standard library; set VELT_STD".into())
    })?;
    // Each std file by the module it is the file of.
    let mut file_of: std::collections::HashMap<String, (PathBuf, Stat)> = Default::default();
    let listed = std_files_once(sess, &std)?;
    for (file, stat) in &listed.files {
        if let Some(rel) = rel_below(&std, file) {
            let path = format!("std/{}", velt_loader::module_path(&rel));
            file_of.entry(path).or_insert_with(|| (file.clone(), *stat));
        }
    }
    // The build rests on all of std: noted here once for the stubs, whose files aren't noted one by one.
    if let Some(print) = &listed.print {
        vpm::probe::note_tree(&std, print);
    }
    let have: std::collections::HashSet<String> = (loaded.modules.iter())
        .filter(|m| m.is_std)
        .map(|m| m.path.clone())
        .collect();
    for path in modules {
        if have.contains(&path) {
            continue;
        }
        // A module no file is of has no stub: std's unit then has a module the load lacks and
        // is refused, and the check loads all of std.
        let Some((file, stat)) = file_of.remove(&path) else {
            continue;
        };
        // Its text is read on its first use when std's snapshot holds it as it is on disk: most
        // stubs' never are ([`settled`] reports a read that fails). An unreadable file has
        // no stub: std's unit then has a module the load lacks and is refused, and the check
        // loads all of std, which reports the file.
        let stat = stat.filter(|_| listed.print.is_some());
        let id = match loaded.state.deferred_std_unparsed(&file, stat) {
            Some(read) => sess.sm.add_deferred(file, read),
            None => match loaded.state.read_std_unparsed(&file) {
                Ok(src) => sess.sm.add(file, src),
                Err(_) => continue,
            },
        };
        loaded.modules.push(velt_sema::SourceModule {
            path,
            is_std: true,
            package: None,
            worker_class: Default::default(),
            extra: true,
            file: id,
            ast: std::sync::Arc::new(velt_syntax::ast::Module {
                items: vec![],
                span: velt_common::Span::new(id, 0, 0),
                jsx_import_source: None,
                fn_names: Default::default(),
                typescript: false,
                value_catches: Default::default(),
            }),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        });
    }
    Ok(true)
}

/// Stop if the session has errors, after reading the texts of the files read on their first use
/// ([`add_stubs`]) that its diagnostics point into, so they show where they are, and reporting
/// each such read that failed, there or before (lowering's line tables): std edited during the
/// build, whose text is then not the one checked.
pub(super) fn settled(sess: &mut super::Session) -> Result<(), BuildError> {
    let files = sess.sm.files().count();
    for d in &sess.diagnostics {
        for l in d.labels.iter().filter(|l| (l.span.file.0 as usize) < files) {
            sess.sm.get(l.span.file).text();
        }
    }
    for (file, why) in sess.sm.read_failures() {
        let said = |d: &velt_common::Diagnostic| {
            d.message == why && d.labels.first().is_some_and(|l| l.span.file == file)
        };
        if !sess.diagnostics.iter().any(said) {
            let at = velt_common::Span::new(file, 0, 0);
            sess.diagnostics
                .push(velt_common::Diagnostic::error(why, at));
        }
    }
    sess.stop_if_errors()
}

/// The path of `file` below `root`, with `/` separators: the files [`std_files`] lists are
/// `root` joined with their path, so their bytes start with `root`'s, which is told without
/// `Path::strip_prefix`'s walk over the components of both (a thousand std files per check). A
/// path not so written is compared by its components.
fn rel_below(root: &Path, file: &Path) -> Option<String> {
    let (r, f) = (
        root.as_os_str().as_encoded_bytes(),
        file.as_os_str().as_encoded_bytes(),
    );
    let rest = match f.strip_prefix(r) {
        Some(rest) if r.ends_with(b"/") || r.ends_with(b"\\") => Some(rest),
        Some([b'/' | b'\\', rest @ ..]) => Some(rest),
        _ => None,
    };
    // Only a path written plainly: no empty or `.` component, which components drop.
    let plain = |rest: &[u8]| {
        let sep = |b: u8| b == b'/' || b == b'\\';
        !rest.is_empty()
            && !sep(rest[0])
            && rest[0] != b'.'
            && !(rest.windows(2)).any(|w| sep(w[0]) && (sep(w[1]) || w[1] == b'.'))
    };
    match rest.filter(|rest| plain(rest)) {
        Some(rest) => Some(String::from_utf8_lossy(rest).replace('\\', "/")),
        None => (file.strip_prefix(root).ok()).map(|rel| rel.to_string_lossy().replace('\\', "/")),
    }
}

/// The files of a standard library ([`std_files`]).
#[derive(Debug, Default)]
pub struct StdFiles {
    root: PathBuf,
    pub files: Vec<(PathBuf, Stat)>,
    /// One hash of every file's name, size and modification time, its import map's too; `None` where one
    /// can't be read or was changed too lately for these to tell its contents (`vpm::probe::is_settled`).
    pub print: Option<String>,
}

pub use beside::StdList;

/// [`std_files`] with their print, listed once per session.
pub(crate) fn std_files_once(
    sess: &mut super::Session,
    std: &Path,
) -> Result<std::sync::Arc<StdFiles>, BuildError> {
    sess.std_file_list.once(std)
}

/// Is a file of std named `name` a module of it: not a test?
fn is_std_module(name: &std::ffi::OsStr) -> bool {
    let name = name.as_encoded_bytes();
    name.ends_with(b".velt") && !name.ends_with(b".test.velt")
}

fn list_std(std: &Path, known: fn(&Path) -> Stat) -> Result<StdFiles, BuildError> {
    list_std_told(std, known, &mut |_| ())
}

/// [`list_std`], `entering` being told each directory before it is listed.
fn list_std_told(
    std: &Path,
    known: fn(&Path) -> Stat,
    entering: &mut dyn FnMut(&Path),
) -> Result<StdFiles, BuildError> {
    let imports = std.join(vpm::imports::STD_IMPORTS_FILE);
    let mut print = Some(velt_build_cache::KeyHasher::new());
    let mut files = vec![];
    let listed = crate::commands::test::discover::source_files_with_stats(std, known, entering);
    for (file, stat) in listed.map_err(BuildError::Failed)? {
        if !is_std_module(file.file_name().unwrap_or_default()) {
            continue;
        }
        match stat.filter(|&(_, time)| vpm::probe::is_settled(time)) {
            Some((size, time)) => {
                if let Some(h) = &mut print {
                    h.part(file.as_os_str().as_encoded_bytes());
                    h.part(&size.to_le_bytes());
                    h.part(&time.to_le_bytes());
                }
            }
            None => print = None,
        }
        // std's conditional imports are data the loader reads, as a manifest is, not a module.
        if file != imports {
            files.push((file, stat));
        }
    }
    Ok(StdFiles {
        root: std.to_path_buf(),
        files,
        print: print.map(|h| h.finish().hex()),
    })
}

/// The print ([`StdFiles::print`]) of the standard library at `std` as it is now.
pub(crate) fn std_print(std: &Path) -> Option<String> {
    list_std(std, |_| None).ok()?.print
}

/// Every file of the standard library at `std` (its tests and its import map aside), sorted.
pub(crate) fn std_files(std: &Path) -> Result<Vec<PathBuf>, BuildError> {
    let files = list_std(std, |_| None)?.files.into_iter();
    Ok(files.map(|(file, _)| file).collect())
}

/// The files of `imports` (variants relative to `base`) that a build for `target` (`development`: no
/// `--release` one) uses for no `#name`, as [`file_key`]s.
pub(crate) fn unselected_variants(
    base: &Path,
    imports: &vpm::imports::ImportMap,
    target: &str,
    development: bool,
) -> Vec<PathBuf> {
    let conditions = vpm::imports::conditions(target, None);
    let conditions = vpm::imports::with_development(conditions, development);
    let file = |t: &str| file_key(&base.join(t.trim_start_matches("./")));
    let used: Vec<PathBuf> = imports
        .values()
        .filter_map(|variants| vpm::imports::select(variants, &conditions))
        .map(|v| file(&v.target))
        .collect();
    imports
        .values()
        .flatten()
        .map(|v| file(&v.target))
        .filter(|f| !used.contains(f))
        .collect()
}

pub(crate) fn file_key(f: &Path) -> PathBuf {
    std::fs::canonicalize(f).unwrap_or_else(|_| f.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::{rel_below, Asked};
    use std::path::Path;

    #[test]
    fn only_the_first_listing_reuses_a_loaded_files_time() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let path = root.join("a.velt");
        std::fs::write(&path, "a").unwrap();
        vpm::steady::while_files_stay(|| {
            let first = vpm::steady::stat(&path).unwrap();
            std::fs::write(&path, "ab").unwrap();
            let listed = super::list_std(root, vpm::steady::known_stat).unwrap();
            assert_eq!(listed.files, [(path.clone(), Some(first))]);
            let fresh = super::list_std(root, |_| None).unwrap();
            assert_eq!(fresh.files[0].1.unwrap().0, 2);
        });
    }

    #[test]
    fn velt_units_asks_for() {
        let of = |v: &str| Asked::of(Some(std::ffi::OsStr::new(v)));
        assert_eq!(Asked::of(None), Some(Asked::Nothing));
        assert_eq!(of(""), Some(Asked::Nothing));
        for off in ["off", "0", "no", "false"] {
            assert_eq!(of(off), Some(Asked::Off), "{off}");
        }
        assert_eq!(of("auto"), Some(Asked::Auto));
        assert_eq!(of("always"), Some(Asked::Always));
        assert_eq!((of("1"), of("2")), (Some(Asked::All), Some(Asked::All)));
        for slip in ["on", "yes", "true", "3", "alwyas", "OFF", " off"] {
            assert_eq!(of(slip), None, "{slip}");
        }
    }

    #[test]
    fn rel_below_gives_what_strip_prefix_gives() {
        let root = Path::new("/home/u/velt/std");
        let cases = [
            ("/home/u/velt/std/net/pair.velt", Some("net/pair.velt")),
            ("/home/u/velt/std/a.velt", Some("a.velt")),
            ("/home/u/velt/stdx/a.velt", None),
            ("/home/u/velt/other/a.velt", None),
            ("/home/u/velt/std//net/./pair.velt", Some("net/./pair.velt")),
        ];
        for (file, want) in cases {
            let file = Path::new(file);
            let by_components = file
                .strip_prefix(root)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"));
            assert_eq!(rel_below(root, file).as_deref(), want, "{file:?}");
            assert_eq!(rel_below(root, file), by_components, "{file:?}");
        }
        let trailing = Path::new("/home/u/velt/std/");
        let file = Path::new("/home/u/velt/std/net/pair.velt");
        assert_eq!(rel_below(trailing, file).as_deref(), Some("net/pair.velt"));
    }
}

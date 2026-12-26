//! The program with every std file: `VELT_STD_SUMMARY_EAGER` (the std identity oracle's
//! whole-std mode) and a check by units (`VELT_UNITS`, velt_sema `units`, which checks std whole
//! as its own unit). `velt check`, `velt build`, `velt run` and `velt test` take this scope alike
//! when either is set, so a build by units lowers the program the check by units checked.

use std::path::{Path, PathBuf};

use super::{BuildError, BuildOptions, CheckScope};

/// Is a check by units or the oracle's whole-std mode asked for?
pub(crate) fn wanted() -> bool {
    std::env::var_os("VELT_STD_SUMMARY_EAGER").is_some() || by_units()
}

/// What `VELT_UNITS` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// Unset or empty: a debug build ([`by_default`]) and `velt check` ([`check_by_default`]) go
    /// by units where a unit of std on disk serves them, release builds don't.
    Nothing,
    /// `off`: nothing goes by units.
    Off,
    /// `auto`: checks and builds of every kind go by units where a unit of std on disk serves.
    Auto,
    /// `always`: as `auto`, also a program that costs more so (`units_pay` isn't asked), for tests
    /// of the way debug builds take. Unlike with `2`, they call what std's prebuilt objects define.
    Always,
    /// Any other value: every check and build goes by units.
    All,
}

impl Asked {
    fn now() -> Asked {
        Asked::of(std::env::var_os("VELT_UNITS").as_deref())
    }

    fn of(value: Option<&std::ffi::OsStr>) -> Asked {
        match value {
            None => Asked::Nothing,
            Some(v) if v.is_empty() => Asked::Nothing,
            Some(v) if v == "off" => Asked::Off,
            Some(v) if v == "auto" => Asked::Auto,
            Some(v) if v == "always" => Asked::Always,
            Some(_) => Asked::All,
        }
    }
}

/// Is every check and build asked to go by units (`VELT_UNITS` set, but to `auto`, `always`
/// or `off`)?
pub(crate) fn by_units() -> bool {
    Asked::now() == Asked::All
}

/// Are checks and builds to go by units where a unit of std on disk serves them and that pays
/// (`VELT_UNITS=auto`, `units_lowering::load`)?
pub(crate) fn auto() -> bool {
    matches!(Asked::now(), Asked::Auto | Asked::Always)
}

/// Does a program go by units whatever that costs (`VELT_UNITS=always`)?
pub(crate) fn always() -> bool {
    Asked::now() == Asked::Always
}

/// Does this build of an executable go by units where a unit of std on disk serves it, with
/// nothing asked for? A debug build for this machine does. A release build doesn't: what it
/// builds must not depend on whether a unit is on disk, and a program built by units is not byte
/// for byte the one built without. Nor does one for another target, which no unit `velt cache
/// warm` makes serves.
pub(crate) fn by_default(opts: &BuildOptions, scope: &CheckScope) -> bool {
    let executable = scope.prebuilt && !scope.jit;
    executable && !opts.release && unasked(opts)
}

/// Does this check go by units where a unit of std on disk serves it and that pays, with nothing
/// asked for? `velt check` of a file or a package does; one of std's own files (`--std`) has all of
/// std to check.
pub(crate) fn check_by_default(opts: &BuildOptions, scope: &CheckScope) -> bool {
    scope.check_only && !scope.eager_std && unasked(opts)
}

/// Why a check in `scope`, or a build (`None`), is not asked to go by units, for `VELT_WHY`.
pub(crate) fn why_not(opts: &BuildOptions, check: Option<&CheckScope>) -> String {
    let why = match (Asked::now(), check) {
        (Asked::Off, _) => "VELT_UNITS=off",
        _ if opts.target.is_some() => "std's unit is for this machine, and a target was given",
        (_, Some(scope)) if scope.eager_std => "it checks all of std",
        (_, None) if opts.release => "a release build is made whole",
        _ => "nothing was checked",
    };
    why.to_string()
}

/// Is nothing about units asked for, and is it for this machine, as the unit `velt cache warm`
/// makes is?
fn unasked(opts: &BuildOptions) -> bool {
    opts.target.is_none()
        && Asked::now() == Asked::Nothing
        && std::env::var_os("VELT_STD_SUMMARY_EAGER").is_none()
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

/// The scope of a `velt check` with [`auto`], or of a build with it or [`by_default`]: by units when a unit of std is on disk, which
/// [`load`] or the check may still refuse for the whole-program check `scope` is (another std,
/// target or compiler, a damaged file, a program that shapes std). It never makes one: `velt
/// cache warm` does. Whichever check runs, it says the same.
pub(crate) fn auto_units(scope: CheckScope) -> CheckScope {
    let dir = units_dir();
    let why = match dir {
        Some(_) => "no std unit on disk: run `velt cache warm`",
        None => "the build cache, which keeps std's unit, is off",
    };
    velt_sema::units_auto(dir);
    if !velt_sema::units_kept_any() {
        velt_sema::units_not_used(format_args!("{why}"));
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
    scope.units = by_units() || auto();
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
    if by_units() || auto() {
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
    if !making() && !velt_sema::units_kept_any() {
        eprintln!("velt-units: no std unit on disk for these std sources: checked whole-program");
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
        let unused = unselected_variants(&std, &map.unwrap_or_default(), &opts.target());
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
    load.edit_room = (sess.edit_room.take()).or_else(|| sess.keep_check.then(Default::default));
    let diags = &mut sess.diagnostics;
    let mut loaded = velt_loader::load_program(&mut sess.sm, &opts.input, load, diags)
        .map_err(BuildError::Failed)?;
    sess.stubbed = scope.std_stubs && add_stubs(sess, scope, &mut loaded)?;
    velt_sema::set_program_load(None);
    let unserved = scope.std_stubs && !sess.stubbed && scope.whole.is_some() && !making();
    sess.units_unserved = unserved.then_some(before.0);
    if unserved {
        velt_sema::units_not_used(format_args!(
            "no std unit on disk for these std sources, so checked whole-program: run `velt cache warm`"
        ));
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
    sess.diagnostics.truncate(before.0);
    sess.sm.truncate(before.1);
    let all = with_all_std(scope.clone(), opts)?;
    let load = super::load_options(sess.generator_build, opts, &all);
    let all = velt_loader::load_program(&mut sess.sm, &opts.input, load, &mut sess.diagnostics)
        .map_err(BuildError::Failed)?;
    // What the program's own load left out, its generated code doesn't see here either.
    let later = loaded.later;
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
    let mut file_of: std::collections::HashMap<String, PathBuf> = Default::default();
    for file in std_files_once(sess, &std)? {
        if let Some(rel) = rel_below(&std, &file) {
            let path = format!("std/{}", velt_loader::module_path(&rel));
            file_of.entry(path).or_insert(file);
        }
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
        let Some(file) = file_of.remove(&path) else {
            continue;
        };
        // Its text is read on its first use when std's snapshot holds it as it is on disk: most
        // stubs' never are ([`settled`] reports a read that fails). An unreadable file has
        // no stub: std's unit then has a module the load lacks and is refused, and the check
        // loads all of std, which reports the file.
        let id = match loaded.state.deferred_std_unparsed(&file) {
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
            ast: velt_syntax::ast::Module {
                items: vec![],
                span: velt_common::Span::new(id, 0, 0),
                jsx_import_source: None,
                fn_names: Default::default(),
            },
            imports: vec![],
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

/// [`std_files`] of `std`, listed once per session: a check by units reads the list for its
/// key and for its stubs.
pub(crate) fn std_files_once(
    sess: &mut super::Session,
    std: &Path,
) -> Result<Vec<PathBuf>, BuildError> {
    if let Some((root, files)) = &sess.std_file_list {
        if root == std {
            return Ok(files.clone());
        }
    }
    let files = std_files(std)?;
    sess.std_file_list = Some((std.to_path_buf(), files.clone()));
    Ok(files)
}

/// Every file of the standard library at `std` (its tests and its import map aside), sorted.
pub(crate) fn std_files(std: &Path) -> Result<Vec<PathBuf>, BuildError> {
    let mut files: Vec<PathBuf> = crate::commands::test::discover::source_files(std)
        .map_err(BuildError::Failed)?
        .into_iter()
        .filter(|f| {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned());
            name.is_some_and(|n| n.ends_with(".velt") && !n.ends_with(".test.velt"))
        })
        .collect();
    // std's conditional imports are data the loader reads, as a manifest is, not a module.
    let imports = std.join(vpm::imports::STD_IMPORTS_FILE);
    files.retain(|f| *f != imports);
    Ok(files)
}

/// The files of `imports` (variants relative to `base`) that a build for `target` uses for no
/// `#name`, as [`file_key`]s.
pub(crate) fn unselected_variants(
    base: &Path,
    imports: &vpm::imports::ImportMap,
    target: &str,
) -> Vec<PathBuf> {
    let conditions = vpm::imports::conditions(target, None);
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
    fn velt_units_asks_for() {
        let of = |v: &str| Asked::of(Some(std::ffi::OsStr::new(v)));
        assert_eq!(Asked::of(None), Asked::Nothing);
        assert_eq!(of(""), Asked::Nothing);
        assert_eq!(of("off"), Asked::Off);
        assert_eq!((of("auto"), of("always")), (Asked::Auto, Asked::Always));
        assert_eq!((of("1"), of("2")), (Asked::All, Asked::All));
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

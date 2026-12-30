//! Checking `declare c` functions against their library's C headers
//! (docs/internals/design/c-ffi.md "Checking declarations against C headers"): for a package
//! built here (the program's own, a path dependency, a workspace member) whose C library lists
//! `headers` in package.velt, the pinned zig's clang parses them for the build's target, and
//! each declaration must name a function they declare, with parameters and a result that
//! match. A mismatch is an error naming the header line. A result that passed is remembered
//! (`$VELT_HOME/cache/headers/`), so clang runs again only when a header, a declaration, the
//! target or zig changes. Registry and git packages were checked by their authors: their
//! `c-headers.json` records, per target, a digest of each declaration that passed and of each
//! of the package's own headers read. A build requires each declaration it compiles to be
//! recorded, and compares the headers it has: a git checkout has them, a registry archive
//! doesn't. A library lists its headers or says `unchecked: true`. `declare c const`'s values
//! come the same way (`constants`).

mod compare;
mod constants;
mod ctype;
mod digest;
mod fn_pointer;
mod probe;
mod record;
mod shape;
mod sought;
mod std_check;
mod structs;
mod variables;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use velt_common::{Diagnostic, Diagnostics, FileId, SourceMap, Span};
use velt_sema::hir::{self, Def};
use vpm::c_headers::LibraryRecord;
use vpm::graph::GraphPackage;
use vpm::PackageGraph;

use compare::Shape;
use ctype::Headers;
use digest::file_digest;
use record::{compare_record, library_record};
use shape::shape;

pub use constants::{inputs_hold, read as read_constants, stamp_entry_holds, Constants};
pub use std_check::{check_std, never_met};

/// One `declare c` function to check: its name in C, what it passes, where it is.
struct Decl {
    name: String,
    params: Vec<Shape>,
    ret: Shape,
    /// It ends with `...args: CVarArgs`: `params` are its fixed parameters.
    variadic: bool,
    /// A C variable (`declare c("lib") let`, or `const`: `Some(false)`), not a function: `ret`
    /// is its type and `params` are empty.
    variable: Option<bool>,
    /// A C struct (`declare c struct`), not a function: its fields and layout (`params` are
    /// empty, `ret` is `Void`).
    structure: Option<Box<structs::StructDecl>>,
    span: Span,
}

/// The C libraries that passed on this target, per package root, with what `c-headers.json`
/// records of them: a package built here passed the check, one fetched matched its record.
pub type Checked = BTreeMap<PathBuf, BTreeMap<String, LibraryRecord>>;

/// Build-stamp entries for the package headers the checks in `checked` read, with what
/// they include: a build with nothing changed isn't checked again, so a changed header has to
/// change the stamp. A header the package doesn't have (a registry archive ships none) is no
/// input: an entry for it would never hold, and every build would compile again.
pub fn stamp_inputs(checked: &Checked, inputs: &mut Vec<String>) {
    for (root, libraries) in checked {
        for header in libraries.values().flat_map(|l| l.headers.keys()) {
            let file = root.join(header);
            if file.is_file() {
                inputs.push(constants::stamp_entry(&file));
            }
        }
    }
}

/// Check the C declarations of `p` (std's, in `std_files`, aside) against their libraries'
/// headers for `target`: a package built here runs clang, one fetched has its record
/// (`c-headers.json`) compared, or is checked here too ([`checked_here`]). Every library a package declares functions of lists its
/// headers or says `unchecked: true`. Errors go to `diags`; the places
/// a header could newly stand in go to `inputs` (`sought`); what passed is returned.
pub fn check(
    p: &hir::Program,
    sm: &SourceMap,
    graph: Option<&PackageGraph>,
    std_files: &HashSet<FileId>,
    target: &str,
    inputs: &mut Vec<String>,
    diags: &mut Diagnostics,
) -> Checked {
    let mut checked = Checked::new();
    let Some(graph) = graph else { return checked };
    // (package root, library) → its declarations.
    let mut groups: BTreeMap<(PathBuf, String), (&GraphPackage, Vec<Decl>)> = BTreeMap::new();
    // Per group, the C structs its declarations reach, checked with it (`structs`).
    let mut reached: BTreeMap<(PathBuf, String), BTreeSet<hir::DefId>> = BTreeMap::new();
    for def in &p.defs {
        let Some((library, decl)) = decl_of(p, def) else {
            continue;
        };
        if std_files.contains(&decl.span.file) {
            continue;
        }
        let Some(package) = graph.package_of(&sm.get(decl.span.file).path) else {
            continue;
        };
        // A library other than `c` without an entry is `c_decls`' error.
        if library != "c" && !package.c_libraries.contains_key(library) {
            continue;
        }
        let key = (package.root.clone(), library.to_string());
        let structs = reached.entry(key.clone()).or_default();
        for t in decl_types(def) {
            structs::reached(p, t, structs);
        }
        groups
            .entry(key)
            .or_insert_with(|| (package, Vec::new()))
            .1
            .push(decl);
    }
    for (key, structs) in reached {
        if let Some((_, decls)) = groups.get_mut(&key) {
            decls.extend(structs.into_iter().filter_map(|d| structs::decl(p, d)));
        }
    }
    for ((root, library), (package, decls)) in groups {
        // As the target's build compiles it: with its `platforms` entries' defines and includes.
        let lib = (package.c_libraries.get(&library)).map(|lib| lib.for_target(target));
        let (headers, unchecked, defines, includes) = match &lib {
            Some(lib) => (
                lib.checked_headers(&library),
                lib.unchecked,
                lib.defines.as_slice(),
                lib.includes.as_slice(),
            ),
            None => (Vec::new(), false, &[][..], &[][..]),
        };
        if unchecked {
            continue;
        }
        if headers.is_empty() {
            diags.push(no_headers(&package.name, &library, decls[0].span));
            continue;
        }
        let Some(zig_target) = zig_target(target) else {
            continue;
        };
        // A crate's header, written here from the crate (a published package has the record).
        let here = checked_here(package);
        if here {
            if let Err(e) = generate_headers(package) {
                diags.push(Diagnostic::error(e, decls[0].span));
                continue;
            }
        }
        // `generate_headers` found the directory.
        let dir = here.then(|| generated_dir(package).ok()).flatten();
        let written = (dir.zip(lib.as_ref())).map(|(dir, l)| l.checked_headers_in(&library, &dir));
        let read = LibraryHeaders {
            headers: match &written {
                Some(written) => written,
                None => &headers,
            },
            defines,
            includes,
        };
        let record = match here {
            false => compare_record(package, &library, &decls, read, zig_target, diags),
            true => check_library(
                &root,
                &library,
                read,
                &decls,
                (zig_target, target),
                inputs,
                diags,
            ),
        };
        if let Some(record) = record {
            checked.entry(root).or_default().insert(library, record);
        }
    }
    checked
}

/// Whether `package`'s declarations are checked with clang on this machine: a package built here, and
/// one from a git repository whose author committed no record (`c-headers.json`). It was never
/// published, and the commit has the headers. What clang read is remembered as for any. Writing a
/// crate's header runs cargo in it, which a git package may ask for only where its libraries are
/// built here (`VELT_NATIVE_FROM_SOURCE=1`).
pub(super) fn checked_here(package: &GraphPackage) -> bool {
    if !package.fetched {
        return true;
    }
    let mut libraries = package.c_libraries.values();
    let built = matches!(package.c_bundle, Some(vpm::graph::CBundle::FromSource(_)));
    package.checkout
        && !package.root.join(vpm::c_headers::FILE).exists()
        && (built || !libraries.any(|l| l.has_generated_header()))
}

/// Where the headers of `package`'s crates are written: in the package, or for a fetched one, whose
/// files are checked against its commit, in `$VELT_HOME/cache/headers/`. As a header is named: relative
/// to the package's root or absolute, with `/`.
pub(super) fn generated_dir(package: &GraphPackage) -> Result<String, String> {
    use vpm::native::crate_header::GENERATED_DIR;
    if !package.fetched {
        return Ok(GENERATED_DIR.to_string());
    }
    let root = vpm::relpath::absolute(&package.root);
    let hash = Sha256::digest(root.to_string_lossy().as_bytes());
    let hash: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    let home = vpm::relpath::absolute(&vpm::locations::velt_home()?);
    let dir = home.join("cache/headers/crates").join(hash);
    Ok(vpm::relpath::plain(&dir)
        .to_string_lossy()
        .replace('\\', "/"))
}

/// Writes the headers of `package`'s crate libraries that list none
/// (`vpm::native::crate_header`), unless they are current: what its declarations are checked
/// against, in [`generated_dir`].
pub(super) fn generate_headers(package: &GraphPackage) -> Result<(), String> {
    let out = package.root.join(generated_dir(package)?);
    vpm::native::crate_header::generate_all(&package.root, &out, &package.c_libraries)
        .map_err(|e| format!("package `{}`: {e}", package.name))
}

/// The C declaration `def` is, a function's or a variable's, with its library.
fn decl_of<'p>(p: &'p hir::Program, def: &'p Def) -> Option<(&'p str, Decl)> {
    match def {
        Def::ExternFn(f) => {
            let c = f.c.as_ref()?;
            let decl = Decl {
                name: velt_vir::c_abi::base_name(&f.symbol).to_string(),
                params: (f.params.iter().zip(&c.params))
                    .map(|(&t, &ct)| shape(p, t, ct))
                    .collect(),
                ret: shape(p, f.ret, c.ret),
                variadic: c.variadic,
                variable: None,
                structure: None,
                span: f.span,
            };
            Some((&c.library, decl))
        }
        Def::Global(g) => {
            let c = g.c_global.as_ref()?;
            let decl = Decl {
                name: c.symbol.clone(),
                params: vec![],
                ret: shape(p, g.ty, c.ty),
                variadic: false,
                variable: Some(c.writable),
                structure: None,
                span: g.span,
            };
            Some((&c.library, decl))
        }
        _ => None,
    }
}

/// The types of C declaration `def`'s parameters and result (a variable's type).
fn decl_types(def: &Def) -> Vec<hir::TyId> {
    match def {
        Def::ExternFn(f) => f.params.iter().copied().chain([f.ret]).collect(),
        Def::Global(g) => vec![g.ty],
        _ => vec![],
    }
}

/// The error for a C library that lists no headers and doesn't say it has none.
fn no_headers(package: &str, library: &str, at: Span) -> Diagnostic {
    let example = if library == "c" {
        "<string.h>"
    } else {
        "native/<library>.h"
    };
    Diagnostic::error(
        format!(
            "package `{package}` declares functions of C library `{library}`, but its package.velt lists no headers to check them against"
        ),
        at,
    )
    .with_note(format!(
        "list them: `native: {{ c: {{ {library}: {{ headers: [\"{example}\"] }} }} }}`; a library without headers (a binary-only SDK) says `unchecked: true` instead"
    ))
}

/// What a library's headers are read with.
#[derive(Clone, Copy)]
struct LibraryHeaders<'a> {
    headers: &'a [String],
    /// `defines`: the package's own sources see their headers as these make them, and so does
    /// the check.
    defines: &'a [(String, String)],
    /// `includes`: where its sources find their includes, and so does the check.
    includes: &'a [String],
}

fn check_library(
    root: &Path,
    library: &str,
    read: LibraryHeaders,
    decls: &[Decl],
    (zig_target, target): (&str, &str),
    inputs: &mut Vec<String>,
    diags: &mut Diagnostics,
) -> Option<LibraryRecord> {
    let (headers, defines, includes) = (read.headers, read.defines, read.includes);
    let first = decls[0].span;
    let home = match vpm::locations::velt_home() {
        Ok(home) => home,
        Err(e) => {
            diags.push(Diagnostic::error(e, first));
            return None;
        }
    };
    let key = cache_key(root, read, decls, target);
    let remembered = home.join("cache").join("headers").join(&key);
    if let Some(read) = still_holds(&remembered) {
        constants::stamp_absent(&read, inputs);
        return Some(library_record(root, decls, (defines, includes), &read));
    }
    let parsed =
        velt_toolchain::zig::zig(&home).and_then(|zig| parse(&zig, &home, root, read, zig_target));
    let (mut parsed, files, places) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            diags.push(
                Diagnostic::error(
                    format!(
                        "the declarations of C library `{library}` can't be checked against its headers: {e}"
                    ),
                    first,
                )
                .with_note(
                    "a library without headers says so in package.velt with `unchecked: true`",
                ),
            );
            return None;
        }
    };
    parsed.declared = (decls.iter())
        .filter(|d| d.structure.is_some())
        .map(|d| d.name.clone())
        .collect();
    let windows = target.contains("windows");
    let long_bits = if windows { 32 } else { 64 };
    let before = diags.len();
    let mut layouts = vec![];
    for d in decls {
        match &d.structure {
            Some(s) => {
                let spelling = structs::check_fields(d, s, &parsed, (headers, long_bits), diags);
                layouts.extend(spelling.map(|sp| (d, sp)));
            }
            None => check_decl(d, &parsed, headers, windows, diags),
        }
    }
    if diags.len() != before {
        return None;
    }
    if !layouts.is_empty() {
        let dir = work_dir(&home);
        let laid_out = std::fs::create_dir_all(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))
            .and_then(|()| velt_toolchain::zig::zig(&home))
            .and_then(|zig| {
                let read = LibraryHeaders {
                    headers,
                    defines,
                    includes,
                };
                structs::check_layouts(
                    &zig,
                    &dir,
                    root,
                    read,
                    (zig_target, target),
                    &layouts,
                    diags,
                )
            });
        let _ = std::fs::remove_dir_all(&dir);
        if let Err(e) = laid_out {
            diags.push(Diagnostic::error(
                format!("the C structs of C library `{library}` can't be checked against its headers: {e}"),
                first,
            ));
        }
        if diags.len() != before {
            return None;
        }
    }
    let Some(read) = sought::noted(files, places) else {
        diags.push(Diagnostic::error(
            format!("the headers of C library `{library}` changed during the check"),
            first,
        ));
        return None;
    };
    // Remembered only when it passed; a failure to write it costs a check next time.
    remember(&remembered, &read);
    constants::stamp_absent(&read, inputs);
    Some(library_record(root, decls, (defines, includes), &read))
}

/// Remember at `remembered` that a check which read `read` passed. The file is replaced whole
/// (written beside it and renamed), so a torn write can't leave a list of fewer files, which
/// would still hold.
fn remember(remembered: &Path, read: &[(PathBuf, String)]) {
    if let Some(dir) = remembered.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Some(text) = remembered_text(read) {
        let _ = vpm::json_file::write_atomic(remembered, &text);
    }
}

/// What a remembered check holds: a digest and the path of each file its parse read, one per
/// line. `None` for a path a line can't hold.
fn remembered_text(read: &[(PathBuf, String)]) -> Option<String> {
    let mut text = String::new();
    for (file, digest) in read {
        text.push_str(&format!("{digest}\t{}\n", file.to_str()?));
    }
    Some(text)
}

/// The files of the check remembered at `remembered`, with their digests, when there is one and
/// every file is unchanged.
fn still_holds(remembered: &Path) -> Option<Vec<(PathBuf, String)>> {
    let text = std::fs::read_to_string(remembered).ok()?;
    if text.is_empty() {
        return None;
    }
    text.lines()
        .map(|line| {
            let (digest, file) = line.split_once('\t')?;
            let file = PathBuf::from(file);
            sought::is_so(&file, digest).then(|| (file, digest.to_string()))
        })
        .collect()
}

fn check_decl(d: &Decl, h: &Headers, headers: &[String], windows: bool, diags: &mut Diagnostics) {
    let long_bits = if windows { 32 } else { 64 };
    if let Some(writable) = d.variable {
        variables::check(d, writable, h, (headers, long_bits), diags);
        return;
    }
    let Some(c) = h.functions.get(&d.name) else {
        diags.push(Diagnostic::error(
            format!(
                "C function `{}` is not declared in its library's headers ({})",
                d.name,
                headers.join(", ")
            ),
            d.span,
        ));
        return;
    };
    if c.variadic != d.variadic {
        let (what, note) = match c.variadic {
            true => ("is variadic", "declare its `...` last: `...args: CVarArgs` (velt/ffi)"),
            false => (
                "is not variadic",
                "leave out `...args: CVarArgs`: a variadic call passes its arguments where this function doesn't look",
            ),
        };
        diags.push(
            Diagnostic::error(
                format!("C function `{}` {what} in {}", d.name, c.at),
                d.span,
            )
            .with_note(note),
        );
        return;
    }
    if let Some(convention) = compare::foreign_convention(&c.attributes, windows) {
        diags.push(
            Diagnostic::error(
                format!(
                    "C function `{}` is `__attribute__(({convention}))` in {}, a calling convention `declare c` doesn't call",
                    d.name, c.at
                ),
                d.span,
            )
            .with_note("`declare c` calls with the target's C calling convention"),
        );
        return;
    }
    if c.params.len() != d.params.len() {
        diags.push(Diagnostic::error(
            format!(
                "C function `{}` has {} parameters in {}; the declaration has {}",
                d.name,
                c.params.len(),
                c.at,
                d.params.len()
            ),
            d.span,
        ));
        return;
    }
    for (i, (shape, written)) in d.params.iter().zip(&c.params).enumerate() {
        if let Err(note) = compare::compare_in(shape, &h.resolve(written, long_bits), h) {
            diags.push(
                Diagnostic::error(
                    format!(
                        "parameter {} of C function `{}` is `{written}` in {}, not the declaration's `{}`",
                        i + 1,
                        d.name,
                        c.at,
                        compare::describe(shape)
                    ),
                    d.span,
                )
                .with_note(note),
            );
        }
    }
    if let Err(note) = compare::compare_in(&d.ret, &h.resolve(&c.ret, long_bits), h) {
        diags.push(
            Diagnostic::error(
                format!(
                    "C function `{}` returns `{}` in {}, not the declaration's `{}`",
                    d.name,
                    c.ret,
                    c.at,
                    compare::describe(&d.ret)
                ),
                d.span,
            )
            .with_note(note),
        );
    }
}

/// What the result remembered for these declarations and headers is filed under: the library's
/// definitions, zig's version, the target, the package's root, the headers' names and the
/// declarations. What it holds says whether the files parsed have changed ([`still_holds`]).
fn cache_key(root: &Path, read: LibraryHeaders, decls: &[Decl], target: &str) -> String {
    let headers = read.headers;
    let mut h = Sha256::new();
    // (What is remembered has the places without a header.)
    h.update("2\0");
    for (name, value) in read.defines {
        h.update(format!("{name}={value}\0"));
    }
    for dir in read.includes {
        h.update(format!("-I{dir}\0"));
    }
    h.update(velt_toolchain::zig::VERSION);
    h.update([0]);
    h.update(target);
    h.update([0]);
    h.update(root.to_string_lossy().as_bytes());
    for header in headers {
        h.update([0]);
        h.update(header);
    }
    for d in decls {
        h.update(format!("\0{}{:?}{:?}", d.name, d.params, d.ret));
        if let Some(writable) = d.variable {
            h.update(format!("\0variable {writable}"));
        }
        if let Some(s) = &d.structure {
            h.update(format!("\0struct {s:?}"));
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub use velt_toolchain::zig::target as zig_target;

/// What headers declare, the files clang read for it, and where it could newly find others (`sought`).
type Parsed = (Headers, Vec<PathBuf>, Vec<PathBuf>);

/// Parse `headers` (of the package at `root`) with zig's clang for `zig_target`: what they
/// declare, and what the parse read.
fn parse(
    zig: &Path,
    home: &Path,
    root: &Path,
    read: LibraryHeaders,
    zig_target: &str,
) -> Result<Parsed, String> {
    let dir = work_dir(home);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let result = parse_in(zig, &dir, root, read, zig_target);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// A directory for one parse, whoever else parses at the same time, in this process or another.
fn work_dir(home: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    home.join("cache")
        .join("headers")
        .join(format!("work-{}-{n}", std::process::id()))
}

/// The C file that includes `headers`. A package's headers go by their path in it, which `-I`
/// finds: the package's own path could hold what a `#include` reads differently (`\`, `"`).
fn includes(root: &Path, headers: &[String]) -> Result<String, String> {
    let mut source = String::new();
    for header in headers {
        if !header.starts_with('<') && !root.join(header).is_file() {
            return Err(format!("header `{header}` is not in the package"));
        }
        match header.starts_with('<') {
            true => source.push_str(&format!("#include {header}\n")),
            false => source.push_str(&format!("#include \"{header}\"\n")),
        }
    }
    Ok(source)
}

fn parse_in(
    zig: &Path,
    dir: &Path,
    root: &Path,
    read: LibraryHeaders,
    zig_target: &str,
) -> Result<Parsed, String> {
    let source = includes(root, read.headers)?;
    let file = dir.join("headers.c");
    std::fs::write(&file, source).map_err(|e| e.to_string())?;
    let mut full = cc1_command(zig, dir, root, "headers.c", read, zig_target)?;
    full.push("-ast-dump=json".into());
    full.extend(
        [
            "-dependency-file",
            DEPENDENCIES,
            "-MT",
            "deps",
            "-sys-header-deps",
        ]
        .map(str::to_string),
    );
    let out = zig_command(zig, dir)
        .args(&full)
        .output()
        .map_err(|e| format!("running {}: {e}", zig.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let errors: Vec<&str> = stderr
            .lines()
            .filter(|l| l.contains("error"))
            .take(3)
            .collect();
        return Err(format!("clang can't parse them: {}", errors.join("; ")));
    }
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("clang's AST is not JSON: {e}"))?;
    let dependencies = std::fs::read_to_string(dir.join(DEPENDENCIES))
        .map_err(|e| format!("clang wrote no list of the files it read: {e}"))?;
    let files = files_read(dir, &dependencies);
    let places = sought::places(root, &full, &files);
    Ok((Headers::from_json(&json), files, places))
}

/// zig, run in `dir` with its caches there.
fn zig_command(zig: &Path, dir: &Path) -> std::process::Command {
    let dir = vpm::relpath::plain(dir);
    let cache = dir.join("zig-cache");
    let mut c = std::process::Command::new(zig);
    c.current_dir(&dir)
        .env("ZIG_GLOBAL_CACHE_DIR", &cache)
        .env("ZIG_LOCAL_CACHE_DIR", &cache);
    c
}

/// zig's arguments for clang to read `file` (in `dir`, including from the package at `root`)
/// with the library's `defines` and `includes` for `zig_target`, producing nothing yet: the caller
/// says what it wants out.
fn cc1_command(
    zig: &Path,
    dir: &Path,
    root: &Path,
    file: &str,
    read: LibraryHeaders,
    zig_target: &str,
) -> Result<Vec<String>, String> {
    // `zig cc -###` prints the clang command it would run; that command with the AST dump in
    // place of the object is what clang parses the headers with (zig's own `-fsyntax-only`
    // still renames an object it never made).
    let include = include_arg(root);
    // `<velt.h>`, for a library whose functions take a `Completion<R>` (#2187 step 6).
    let velt_h = super::c_sources::velt_h_dir()
        .map(|d| format!("-isystem{}", vpm::relpath::plain(&d).display()));
    let defines = vpm::native::c_build::defines_args(read.defines);
    // Under the package root, as the build's `-I<dir>` are under the directory it runs in.
    let includes: Vec<String> = (read.includes.iter())
        .map(|dir| include_arg(&root.join(dir)))
        .collect();
    let mut plan_args = vec!["cc", "-target", zig_target, &include];
    plan_args.extend(velt_h.as_deref());
    plan_args.extend(defines.iter().map(String::as_str));
    plan_args.extend(includes.iter().map(String::as_str));
    plan_args.extend(["-c", file, "-o", "probe.o", "-###"]);
    let plan = zig_command(zig, dir)
        .args(&plan_args)
        .output()
        .map_err(|e| format!("running {}: {e}", zig.display()))?;
    let plan = String::from_utf8_lossy(&plan.stderr);
    let line = plan
        .lines()
        .rev()
        .find(|l| l.contains("\"-cc1\""))
        .ok_or("zig cc printed no clang command")?;
    let mut args = split_quoted(line);
    if args.len() < 2 || args[1] != "-cc1" {
        return Err("zig cc printed an unexpected clang command".into());
    }
    let mut cc1: Vec<String> = args.split_off(2);
    cc1.retain(|a| a != "-emit-obj");
    if let Some(i) = cc1.iter().position(|a| a == "-o") {
        cc1.drain(i..(i + 2).min(cc1.len()));
    }
    let mut full = vec!["clang".to_string(), "-cc1".to_string()];
    full.extend(cc1);
    Ok(full)
}

/// clang's `-I` for the package at `root`, without the verbatim prefix a canonical path has on
/// Windows: clang appends a `#include "native/x.h"` to `\\?\E:\pkg` as it is written, and Windows
/// reads no `/` in a verbatim path as a separator, so the header isn't found (#2347).
fn include_arg(root: &Path) -> String {
    format!("-I{}", vpm::relpath::plain(root).display())
}

/// Where clang writes the files it read, in the parse's directory.
const DEPENDENCIES: &str = "deps.d";

/// The files a parse in `dir` read, from clang's dependency list: its own `headers.c` aside.
fn files_read(dir: &Path, dependencies: &str) -> Vec<PathBuf> {
    let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    vpm::native::c_build::dependency_paths(dependencies)
        .into_iter()
        .map(|file| dir.join(file))
        .filter(|file| !file.starts_with(dir) && !file.starts_with(&canonical))
        .collect()
}

/// The words of a command line clang printed: each in double quotes, with `\"` and `\\`.
fn split_quoted(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut word = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(n) = chars.next() {
                        word.push(n);
                    }
                }
                '"' => break,
                c => word.push(c),
            }
        }
        out.push(word);
    }
    out
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

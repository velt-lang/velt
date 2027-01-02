//! `c-headers.json` against what a build compiles (docs/internals/design/c-ffi.md "Checking
//! declarations against C headers"): the record of a library that passed the check, and the
//! comparison of a fetched package with its author's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use velt_common::{Diagnostic, Diagnostics, Span};
use vpm::c_headers::{CHeaders, LibraryRecord, FILE as RECORD};
use vpm::graph::GraphPackage;

use super::{compare, file_digest, Decl, LibraryHeaders};

/// Compare what a fetched package's `library` declares (`decls`, those this program compiles)
/// and the headers it has with what its author checked on `zig_target`, as its `c-headers.json`
/// records. Errors go to `diags`; the record, when everything matched.
pub(super) fn compare_record(
    package: &GraphPackage,
    library: &str,
    decls: &[Decl],
    read: LibraryHeaders,
    zig_target: &str,
    diags: &mut Diagnostics,
) -> Option<LibraryRecord> {
    let name = &package.name;
    let at = decls[0].span;
    let record = match CHeaders::read(&package.root) {
        Ok(Some(record)) => record,
        Ok(None) => {
            diags.push(
                Diagnostic::error(
                    format!(
                        "package `{name}` declares C functions, but was published without a record that they were checked against their headers ({RECORD})"
                    ),
                    at,
                )
                .with_note("its author makes the record with `velt native headers`, which `velt publish` runs; ask for a version that has it"),
            );
            return None;
        }
        Err(e) => {
            diags.push(
                Diagnostic::error(format!("package `{name}` has an invalid {RECORD}"), at)
                    .with_note(e),
            );
            return None;
        }
    };
    let Some(recorded) = record.library(zig_target, library) else {
        diags.push(
            Diagnostic::error(
                format!(
                    "package `{name}`'s C library `{library}` was not checked against its headers for {zig_target}"
                ),
                at,
            )
            .with_note(format!(
                "{RECORD} has no entry for {zig_target}: its author runs `velt native headers` to check every target"
            )),
        );
        return None;
    };
    let before = diags.len();
    for d in decls {
        if !recorded.declarations.contains(&declaration_digest(d)) {
            diags.push(
                Diagnostic::error(
                    format!(
                        "C {} `{}` in package `{name}` is not declared as its author checked against C library `{library}`'s headers for {zig_target}",
                        if d.variable.is_some() { "variable" } else { "function" },
                        d.name
                    ),
                    d.span,
                )
                .with_note(format!(
                    "{RECORD} has no such declaration: the package changed after the check"
                )),
            );
        }
    }
    if recorded.defines != vpm::c_headers::compile_digest(read.defines, read.includes) {
        diags.push(
            Diagnostic::error(
                format!(
                    "C library `{library}` in package `{name}` has other `defines` or `includes` than its author checked its headers with for {zig_target}"
                ),
                at,
            )
            .with_note(format!(
                "{RECORD} records other `defines` or `includes`: the package changed after the check"
            )),
        );
    }
    let of = format!("of C library `{library}` in package `{name}`");
    let headers = &recorded.headers;
    compare_headers(package, &of, headers, read.headers, zig_target, at, diags);
    (diags.len() == before).then(|| recorded.clone())
}

/// Whether the record of fetched `package` is there and says nothing of `library` for `zig_target`: its
/// author's machine could not read the headers of a phone's system.
pub(super) fn has_none(package: &GraphPackage, library: &str, zig_target: &str) -> bool {
    let record = CHeaders::read(&package.root);
    matches!(record, Ok(Some(record)) if record.library(zig_target, library).is_none())
}

/// What a build for the phone's system `target` says of it: the package works, unchecked.
pub(super) fn not_checked_for(
    package: &GraphPackage,
    library: &str,
    target: &str,
    at: Span,
) -> Diagnostic {
    let name = &package.name;
    Diagnostic::warning(
        format!(
            "package `{name}`'s declarations of C library `{library}` were not checked against its headers for {target}"
        ),
        at,
    )
    .with_note(author_s_machine(target))
}

/// Who makes the entry for the phone's system `target`, and where.
pub(super) fn author_s_machine(target: &str) -> String {
    format!(
        "its author publishes it once more from {}, which has the headers of {target}",
        super::clang::machine(target)
    )
}

/// Compare the headers of a fetched package with those its author's check read (`recorded`,
/// the headers `of` a library or the constants, as messages say). A git checkout has them all,
/// so one missing is an error. A registry archive ships `native/` only for a package that
/// builds C `sources`: one missing from there is an error too, and elsewhere only what is
/// present can be compared (docs/internals/design/c-ffi.md).
pub(super) fn compare_headers(
    package: &GraphPackage,
    of: &str,
    recorded: &BTreeMap<String, String>,
    listed: &[String],
    zig_target: &str,
    at: Span,
    diags: &mut Diagnostics,
) {
    let ships_sources = package.c_libraries.values().any(|l| l.is_built());
    // A crate's generated header is the author's, never shipped: the record stands for it.
    let shipped = |header: &str| {
        !vpm::native::crate_header::is_generated(header)
            && (package.checkout
                || (ships_sources
                    && header
                        .strip_prefix(vpm::manifest::C_SOURCES_DIR)
                        .is_some_and(|rest| rest.starts_with('/'))))
    };
    let mut refuse = |header: &str, what: &str| {
        diags.push(
            Diagnostic::error(
                format!("header `{header}` {of} {what} for {zig_target}"),
                at,
            )
            .with_note(format!(
                "its author runs `velt native headers` again and commits {RECORD}"
            )),
        );
    };
    for (header, digest) in recorded {
        // The record is the package's: nothing it names outside the package is read.
        let inside = Path::new(header)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        let found = inside
            .then(|| file_digest(&package.root.join(header)))
            .flatten();
        match found {
            Some(found) if found == *digest => {}
            Some(_) => refuse(header, "is not the one its author checked"),
            None if shipped(header) || !inside => {
                refuse(header, "is gone, though its author checked it")
            }
            None => {}
        }
    }
    for header in listed.iter().filter(|h| !h.starts_with('<')) {
        let here = shipped(header) || package.root.join(header).is_file();
        if here && !recorded.contains_key(header) {
            refuse(header, "is listed, but its author didn't check it");
        }
    }
}

/// The digest of a declaration as `c-headers.json` records it: the function's name and what its
/// parameters and result pass.
fn declaration_digest(d: &Decl) -> String {
    let mut h = Sha256::new();
    h.update(&d.name);
    for p in &d.params {
        h.update([0]);
        h.update(compare::describe_recorded(p));
    }
    h.update([1]);
    h.update(compare::describe_recorded(&d.ret));
    // Only a variadic one adds anything, so the records of the others stay as they were.
    if d.variadic {
        h.update([2]);
        h.update("...");
    }
    // A variable's type is `ret`; whether the program may assign it counts too.
    match d.variable {
        Some(true) => h.update([3, b'l']),
        Some(false) => h.update([3, b'c']),
        None => {}
    }
    // A C struct: its fields and its layout.
    if let Some(s) = &d.structure {
        h.update([4]);
        for (f, shape) in &s.fields {
            h.update(format!("{f}: {}\0", compare::describe_recorded(shape)));
        }
        h.update(format!("{:?} {} {}", s.offsets, s.size, s.align));
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The record of a library that passed: its declarations, and the files `read` that are in the
/// package at `root`.
pub(super) fn library_record(
    root: &Path,
    decls: &[Decl],
    (defines, includes): (&[(String, String)], &[String]),
    read: &[(PathBuf, String)],
) -> LibraryRecord {
    LibraryRecord {
        declarations: decls.iter().map(declaration_digest).collect(),
        headers: package_headers(root, read),
        defines: vpm::c_headers::compile_digest(defines, includes),
    }
}

/// The files of `read` that are in the package at `root`: `/`-separated path in it → digest.
pub(super) fn package_headers(root: &Path, read: &[(PathBuf, String)]) -> BTreeMap<String, String> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let package = canonical(root);
    let mut headers = BTreeMap::new();
    for (file, digest) in read.iter().filter(|(_, d)| d != super::sought::ABSENT) {
        let file = canonical(file);
        if let Ok(path) = file.strip_prefix(&package) {
            let parts: Vec<_> = path
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect();
            headers.insert(parts.join("/"), digest.clone());
        }
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    use compare::Shape;
    use vpm::PackageGraph;

    fn decl(name: &str, params: Vec<Shape>) -> Decl {
        let int = compare::Scalar::Int {
            bits: 32,
            signed: true,
            pointer_sized: false,
        };
        Decl {
            name: name.into(),
            params,
            ret: Shape::Scalar(int),
            variadic: false,
            variable: None,
            structure: None,
            span: Span::DUMMY,
        }
    }

    /// A callback's `CStr` was `Shape::Text` before it had a shape of its own (#4757): the digest
    /// of a declaration with one is what it was then, so the `c-headers.json` a package already
    /// has still matches. Pinned too, as the text the digest is made of.
    #[test]
    fn a_callback_s_c_str_keeps_its_recorded_digest() {
        use compare::{Pointee, Scalar};
        let int = Shape::Scalar(Scalar::Int {
            bits: 32,
            signed: true,
            pointer_sized: false,
        });
        let callback = |p: Shape| Shape::Ptr(Pointee::Fn(vec![p], Box::new(int.clone())));
        for nullable in [false, true] {
            let now = decl("each", vec![callback(Shape::CStr { nullable })]);
            let then = decl("each", vec![callback(Shape::Text)]);
            assert_eq!(declaration_digest(&now), declaration_digest(&then));
        }
        let pinned = decl("each", vec![callback(Shape::CStr { nullable: false })]);
        assert_eq!(
            declaration_digest(&pinned),
            "e04d32491abc46d7d4ba362dedb2586e09e68df2557454125a9356584b3a8d26",
            "the digest of `each(f: CFunction<(s: CStr) => i32>): i32`"
        );
    }

    #[test]
    fn a_declaration_s_digest_changes_with_it() {
        let base = declaration_digest(&decl("f", vec![Shape::Text]));
        assert_eq!(base, declaration_digest(&decl("f", vec![Shape::Text])));
        assert_ne!(base, declaration_digest(&decl("g", vec![Shape::Text])));
        assert_ne!(base, declaration_digest(&decl("f", vec![Shape::Null])));
        assert_ne!(base, declaration_digest(&decl("f", vec![])));
        let variadic = Decl {
            variadic: true,
            ..decl("f", vec![Shape::Text])
        };
        assert_ne!(base, declaration_digest(&variadic));
        // A variable `f: int` is not the function `f(): int`, and `let` is not `const`.
        let function = declaration_digest(&decl("f", vec![]));
        let variable = |writable| Decl {
            variable: Some(writable),
            structure: None,
            ..decl("f", vec![])
        };
        // A struct's digest changes with its fields and its layout.
        let point = |field: &str, size: u32| Decl {
            structure: Some(Box::new(super::super::structs::StructDecl {
                fields: vec![(field.into(), Shape::Scalar(compare::Scalar::F64))],
                offsets: vec![0],
                size,
                align: 8,
            })),
            ..decl("point", vec![])
        };
        let p = declaration_digest(&point("x", 8));
        assert_ne!(p, declaration_digest(&decl("point", vec![])));
        assert_ne!(p, declaration_digest(&point("y", 8)));
        assert_ne!(p, declaration_digest(&point("x", 16)));
        let (var, constant) = (variable(true), variable(false));
        assert_ne!(function, declaration_digest(&var));
        assert_ne!(declaration_digest(&var), declaration_digest(&constant));
        assert_ne!(function, declaration_digest(&constant));
    }

    #[test]
    fn a_file_s_digest_ignores_how_its_lines_end() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.h"), dir.path().join("b.h"));
        std::fs::write(&a, "int f(void);\nint g(void);\n").unwrap();
        std::fs::write(&b, "int f(void);\r\nint g(void);\r\n").unwrap();
        assert_eq!(file_digest(&a), file_digest(&b));
        std::fs::write(&b, "int f(void);\r\nint h(void);\r\n").unwrap();
        assert_ne!(file_digest(&a), file_digest(&b));
        // A `\r` on its own is text, and the digest is the one records already hold.
        let same = "04fc4ffde08bf20ee8ca412c09ee390a117b18bd50674a57085177f7e0b570f2";
        std::fs::write(&a, "int f(void);\rint g(void);\n\r").unwrap();
        std::fs::write(&b, "int f(void);\rint g(void);\r\n\r").unwrap();
        assert_eq!(file_digest(&a).as_deref(), Some(same));
        assert_eq!(file_digest(&b).as_deref(), Some(same));
    }

    const TARGET: &str = "x86_64-linux-gnu";

    /// `compare_record` of `decls`: the errors' messages, and the notes of the first.
    fn compared(package: &GraphPackage, decls: &[Decl], listed: &[&str]) -> (Vec<String>, bool) {
        let listed: Vec<String> = listed.iter().map(|h| h.to_string()).collect();
        let mut diags = Diagnostics::default();
        let read = LibraryHeaders {
            headers: &listed,
            defines: &[],
            includes: &[],
        };
        let record = compare_record(package, "own", decls, read, TARGET, &mut diags);
        let messages = diags.iter().map(|d| d.message.clone()).collect();
        (messages, record.is_some())
    }

    /// Declarations are a set: a program compiles some of what the record has, in any order.
    #[test]
    fn a_fetched_package_s_record_is_compared() {
        let tmp = tempfile::tempdir().unwrap();
        let mut graph = PackageGraph::default();
        graph.add("bind", tmp.path(), BTreeMap::new()).fetched = true;
        let package = &graph.packages()[0];
        let (f, g) = (decl("f", vec![Shape::Text]), decl("g", vec![]));
        let (e, passed) = compared(package, std::slice::from_ref(&f), &[]);
        assert!(
            !passed && e[0].contains("was published without a record"),
            "{e:?}"
        );
        std::fs::write(tmp.path().join(RECORD), "{").unwrap();
        let (e, _) = compared(package, std::slice::from_ref(&f), &[]);
        assert_eq!(e, ["package `bind` has an invalid c-headers.json"]);
        let mut record = CHeaders::default();
        record.checked.entry(TARGET.into()).or_default().insert(
            "own".into(),
            LibraryRecord {
                declarations: [&f, &g].map(declaration_digest).into(),
                headers: BTreeMap::new(),
                defines: String::new(),
            },
        );
        record.write(tmp.path()).unwrap();
        for decls in [
            vec![f, g],
            vec![decl("g", vec![])],
            vec![decl("g", vec![]), decl("f", vec![Shape::Text])],
        ] {
            assert_eq!(compared(package, &decls, &[]), (vec![], true));
        }
        let (e, passed) = compared(package, &[decl("f", vec![])], &[]);
        assert!(!passed);
        assert_eq!(e, ["C function `f` in package `bind` is not declared as its author checked against C library `own`'s headers for x86_64-linux-gnu"]);
        let mut diags = Diagnostics::default();
        let other = compare_record(
            package,
            "own",
            &[decl("g", vec![])],
            LibraryHeaders {
                headers: &[],
                defines: &[],
                includes: &[],
            },
            "aarch64-macos",
            &mut diags,
        );
        assert!(other.is_none());
        assert!(diags.iter().any(|d| d
            .message
            .contains("was not checked against its headers for aarch64-macos")));
    }

    /// A checkout has the headers its author checked; a registry archive has none, which is
    /// the documented limit, but one it has is compared.
    #[test]
    fn a_fetched_package_s_headers_are_compared_when_it_has_them() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("native")).unwrap();
        let header = root.join("native/own.h");
        std::fs::write(&header, "int g(void);\n").unwrap();
        let g = decl("g", vec![]);
        let mut record = CHeaders::default();
        record.checked.entry(TARGET.into()).or_default().insert(
            "own".into(),
            library_record(
                root,
                std::slice::from_ref(&g),
                (&[], &[]),
                &[(header.clone(), file_digest(&header).unwrap())],
            ),
        );
        assert_eq!(
            record
                .library(TARGET, "own")
                .unwrap()
                .headers
                .keys()
                .collect::<Vec<_>>(),
            ["native/own.h"]
        );
        record.write(root).unwrap();
        let listed = ["native/own.h", "<string.h>"];
        let mut archive = PackageGraph::default();
        archive.add("bind", root, BTreeMap::new()).fetched = true;
        let mut checkout = PackageGraph::default();
        let added = checkout.add("bind", root, BTreeMap::new());
        added.fetched = true;
        added.checkout = true;
        for graph in [&archive, &checkout] {
            assert_eq!(
                compared(&graph.packages()[0], std::slice::from_ref(&g), &listed),
                (vec![], true)
            );
        }
        std::fs::write(&header, "long g(void);\n").unwrap();
        for graph in [&archive, &checkout] {
            let (e, passed) = compared(&graph.packages()[0], std::slice::from_ref(&g), &listed);
            assert!(!passed && e[0].contains("`native/own.h` of C library `own` in package `bind` is not the one its author checked"), "{e:?}");
        }
        std::fs::remove_file(&header).unwrap();
        assert_eq!(
            compared(&archive.packages()[0], std::slice::from_ref(&g), &listed),
            (vec![], true)
        );
        let (e, _) = compared(&checkout.packages()[0], std::slice::from_ref(&g), &listed);
        assert!(e[0].contains("is gone"), "{e:?}");
        // A registry archive of a package that builds C `sources` ships all of `native/`.
        let mut bundled = PackageGraph::default();
        let added = bundled.add("bind", root, BTreeMap::new());
        added.fetched = true;
        let own = vpm::manifest::CLibraryConfig {
            sources: vec!["native/own.c".into()],
            ..Default::default()
        };
        added.c_libraries.insert("own".into(), own);
        let (e, _) = compared(&bundled.packages()[0], std::slice::from_ref(&g), &listed);
        assert!(
            e[0].contains("`native/own.h`") && e[0].contains("is gone"),
            "{e:?}"
        );
        // A header listed since the check, and a path out of the package in the record.
        let (e, _) = compared(
            &checkout.packages()[0],
            std::slice::from_ref(&g),
            &["native/new.h"],
        );
        assert!(
            e.iter()
                .any(|m| m.contains("`native/new.h`") && m.contains("didn't check it")),
            "{e:?}"
        );
        let mut out = record.clone();
        let own = out.checked.get_mut(TARGET).unwrap().get_mut("own").unwrap();
        own.headers = BTreeMap::from([("../x.h".to_string(), "00".to_string())]);
        out.write(root).unwrap();
        let (e, _) = compared(&archive.packages()[0], std::slice::from_ref(&g), &[]);
        assert!(
            e[0].contains("`../x.h`") && e[0].contains("is gone"),
            "{e:?}"
        );
    }

    /// A crate's generated header is its author's, never shipped (it is under `target/`): a
    /// fetched package without it, even a checkout, is compared by its record alone.
    #[test]
    fn a_crate_s_generated_header_is_not_looked_for_in_a_fetched_package() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let generated = vpm::native::crate_header::generated_path("own");
        let header = root.join(&generated);
        std::fs::create_dir_all(header.parent().unwrap()).unwrap();
        std::fs::write(&header, "int g(void);\n").unwrap();
        let g = decl("g", vec![]);
        let mut record = CHeaders::default();
        record.checked.entry(TARGET.into()).or_default().insert(
            "own".into(),
            library_record(
                root,
                std::slice::from_ref(&g),
                (&[], &[]),
                &[(header.clone(), file_digest(&header).unwrap())],
            ),
        );
        record.write(root).unwrap();
        std::fs::remove_file(&header).unwrap();
        let mut checkout = PackageGraph::default();
        let added = checkout.add("md", root, BTreeMap::new());
        added.fetched = true;
        added.checkout = true;
        let md = vpm::manifest::CLibraryConfig {
            crate_dir: Some("native/md".into()),
            ..Default::default()
        };
        added.c_libraries.insert("own".into(), md);
        let listed = [generated.as_str()];
        assert_eq!(
            compared(&checkout.packages()[0], std::slice::from_ref(&g), &listed),
            (vec![], true)
        );
    }

    /// `defines` change what a library's headers declare: a record holds whose they were.
    #[test]
    fn a_fetched_package_s_defines_are_compared() {
        let tmp = tempfile::tempdir().unwrap();
        let mut graph = PackageGraph::default();
        graph.add("bind", tmp.path(), BTreeMap::new()).fetched = true;
        let package = &graph.packages()[0];
        let g = decl("g", vec![]);
        let answer = [("ANSWER".to_string(), "40".to_string())];
        let mut record = CHeaders::default();
        let checked = library_record(tmp.path(), std::slice::from_ref(&g), (&answer, &[]), &[]);
        record
            .checked
            .entry(TARGET.into())
            .or_default()
            .insert("own".into(), checked);
        record.write(tmp.path()).unwrap();
        let wide = [answer[0].clone(), ("WIDE".to_string(), "1".to_string())];
        for (defines, refused) in [(&answer[..], false), (&wide[..], true), (&[][..], true)] {
            let mut diags = Diagnostics::default();
            let read = LibraryHeaders {
                headers: &[],
                defines,
                includes: &[],
            };
            let passed = compare_record(
                package,
                "own",
                std::slice::from_ref(&g),
                read,
                TARGET,
                &mut diags,
            );
            assert_eq!(passed.is_none(), refused, "{defines:?}");
            if refused {
                assert!(
                    diags.iter().any(|d| d
                        .message
                        .contains("has other `defines` or `includes` than its author checked")),
                    "{defines:?}"
                );
            }
        }
    }

    /// So do `includes`: a record made with some refuses a package read with others or none.
    #[test]
    fn a_fetched_package_s_includes_are_compared() {
        let tmp = tempfile::tempdir().unwrap();
        let mut graph = PackageGraph::default();
        graph.add("bind", tmp.path(), BTreeMap::new()).fetched = true;
        let package = &graph.packages()[0];
        let g = decl("g", vec![]);
        let inc = ["native/inc".to_string()];
        let mut record = CHeaders::default();
        let checked = library_record(tmp.path(), std::slice::from_ref(&g), (&[], &inc), &[]);
        record
            .checked
            .entry(TARGET.into())
            .or_default()
            .insert("own".into(), checked);
        record.write(tmp.path()).unwrap();
        let other = ["native/other".to_string()];
        for (includes, refused) in [(&inc[..], false), (&other[..], true), (&[][..], true)] {
            let mut diags = Diagnostics::default();
            let read = LibraryHeaders {
                headers: &[],
                defines: &[],
                includes,
            };
            let passed = compare_record(
                package,
                "own",
                std::slice::from_ref(&g),
                read,
                TARGET,
                &mut diags,
            );
            assert_eq!(passed.is_none(), refused, "{includes:?}");
        }
    }
}

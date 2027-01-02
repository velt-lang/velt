//! A toolchain's hook objects on stand-ins: the manifest, where the directory is, and what makes
//! an object one that may be linked.

use super::*;

/// The file `rel` (`/`-separated) below `root`, built a component at a time as `find` builds it
/// (on Windows `root.join("a/b")` would mix separators, and the paths would not compare equal).
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |p, part| p.join(part))
}

/// A std root in a new directory with the files `files` (path below it, contents), a minute old.
fn std_with(test: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::Builder::new()
        .prefix(&format!("velt-shipped-{test}-"))
        .tempdir()
        .unwrap();
    let std_root = tmp.path().join("prefix").join("std");
    for (rel, src) in files {
        let path = under(&std_root, rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, src).unwrap();
        set_age(&path, 60);
    }
    (tmp, std_root)
}

/// An object compiled from `files` of `std_root`, as `prebuilt_object::build` hands it over.
fn built(std_root: &Path, files: &[&str]) -> Built {
    let files = (files.iter())
        .map(|rel| {
            let path = under(std_root, rel);
            let src = std::fs::read_to_string(&path).unwrap();
            super::super::prebuilt::file_entry(&path, &src)
        })
        .collect();
    Built {
        object: b"an object".to_vec(),
        entries: vec!["velt_hook_probe [F64] -> F64".into()],
        files,
        tls: vec![],
        statics: vec!["velt_process_str_epoch".into()],
        held: vec!["address std_probe_at_exit".into()],
    }
}

const FILES: [(&str, &str); 2] = [
    ("lang/hooks/probe.velt", "export function probe() {}\n"),
    ("lang/number/digits.velt", "export const TEN = 10;\n"),
];
const RELS: [&str; 2] = ["lang/hooks/probe.velt", "lang/number/digits.velt"];

#[test]
fn a_manifest_reads_back_and_names_nothing_of_the_machine() {
    let (tmp, std_root) = std_with("manifest", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1 (h t)",
        "t",
    )
    .unwrap();
    let text = std::fs::read_to_string(dir.join("m.manifest")).unwrap();
    let manifest = Manifest::parse(&text).expect("a manifest");
    assert_eq!(manifest.render(), text);
    assert_eq!(
        (manifest.compiler.as_str(), manifest.target.as_str()),
        ("velt 1 (h t)", "t")
    );
    let paths: Vec<&str> = manifest.files.iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(paths, RELS);
    // No path of this machine, no size, no time: the hash and the path below std alone.
    assert!(!text.contains(&tmp.path().display().to_string()), "{text}");
    for (hash, rel) in &manifest.files {
        assert!(text.contains(&format!("file {hash}\t{rel}\n")), "{text}");
    }
    assert_eq!(std::fs::read(dir.join("m.o")).unwrap(), b"an object");
    assert!(text.ends_with("\nend\n"), "{text}");
    // The process statics it imports; a symbol that names none is no manifest.
    assert_eq!(manifest.statics, ["velt_process_str_epoch"]);
    // The functions whose address its code takes: `velt dev` keeps the module out of its library.
    assert_eq!(manifest.held, ["address std_probe_at_exit"]);
    let unknown = text.replacen(
        "static velt_process_str_epoch",
        "static velt_process_nothing",
        1,
    );
    assert_ne!(unknown, text);
    assert_eq!(Manifest::parse(&unknown), None);
    // Another form is no manifest.
    assert_eq!(
        Manifest::parse(&text.replacen("module 3", "module 2", 1)),
        None
    );
    assert_eq!(Manifest::parse(&format!("{text}what\n")), None);
    assert_eq!(Manifest::parse(""), None);
}

/// A manifest is read whole or not at all: cut short anywhere (a copy or an unpack that
/// stopped), at a line's end too, it lacks the end marker; and one that lists no std file would
/// vouch for its object against nothing.
#[test]
fn a_manifest_cut_short_or_listing_no_file_is_not_read() {
    let (tmp, std_root) = std_with("cut", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    let path = dir.join("m.manifest");
    let whole = std::fs::read_to_string(&path).unwrap();
    let found = || find(&Check::new(None), &dir, "m", &std_root, "velt 1", "t").is_some();
    assert!(found());
    let lines: Vec<&str> = whole.lines().collect();
    for keep in 1..lines.len() {
        let cut = lines[..keep].join("\n") + "\n";
        std::fs::write(&path, &cut).unwrap();
        assert!(!found(), "{keep} lines: {cut}");
    }
    std::fs::write(&path, &whole[..whole.len() - 2]).unwrap();
    assert!(!found());
    let no_files: Vec<&str> = (lines.iter().copied())
        .filter(|l| !l.starts_with("file "))
        .collect();
    std::fs::write(&path, no_files.join("\n") + "\n").unwrap();
    assert!(!found());
    std::fs::write(&path, &whole).unwrap();
    assert!(found());
}

/// The object is the one the manifest names by its hash: cut short, emptied or replaced, it is
/// neither linked nor stored in the cache.
#[test]
fn a_damaged_object_is_not_taken() {
    let (tmp, std_root) = std_with("damaged", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    let object = dir.join("m.o");
    let found = || find(&Check::new(None), &dir, "m", &std_root, "velt 1", "t");
    assert_eq!(found().map(|s| s.object), Some(object.clone()));
    for damaged in [&b"an obj"[..], b"", b"garbage!!"] {
        std::fs::write(&object, damaged).unwrap();
        assert!(found().is_none(), "{damaged:?}");
    }
    std::fs::remove_file(&object).unwrap();
    assert!(found().is_none());
    std::fs::write(&object, b"an object").unwrap();
    assert!(found().is_some());
}

/// A file the object's world loaded from outside the std root cannot be shipped.
#[test]
fn a_file_outside_std_is_refused() {
    let (tmp, std_root) = std_with("outside", &FILES);
    let outside = tmp.path().join("elsewhere.velt");
    std::fs::write(&outside, "x").unwrap();
    let mut b = built(&std_root, &RELS);
    b.files
        .push(super::super::prebuilt::file_entry(&outside, "x"));
    let err = write(&tmp.path().join("out"), "m", &b, &std_root, "c", "t").unwrap_err();
    assert!(err.contains("is not below the std root"), "{err}");
}

/// The object is taken when it is this compiler's, for this target, and its std files are as
/// they were; the `file` entries it comes with are those of the files now.
#[test]
fn an_object_of_this_toolchain_and_these_sources_is_found() {
    let (tmp, std_root) = std_with("found", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let b = built(&std_root, &RELS);
    write(&dir, "m", &b, &std_root, "velt 1", "t").unwrap();
    let found = find(&Check::new(None), &dir, "m", &std_root, "velt 1", "t").expect("found");
    assert_eq!(found.object, dir.join("m.o"));
    assert_eq!(found.entries, b.entries);
    assert_eq!(found.files, b.files);
    // The same sources in another place (an install is a copy): found, with that place's entries.
    let copy = tmp.path().join("copy");
    for (rel, src) in FILES {
        let path = under(&copy, rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, src).unwrap();
    }
    let moved = find(&Check::new(None), &dir, "m", &copy, "velt 1", "t").expect("found");
    assert!(moved
        .files
        .iter()
        .all(|f| f.contains(&copy.display().to_string())));
    assert_eq!(
        find(&Check::new(None), &dir, "other", &std_root, "velt 1", "t").map(|f| f.object),
        None
    );
}

/// Not taken: another compiler's, another target's, a source that changed or is gone, an object
/// that is gone.
#[test]
fn anything_else_is_not_found() {
    let (tmp, std_root) = std_with("stale", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    let found = |compiler: &str, target: &str| {
        find(&Check::new(None), &dir, "m", &std_root, compiler, target).is_some()
    };
    assert!(found("velt 1", "t"));
    assert!(!found("velt 2", "t"));
    assert!(!found("velt 1", "u"));
    let source = under(&std_root, RELS[1]);
    std::fs::write(&source, "export const TEN = 11;\n").unwrap();
    assert!(!found("velt 1", "t"));
    std::fs::write(&source, FILES[1].1).unwrap();
    assert!(found("velt 1", "t"));
    std::fs::remove_file(&source).unwrap();
    assert!(!found("velt 1", "t"));
    std::fs::write(&source, FILES[1].1).unwrap();
    std::fs::remove_file(dir.join("m.o")).unwrap();
    assert!(!found("velt 1", "t"));
}

/// A manifest's path is one below the std root, or the object is not taken: a path out of it
/// would have this read, and vouch for, a file that is not std's.
#[test]
fn a_path_out_of_the_std_root_is_not_followed() {
    let std_root = Path::new("/p/std");
    assert_eq!(
        below(std_root, "lang/a.velt"),
        Some(PathBuf::from("/p/std/lang/a.velt"))
    );
    for bad in [
        "../x.velt",
        "lang/../../x",
        "/etc/passwd",
        "",
        "a//b",
        "./a",
        "c:\\x",
        "a\\b",
    ] {
        assert_eq!(below(std_root, bad), None, "{bad:?}");
    }
    let (tmp, std_root) = std_with("escape", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    let manifest = dir.join("m.manifest");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace(RELS[1], "../std/lang/number/digits.velt"),
    )
    .unwrap();
    assert!(find(&Check::new(None), &dir, "m", &std_root, "velt 1", "t").is_none());
}

/// The objects are an installed toolchain's: `<prefix>/bin/velt` with `<prefix>/std`, and only
/// where the toolchain has the directory.
#[test]
fn the_directory_is_an_installed_toolchain_s() {
    let (tmp, std_root) = std_with("dir", &FILES);
    let prefix = tmp.path().join("prefix");
    let exe = prefix.join("bin").join("velt");
    assert_eq!(dir_of(&exe, &std_root, "t"), None);
    let dir = prefix.join("lib/hooks/t");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(dir_of(&exe, &std_root, "t"), Some(dir));
    assert_eq!(dir_of(&exe, &std_root, "u"), None);
    // A development build (no `bin`), and a std root from elsewhere (`$VELT_STD`).
    assert_eq!(
        dir_of(&prefix.join("target/debug/velt"), &std_root, "t"),
        None
    );
    assert_eq!(dir_of(&exe, &tmp.path().join("other/std"), "t"), None);
}

/// Objects made for a debug runtime (std's `debug-runtime` variants) serve builds that link one,
/// and only those; a release runtime's serve the others. A debug `velt` takes the objects its own
/// `velt cache hooks` wrote (tests/install_layout.rs).
#[test]
fn an_object_serves_builds_of_its_own_kind_of_runtime() {
    let (tmp, std_root) = std_with("runtime", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let debug = compiler_line(true, ObjectHeap::Checks);
    let release = compiler_line(false, ObjectHeap::Hooks);
    assert_ne!(debug, release);
    write(&dir, "m", &built(&std_root, &RELS), &std_root, &debug, "t").unwrap();
    assert!(find(&Check::new(None), &dir, "m", &std_root, &debug, "t").is_some());
    assert!(find(&Check::new(None), &dir, "m", &std_root, &release, "t").is_none());
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        &release,
        "t",
    )
    .unwrap();
    assert!(find(&Check::new(None), &dir, "m", &std_root, &release, "t").is_some());
    assert!(find(&Check::new(None), &dir, "m", &std_root, &debug, "t").is_none());
}

thread_local! {
    /// The manifests this thread checked by hashing ([`Check::files`] without a record).
    pub(super) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The listed std files this thread looked at ([`StdFile::look`]).
    pub(super) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Make `path` last modified `secs` seconds ago.
fn set_age(path: &Path, secs: u64) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    let time = std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
    file.set_modified(time).unwrap();
}

/// A build cache of its own in `tmp`.
fn cache_in(tmp: &Path) -> &'static velt_build_cache::Cache {
    Box::leak(Box::new(velt_build_cache::Cache::new(
        &tmp.join("cache"),
        u64::MAX,
    )))
}

/// A later build (a new `Check`) finds an object that checked out by the sizes and times the
/// cache recorded, hashing nothing; with the cache off, every build hashes.
#[test]
fn a_checked_object_is_found_again_by_sizes_and_times() {
    let (tmp, std_root) = std_with("checked", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let b = built(&std_root, &RELS);
    write(&dir, "m", &b, &std_root, "velt 1", "t").unwrap();
    set_age(&dir.join("m.o"), 60);
    let cache = cache_in(tmp.path());
    let hashed = || HASHED.with(|n| n.get());
    let found = |cache| find(&Check::new(cache), &dir, "m", &std_root, "velt 1", "t");
    let before = hashed();
    let first = found(Some(cache)).expect("found");
    assert_eq!(hashed(), before + 1);
    let again = found(Some(cache)).expect("found");
    assert_eq!(hashed(), before + 1, "a recorded check hashes nothing");
    assert_eq!(
        (first.files, again.files.clone()),
        (b.files.clone(), b.files)
    );
    // A file touched (the same contents, another time): hashed once, then recorded anew.
    set_age(&under(&std_root, RELS[0]), 50);
    assert!(found(Some(cache)).is_some());
    assert!(found(Some(cache)).is_some());
    assert_eq!(hashed(), before + 2, "a touched file is recorded again");
    assert!(found(None).is_some());
    assert!(found(None).is_some());
    assert_eq!(hashed(), before + 4);
}

/// The objects of a build list mostly the same std files: each is looked at once, and is the same for
/// all of them however it changes meanwhile. The next build looks again.
#[test]
fn a_std_file_is_looked_at_once_for_all_objects_of_a_build() {
    let (tmp, std_root) = std_with("once", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let b = built(&std_root, &RELS);
    let modules = ["m", "n", "o"];
    for m in modules {
        write(&dir, m, &b, &std_root, "velt 1", "t").unwrap();
        set_age(&dir.join(format!("{m}.o")), 60);
    }
    let looked = || LOOKED.with(|n| n.get());
    let build = Check::new(Some(cache_in(tmp.path())));
    let before = looked();
    let first = find(&build, &dir, "m", &std_root, "velt 1", "t").expect("found");
    assert_eq!(looked(), before + RELS.len());
    set_age(&under(&std_root, RELS[0]), 50);
    for m in modules {
        let found = find(&build, &dir, m, &std_root, "velt 1", "t").expect("found");
        assert_eq!(found.files, first.files, "{m}");
    }
    assert_eq!(looked(), before + RELS.len(), "looked at again");
    let next = Check::new(None);
    let later = find(&next, &dir, "m", &std_root, "velt 1", "t").expect("found");
    assert_ne!(later.files, first.files, "a new time of a file isn't seen");
}

/// Nothing is remembered of a file whose time is not settled, in the cache or in the process: a
/// later write may leave it the same size and time.
#[test]
fn an_edit_in_the_tick_of_a_check_is_seen() {
    let (tmp, std_root) = std_with("tick", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let b = built(&std_root, &RELS);
    write(&dir, "m", &b, &std_root, "velt 1", "t").unwrap();
    set_age(&dir.join("m.o"), 60);
    // A time that is not settled however long this test takes.
    let tick = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    let (rel, src) = FILES[1];
    let file = under(&std_root, rel);
    let write_at_tick = |src: &str| {
        std::fs::write(&file, src).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
        f.set_modified(tick).unwrap();
    };
    let caches = [None, Some(cache_in(tmp.path()))];
    for cache in caches {
        let found = || find(&Check::new(cache), &dir, "m", &std_root, "velt 1", "t");
        write_at_tick(src);
        let files = found().expect("found").files;
        let entry = (files.iter()).find(|e| Path::new(e.split_once('\t').unwrap().1) == file);
        let head = entry.unwrap().split_once('\t').unwrap().0;
        assert_eq!(head.split(' ').count(), 2, "an entry with a time: {head}");
        write_at_tick("export const TEN = 11;\n");
        assert!(found().is_none(), "an edit of the same size and time");
    }
}

/// The record holds the size and time of the object and of every std file: a change to any of
/// them is checked by hashing again, so an edited file or a damaged object is not taken.
#[test]
fn a_recorded_check_does_not_hide_an_edit() {
    let (tmp, std_root) = std_with("edit", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    set_age(&dir.join("m.o"), 60);
    let cache = cache_in(tmp.path());
    let found = || {
        find(
            &Check::new(Some(cache)),
            &dir,
            "m",
            &std_root,
            "velt 1",
            "t",
        )
        .is_some()
    };
    assert!(found());
    let (rel, src) = FILES[1];
    let file = under(&std_root, rel);
    std::fs::write(&file, "export const TEN = 11;\n").unwrap();
    set_age(&file, 50);
    assert!(!found(), "an edit of the same size");
    std::fs::write(&file, src).unwrap();
    set_age(&file, 40);
    assert!(found(), "the same contents again");
    let object = dir.join("m.o");
    std::fs::write(&object, b"an abject").unwrap();
    set_age(&object, 30);
    assert!(!found(), "a damaged object of the same size");
}

/// Objects that call mimalloc directly (std's heap hooks) serve only builds that allocate so too:
/// a build with std's checking allocator (a debug runtime's) makes its own, and the other way
/// round. The generator host's line has no allocator's mark.
#[test]
fn an_object_serves_builds_of_its_own_allocator() {
    let (tmp, std_root) = std_with("allocator", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    let hooks = compiler_line(false, ObjectHeap::Hooks);
    let checks = compiler_line(false, ObjectHeap::Checks);
    assert_ne!(hooks, checks);
    assert!(!host_compiler_line().contains("(heap-"));
    write(&dir, "m", &built(&std_root, &RELS), &std_root, &hooks, "t").unwrap();
    assert!(find(&Check::new(None), &dir, "m", &std_root, &hooks, "t").is_some());
    assert!(find(&Check::new(None), &dir, "m", &std_root, &checks, "t").is_none());
}

/// A build looks at each file once (`Check::stat`): the manifests of the modules `velt dev`'s
/// library holds list 2,550 entries of 248 files for a 10,000-line program, and a look per entry
/// cost its warm start about 475 ms on Windows. The second look answers from memory, even after
/// the file changed (a later build looks again).
#[test]
fn a_build_looks_at_each_file_once() {
    let (_tmp, std_root) = std_with("stat-once", &[("lang/a.velt", "export const A = 1;\n")]);
    let file = under(&std_root, "lang/a.velt");
    let check = Check::new(None);
    let first = check.stat(&file);
    assert_eq!(first.map(|(size, _)| size), Some(20));
    std::fs::write(&file, "export const A = 12345;\n").unwrap();
    assert_eq!(check.stat(&file), first);
    assert_eq!(Check::new(None).stat(&file).map(|(size, _)| size), Some(24));
}

/// A build that has std's print looks at no std file for an object that checked out with the print; any
/// change, of std, of the object or of its manifest, or a lost record, has it checked file by file.
#[test]
fn an_object_checked_out_with_std_s_print_is_found_by_it() {
    let (tmp, std_root) = std_with("print", &FILES);
    let dir = tmp.path().join("prefix/lib/hooks/t");
    write(
        &dir,
        "m",
        &built(&std_root, &RELS),
        &std_root,
        "velt 1",
        "t",
    )
    .unwrap();
    let ages = |secs| {
        for f in ["m.o", "m.manifest"] {
            set_age(&dir.join(f), secs);
        }
    };
    ages(60);
    let cache = cache_in(tmp.path());
    let print = || crate::driver::all_std::std_print(&std_root).expect("a print");
    // One build with the print it listed: whether the object is found, and the std files looked at.
    let build = |cache, print: &str| {
        let before = LOOKED.with(|n| n.get());
        let mut check = Check::new(cache);
        check.of_std(&std_root, print);
        let found = find(&check, &dir, "m", &std_root, "velt 1", "t");
        check.keep();
        let looked = LOOKED.with(|n| n.get()) - before;
        (found.map(|f| f.entries.len()), looked)
    };
    let some = Some(cache);
    let whole = (Some(1), RELS.len());
    let first = print();
    assert_eq!(build(some, &first), whole);
    assert_eq!(build(some, &first), (Some(1), 0));
    // Without a cache there is no record, and a build without a print takes none.
    assert_eq!(build(None, &first), whole);
    let before = LOOKED.with(|n| n.get());
    assert!(find(&Check::new(some), &dir, "m", &std_root, "velt 1", "t").is_some());
    assert_eq!(LOOKED.with(|n| n.get()) - before, RELS.len());
    // Another compiler's object isn't taken by the print either.
    let mut other = Check::new(some);
    other.of_std(&std_root, &first);
    assert!(find(&other, &dir, "m", &std_root, "velt 2", "t").is_none());

    // The object or its manifest written again: the first time file by file.
    ages(50);
    assert_eq!(build(some, &first), whole);
    assert_eq!(build(some, &first), (Some(1), 0));

    // An edit of std is another print: the object is of other sources.
    let (rel, src) = FILES[1];
    let file = under(&std_root, rel);
    std::fs::write(&file, src.replace("10", "11")).unwrap();
    set_age(&file, 30);
    let edited = print();
    assert_ne!(edited, first);
    assert_eq!(build(some, &edited).0, None);
    assert_eq!(build(some, &edited).0, None);
    // A build that listed std before the edit took back: nothing is kept for a print std hasn't any more.
    std::fs::write(&file, src).unwrap();
    set_age(&file, 20);
    assert_eq!(build(some, &edited), whole);
    assert_eq!(build(some, &edited), whole);
    let back = print();
    assert_eq!(build(some, &back), whole);
    assert_eq!(build(some, &back), (Some(1), 0));

    // One byte of the object changed, its size the same: its time tells, and its hash that it isn't the one
    // of the manifest. (With its old time too it would be taken, as every file here is.)
    let object = dir.join("m.o");
    let mut bytes = std::fs::read(&object).unwrap();
    let len = bytes.len();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&object, &bytes).unwrap();
    set_age(&object, 40);
    assert_eq!(std::fs::metadata(&object).unwrap().len(), len as u64);
    assert_eq!(build(some, &back).0, None);
    assert_eq!(build(some, &back).0, None);
    // The right one again, at that time: found, and by the print from the next build on.
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&object, &bytes).unwrap();
    set_age(&object, 35);
    assert_eq!(build(some, &back), whole);
    assert_eq!(build(some, &back), (Some(1), 0));
}

//! Prebuilt hook modules' finder on stand-ins: what is linked, what is a miss, and which
//! builds look objects up.

use super::*;

/// A finder over the cache in `dir` that links what it finds.
fn finder(dir: &Path) -> Finder {
    let cache: &'static _ = Box::leak(Box::new(velt_build_cache::Cache::new(
        &dir.join("cache"),
        u64::MAX,
    )));
    Finder {
        cache: Some(cache),
        manifests: dir.join("cache/warm/hooks"),
        shipped: None,
        base: KeyHasher::new(),
        std_root: dir.join("std"),
        target: String::new(),
        cpu: None,
        linking: true,
        seen: Mutex::default(),
        check: super::super::shipped::Check::new(Some(cache)),
        jit: None,
        debug_runtime: false,
        heap: crate::driver::heap_hooks::ObjectHeap::Hooks,
        release: false,
        entries: Default::default(),
    }
}

/// An object found by the check and gone from the cache by the link (another build's
/// garbage collection, `velt clean --cache`) is still linked: sema has called it by then.
#[test]
fn an_object_gone_from_the_cache_by_the_link_is_still_linked() {
    let tmp = tempfile::tempdir().unwrap();
    let finder = finder(tmp.path());
    let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
    let (h, symbol) = (&HOOKS[hook], prebuilt::symbol(&HOOKS[hook]));
    let line = entry_line(
        &symbol,
        &[vir::Ty::F64, vir::Ty::I64, vir::Ty::Ptr],
        vir::Ty::Unit,
    );
    // What a fill stores: the object, and a manifest naming it (no std files).
    let key = finder.lookup_key(h.module_entry);
    let object_key = object_key(&key, &[]);
    let built = tmp.path().join("built.o");
    std::fs::write(&built, b"object bytes").unwrap();
    assert!(finder.cache.unwrap().put_file(KIND, &object_key, &built));
    let manifest = Manifest {
        object: object_key.hex(),
        entries: vec![line],
        files: vec![],
        tls: vec![],
        statics: vec![],
        held: vec![],
    };
    write_atomically(&finder.manifest_path(&key), &manifest.render()).unwrap();

    assert!(finder.linked(hook));
    finder.cache.unwrap().clear().unwrap();
    assert_eq!(finder.cache.unwrap().path_of(KIND, &object_key), None);
    let program = vir::Program {
        externs: vec![vir::ExternFn {
            symbol,
            params: vec![vir::Ty::F64, vir::Ty::I64, vir::Ty::Ptr],
            ret: vir::Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        }],
        ..vir::Program::default()
    };
    let found = finder.found();
    let Linked { objects, tls, .. } = linked_objects(&program, &found, false).unwrap();
    assert!(tls.is_empty());
    let place = super::super::Place {
        dir: tmp.path().join("app.std"),
        ext: "o".into(),
    };
    let placed = super::super::prebuilt_pair::put(&place, &objects, false).unwrap();
    assert_eq!(placed, [place.dir.join("hook0.o")]);
    assert_eq!(std::fs::read(&placed[0]).unwrap(), b"object bytes");
    // Of an object in two versions, the program's.
    let pair = tmp.path().join("pair.o");
    let file = super::super::prebuilt_pair::join(b"plain", b"with pads");
    std::fs::write(&pair, file).unwrap();
    for (catches, object) in [(false, &b"plain"[..]), (true, b"with pads")] {
        let placed =
            super::super::prebuilt_pair::put(&place, std::slice::from_ref(&pair), catches).unwrap();
        assert_eq!(std::fs::read(&placed[0]).unwrap(), object);
    }
    // The pin goes with the build.
    let pinned = found[0].1.object.clone();
    drop(found);
    drop(finder);
    assert!(!pinned.exists());
}

/// Set the time `dir` last changed to `by` ago.
fn backdate(dir: &Path, by: std::time::Duration) {
    #[cfg(unix)]
    let f = std::fs::File::open(dir).unwrap();
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (a directory).
        (std::fs::OpenOptions::new().access_mode(0x100))
            .custom_flags(0x0200_0000)
            .open(dir)
            .unwrap()
    };
    f.set_modified(std::time::SystemTime::now() - by).unwrap();
}

/// A pin directory a killed build left goes once it is older than any build runs; a fresh
/// one (a build running now) and other directories stay.
#[test]
fn a_stale_pin_directory_is_swept() {
    let tmp = tempfile::tempdir().unwrap();
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let dir = |name: &str, age| {
        let d = tmp.path().join(name);
        std::fs::create_dir(&d).unwrap();
        std::fs::write(d.join("object"), b"object bytes").unwrap();
        backdate(&d, age);
        d
    };
    let stale = dir("velt-hook-4242-0", day * 2);
    let fresh = dir("velt-hook-4243-0", day / 2);
    let other = dir("other-4242-0", day * 2);
    sweep_stale_pins(tmp.path(), std::time::SystemTime::now());
    assert!(!stale.exists());
    assert!(fresh.join("object").exists());
    assert!(other.join("object").exists());
}

/// The sweep runs when its marker is missing or older than an hour, and renews the marker;
/// a build within the hour lists no temporary directory.
#[test]
fn the_sweep_runs_at_most_once_an_hour() {
    let tmp = tempfile::tempdir().unwrap();
    let swept = velt_build_cache::hooks_swept(&velt_build_cache::hooks_dir(tmp.path()));
    let now = std::time::SystemTime::now();
    assert!(sweep_due(&swept, now));
    assert!(!sweep_due(&swept, now));
    let later = now + SWEEP_EVERY / 2;
    assert!(!sweep_due(&swept, later));
    let past = now + SWEEP_EVERY + std::time::Duration::from_secs(1);
    assert!(sweep_due(&swept, past));
    assert!(!sweep_due(&swept, past));
}

/// A directory left by a killed build whose process had this one's id is passed over: the object
/// is pinned under the next number.
#[test]
fn a_pin_directory_left_by_another_build_is_passed_over() {
    let tmp = tempfile::tempdir().unwrap();
    let object = tmp.path().join("cached");
    std::fs::write(&object, b"object").unwrap();
    let swept = tmp.path().join("swept");
    let first = pin(&object, &swept).unwrap();
    let name = first.0 .0.file_name().unwrap().to_str().unwrap();
    let (process, n) = name.rsplit_once('-').unwrap();
    let n: usize = n.parse().unwrap();
    // Other tests of this process may take some of the numbers.
    let left: Vec<_> = (n + 1..n + 9)
        .map(|n| std::env::temp_dir().join(format!("{process}-{n}")))
        .filter(|d| std::fs::create_dir(d).is_ok())
        .collect();
    let second = pin(&object, &swept);
    left.iter().for_each(|d| std::fs::remove_dir(d).unwrap());
    let (_dir, pinned) = second.expect("passed over");
    assert_eq!(std::fs::read(pinned).unwrap(), b"object");
}

/// An object gone before the check is a miss: the build loads the module.
#[test]
fn an_object_gone_before_the_check_is_a_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let finder = finder(tmp.path());
    let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
    let key = finder.lookup_key(HOOKS[hook].module_entry);
    let manifest = Manifest {
        object: object_key(&key, &[]).hex(),
        entries: vec![],
        files: vec![],
        tls: vec![],
        statics: vec![],
        held: vec![],
    };
    write_atomically(&finder.manifest_path(&key), &manifest.render()).unwrap();
    assert!(!finder.linked(hook));
    assert!(finder.found().is_empty());
}

/// The lookup takes the object's key the manifest records, not one hashed again from its files:
/// a std file that changed since the fill is still a miss, and a file copied with the same
/// contents (another time) still finds the object.
#[test]
fn a_changed_std_file_is_a_miss_and_a_copy_of_the_same_is_not() {
    let check = |change: fn(&Path)| {
        let tmp = tempfile::tempdir().unwrap();
        let finder = finder(tmp.path());
        let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
        let key = finder.lookup_key(HOOKS[hook].module_entry);
        let std_file = tmp.path().join("probe.velt");
        std::fs::write(&std_file, "export function f() {}\n").unwrap();
        let files = vec![file_entry(&std_file, "export function f() {}\n")];
        let object_key = object_key(&key, &files);
        let built = tmp.path().join("built.o");
        std::fs::write(&built, b"object bytes").unwrap();
        assert!(finder.cache.unwrap().put_file(KIND, &object_key, &built));
        let manifest = Manifest {
            object: object_key.hex(),
            entries: vec![],
            files,
            tls: vec![],
            statics: vec![],
            held: vec![],
        };
        write_atomically(&finder.manifest_path(&key), &manifest.render()).unwrap();
        change(&std_file);
        finder.linked(hook)
    };
    assert!(check(|_| {}));
    assert!(!check(
        |f| std::fs::write(f, "export function g() {}\n").unwrap()
    ));
    assert!(check(|f| {
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let file = std::fs::File::options().write(true).open(f).unwrap();
        file.set_modified(t).unwrap();
    }));
}

/// The manifests of two modules that list the same std file look at it once in a build (the
/// finder's `Check::stat`): the second lookup takes the size and time the first found, so a
/// rewrite in between goes unseen until the next build's finder, which looks again. (A look per
/// entry cost `velt dev`'s warm start of a 10,000-line program about 475 ms on Windows.)
#[test]
fn the_manifests_of_a_build_look_at_a_shared_std_file_once() {
    let tmp = tempfile::tempdir().unwrap();
    let mut modules: Vec<&str> = HOOKS.iter().map(|h| h.module_entry).collect();
    modules.sort_unstable();
    modules.dedup();
    let (one, two) = (modules[0], modules[1]);
    let std_file = tmp.path().join("shared.velt");
    std::fs::write(&std_file, "export function f() {}\n").unwrap();
    // Settled (`vpm::probe::is_settled`): the manifests record its size and time.
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let file = std::fs::File::options()
        .write(true)
        .open(&std_file)
        .unwrap();
    file.set_modified(hour_ago).unwrap();
    drop(file);
    let files = vec![file_entry(&std_file, "export function f() {}\n")];
    let head = files[0].split('\t').next().unwrap();
    assert_eq!(head.split(' ').count(), 4, "{}", files[0]);
    let store = |finder: &Finder, module: &str| {
        let key = finder.lookup_key(module);
        let object_key = object_key(&key, &files);
        let built = tmp.path().join("built.o");
        std::fs::write(&built, b"object bytes").unwrap();
        assert!(finder.cache.unwrap().put_file(KIND, &object_key, &built));
        let manifest = Manifest {
            object: object_key.hex(),
            entries: vec![],
            files: files.clone(),
            tls: vec![],
            statics: vec![],
            held: vec![],
        };
        write_atomically(&finder.manifest_path(&key), &manifest.render()).unwrap();
    };
    let build = finder(tmp.path());
    store(&build, one);
    store(&build, two);
    assert!(build.cached(one).is_ok());
    std::fs::write(&std_file, "export function longer() {}\n").unwrap();
    assert!(build.cached(two).is_ok(), "the file was looked at again");
    assert!(finder(tmp.path()).cached(two).is_err());
}

/// A manifest's object line is the key's lowercase hex; anything else finds nothing.
#[test]
fn an_object_line_reads_back_as_its_key() {
    let key = Key::of(&[b"probe"]);
    assert_eq!(key_of_hex(&key.hex()), Some(key));
    let key = Key([0xab; 32]);
    assert_eq!(key_of_hex(&key.hex()), Some(key));
    assert_eq!(key_of_hex(&key.hex()[1..]), None);
    assert_eq!(key_of_hex(&key.hex().to_uppercase()), None);
    assert_eq!(key_of_hex(&"g".repeat(64)), None);
}

/// A debug build for arm64 Linux looks prebuilt objects up like one for x86-64 Linux (#3315: its
/// link gets the outline-atomics helpers the objects call, `crate::link`), where this machine's
/// std root and settings let a finder be made, as in this repository's tests.
#[test]
fn a_debug_build_for_arm64_linux_has_a_finder_where_x86_64_linux_has() {
    let finder = |target: &str| {
        Finder::for_build(&BuildOptions {
            target: Some(target.into()),
            ..Default::default()
        })
        .is_some()
    };
    let x86 = finder("x86_64-unknown-linux-gnu");
    assert_eq!(finder("aarch64-unknown-linux-gnu"), x86);
    if !x86 {
        eprintln!("note: no finder for x86-64 Linux here; the comparison says little");
    }
}

/// Store a stand-in object of the module of `hook` in `finder`'s cache, its manifest listing
/// `statics`, and `held`.
fn store_stand_in(
    finder: &Finder,
    dir: &Path,
    hook: usize,
    [tls, statics, held]: [Vec<String>; 3],
) {
    let key = finder.lookup_key(HOOKS[hook].module_entry);
    let object_key = object_key(&key, &[]);
    let built = dir.join("built.o");
    std::fs::write(&built, b"object bytes").unwrap();
    assert!(finder.cache.unwrap().put_file(KIND, &object_key, &built));
    let manifest = Manifest {
        object: object_key.hex(),
        entries: vec![],
        files: vec![],
        tls,
        statics,
        held,
    };
    write_atomically(&finder.manifest_path(&key), &manifest.render()).unwrap();
}

/// Of several builds that miss an object one makes it: another doesn't wait, one that comes when it is there makes
/// none, and where the directory can't be locked each makes its own.
#[test]
fn one_build_makes_an_object() {
    let tmp = tempfile::tempdir().unwrap();
    let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
    let module = HOOKS[hook].module_entry;
    let (one, other) = (finder(tmp.path()), finder(tmp.path()));
    let made = one.unless_made(module, || {
        assert_eq!(other.unless_made(module, || "twice"), None);
        "once"
    });
    assert_eq!(made, Some("once"));
    // It made none: the next one tries.
    assert_eq!(other.unless_made(module, || "again"), Some("again"));
    store_stand_in(&one, tmp.path(), hook, [vec![], vec![], vec![]]);
    assert_eq!(other.unless_made(module, || "anew"), None);

    let mut nowhere = finder(tmp.path());
    let file = tmp.path().join("file");
    std::fs::write(&file, "").unwrap();
    nowhere.manifests = file.join("hooks");
    assert_eq!(nowhere.unless_made(module, || "its own"), Some("its own"));
}

/// `velt dev`'s finder (`prebuilt_jit.rs`): a library the cache lacks is a miss for this check
/// (it is linked in the background), one that can't be linked (here, not an object at all) says
/// why. A module that keeps thread-local values is in it (the library defines them, with both
/// accessors of each), and so is one that imports a process static `velt` defines
/// (`dev/process_statics.rs`); one importing another static is in none. Each module left out is
/// compiled in: never an error.
#[test]
fn a_jit_finder_misses_what_its_library_cannot_hold() {
    let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
    let jit = |dir: &Path| Finder {
        target: velt_link::host_triple(),
        linking: false,
        jit: Some(jit::Library::new(false)),
        ..finder(dir)
    };
    let tmp = tempfile::tempdir().unwrap();
    let unlinkable = jit(tmp.path());
    store_stand_in(&unlinkable, tmp.path(), hook, [vec![], vec![], vec![]]);
    let (found, lasting) = unlinkable.qualifying();
    assert_eq!((found.len(), lasting.len()), (1, 0));
    let key = unlinkable.key_of("test", &found).unwrap();
    let objects: Vec<PathBuf> = found.iter().map(|(_, f)| f.object.clone()).collect();
    let cache = unlinkable.cache.unwrap();
    let why = jit::link(&unlinkable.target, cache, &key, &objects, [&[], &[]]).unwrap_err();
    assert!(why.contains("linker"), "{why}");
    let why = unlinkable.library(found).err().unwrap_or_default();
    assert!(why.contains("being linked"), "{why}");
    assert!(!unlinkable.linked(hook));
    let tmp = tempfile::tempdir().unwrap();
    let shared = jit(tmp.path());
    let tls = "velt_tls_get_11522480141130477179_64_0".to_string();
    store_stand_in(
        &shared,
        tmp.path(),
        hook,
        [vec![tls.clone()], vec![], vec![]],
    );
    let (found, _) = shared.qualifying();
    assert_eq!(jit::thread_locals(&found), std::slice::from_ref(&tls));
    let set = "velt_tls_set_11522480141130477179_64_0".to_string();
    assert_eq!(jit::accessors(&[tls.clone(), set.clone()]), [tls, set]);
    let tmp = tempfile::tempdir().unwrap();
    let foreign = jit(tmp.path());
    let other = "velt_process_not_velts".to_string();
    store_stand_in(&foreign, tmp.path(), hook, [vec![], vec![other], vec![]]);
    let (found, lasting) = foreign.qualifying();
    assert!(found.is_empty() && lasting.is_empty());
    let why = foreign.library(found).err().unwrap_or_default();
    assert!(why.contains("none of their objects"), "{why}");
    assert!(!foreign.linked(hook));
    let tmp = tempfile::tempdir().unwrap();
    let hosted = jit(tmp.path());
    let epoch = "velt_process_str_epoch".to_string();
    store_stand_in(&hosted, tmp.path(), hook, [vec![], vec![epoch], vec![]]);
    let (found, _) = hosted.qualifying();
    assert_eq!(found.len(), 1);
}

/// The lasting modules (`prebuilt_lasting.rs`) are told by what their objects hold: a word of state or a function's
/// address, or a thread-local value of such a module. The words they take from a program are the library's.
#[test]
fn a_module_lasts_for_what_its_object_holds() {
    let named = |held: &[&str], tls: &[u64], statics: &[&str]| {
        let tmp = tempfile::tempdir().unwrap();
        let hook = prebuilt::of_symbol("velt_hook_prebuilt_probe_text").unwrap();
        let finder = finder(tmp.path());
        let owned = |all: &[&str]| all.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let tls = tls.iter().map(|id| format!("velt_tls_get_{id}_64_0"));
        let kept = [tls.collect(), owned(statics), owned(held)];
        store_stand_in(&finder, tmp.path(), hook, kept);
        std::sync::Arc::new(finder.find(HOOKS[hook].module_entry).unwrap())
    };
    let word = "velt_word_00000000000000ab 0700000000000000";
    let not_velts = (HOOKS.iter())
        .filter(|h| matches!(h.sig, velt_common::hook_sig::Sig::ProcessStatic))
        .map(prebuilt::static_symbol)
        .find(|s| !crate::dev::process_statics::defines(s))
        .expect("one `velt` has no word of");
    let found = vec![
        ("plain", named(&[], &[1], &[])),
        (
            "state",
            named(&["state 00000000000000ab"], &[2, 3], &[word]),
        ),
        ("address", named(&["address f"], &[], &[&not_velts])),
        ("shares", named(&[], &[3, 4], &["velt_process_str_epoch"])),
        ("shares its", named(&[], &[4], &[])),
    ];
    let mut lasting = jit::lasting::which(&found);
    lasting.sort_unstable();
    assert_eq!(lasting, ["address", "shares", "shares its", "state"]);
    // (`velt` has the epoch's word.)
    assert_eq!(
        jit::lasting::words(&found),
        [
            &format!("{not_velts}=0000000000000000"),
            "velt_word_00000000000000ab=0700000000000000",
        ]
    );
}

/// The first check takes the finder that was at work beside the load, with what it found; one after it looks for
/// itself.
#[test]
fn a_finder_at_work_goes_to_one_check() {
    let opts = BuildOptions::default();
    let ahead = jit::Ahead::begin(&opts, false);
    let looked = || {
        let finder = Finder::for_jit(&opts, false, Some(&ahead)).expect("std and a build cache");
        finder.jit.expect("for the JIT").has_looked()
    };
    assert_eq!([looked(), looked()], [true, false]);
}

/// A library is kept while its modules are what it was linked from: a module found later says nothing of it, and one
/// that is another or that isn't found any more does.
#[test]
fn a_library_has_its_modules_while_they_are_as_it_was_linked() {
    let found = |hook: &str, text: &str| {
        let hook = prebuilt::of_symbol(hook).unwrap();
        let f = Found {
            object: PathBuf::new(),
            entries: vec![],
            files: vec![
                format!("file {text} 1 2\tstd/a.velt"),
                "file same\tstd/b.velt".into(),
            ],
            tls: vec![],
            statics: vec![],
            held: vec![],
            shipped: false,
            _pinned: None,
        };
        let object = prebuilt::object_of(HOOKS[hook].module_entry, false);
        (object, Arc::new(f))
    };
    // (The executor's object serves this one of another module.)
    let [one, other] = ["velt_hook_program_thread", "velt_hook_string_trim"];
    assert_eq!(found(one, "was").0, prebuilt::EXECUTOR);
    let library = jit::HookLibrary {
        key: String::new(),
        file: PathBuf::new(),
        symbols: vec![one.into()],
        entries: vec![
            "file was\tstd/a.velt".into(),
            "file same 3 4\tstd/b.velt".into(),
        ],
    };
    let has = |found: &[(&'static str, Arc<Found>)]| {
        let has = library.still_has(&found.to_vec())?;
        Some(has.iter().map(|(m, _)| *m).collect::<Vec<_>>())
    };
    let (was, more) = (found(one, "was"), found(other, "was"));
    assert_eq!(has(std::slice::from_ref(&was)), Some(vec![was.0]));
    assert_eq!(has(&[more.clone(), was.clone()]), Some(vec![was.0]));
    assert_eq!(has(&[more.clone(), found(one, "now")]), None);
    assert_eq!(has(&[more]), None);
}

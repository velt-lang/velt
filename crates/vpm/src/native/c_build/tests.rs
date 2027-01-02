//! The bundle's key, the compile's arguments and what a compile may read, without zig.

use super::*;

const MANIFEST: &str = "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"p\", version: \"1.0.0\", native: { c: { tiny: { sources: [\"native/a.c\"], defines: { X: \"1\" } } } } };\n";

/// The key, by the contents of every file.
fn full_key(req: &CBuildRequest) -> Result<String, String> {
    key(req, &|path| std::fs::read(path).map_err(|e| e.to_string()))
}

/// A build with nothing changed reads no C source, and one with a change is as new: other text of the
/// same length, a file more, one less, and a change made within the last two seconds, which the
/// times may not show.
#[test]
fn unchanged_sources_are_read_once() {
    use std::time::{Duration, SystemTime};
    let tmp = tempfile::tempdir().unwrap();
    let root = &tmp.path().join("p");
    std::fs::create_dir_all(root.join("native")).unwrap();
    std::fs::write(root.join("package.velt"), MANIFEST).unwrap();
    let write = |name: &str, text: &str, ago: u64| {
        let path = root.join("native").join(name);
        std::fs::write(&path, text).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let time = SystemTime::now() - Duration::from_secs(ago);
        file.set_modified(time).unwrap();
    };
    // Until the file system's clock tells the next change from the last.
    let settle = || {
        let names = native_files(root).unwrap();
        while (names.iter()).any(|n| crate::file_state::of(&root.join(n)).is_none()) {
            std::thread::sleep(Duration::from_millis(50)); // timing: the file system's clock.
        }
    };
    write("a.c", "int a;\n", 90);
    write("a.h", "int h;\n", 90);
    let manifest = Manifest::parse(MANIFEST).unwrap();
    let req = CBuildRequest {
        root,
        manifest: &manifest,
        target: "x86_64-unknown-linux-gnu",
        out: &tmp.path().join("out/bundle"),
        origin: NativeOrigin::BuiltFromSource,
        velt_h: None,
        compiling: &|| {},
        first_for_target: &|| {},
        needs_redistributable: &|_, _| {},
        stop: &Default::default(),
        kept: None,
    };
    let read = std::cell::Cell::new(0);
    // The files read for the key, which is always the one by their contents.
    let ask = || {
        let found = current_key(&req, &|path| {
            read.set(read.get() + 1);
            std::fs::read(path)
        });
        assert_eq!(found.unwrap(), full_key(&req).unwrap());
        read.take()
    };
    settle();
    assert_eq!(ask(), 2, "the first build");
    assert_eq!(ask(), 0, "nothing changed");
    // Its time set back to what it was, as `cp -p` and an unpacked archive do.
    write("a.c", "int b;\n", 90);
    settle();
    assert_eq!((ask(), ask()), (2, 0), "as long as before");
    write("b.h", "", 60);
    settle();
    assert_eq!((ask(), ask()), (3, 0), "a file more");
    std::fs::remove_file(root.join("native/b.h")).unwrap();
    assert_eq!((ask(), ask()), (2, 0), "and gone again");
    write("a.c", "int c;\n", 0);
    assert_eq!((ask(), ask()), (2, 2), "changed just now");
    settle();
    ask();
    let states = req.out.with_extension("states");
    let text = std::fs::read_to_string(&states).unwrap();
    std::fs::write(&states, &text[..text.len() - 9]).unwrap();
    assert_eq!((ask(), ask()), (2, 0), "a damaged note");
}

/// What makes a bundle stale, and what doesn't; no zig runs for it.
#[test]
fn the_key_covers_what_a_library_is_built_from() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("native/target")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("package.velt"), MANIFEST).unwrap();
    std::fs::write(root.join("native/a.c"), "int a;\n").unwrap();
    std::fs::write(root.join("native/a.inc"), "int b;\n").unwrap();
    let key_of = |text: &str, target: &str| {
        let manifest = Manifest::parse(text).unwrap();
        full_key(&CBuildRequest {
            root,
            manifest: &manifest,
            target,
            out: Path::new("unused"),
            origin: NativeOrigin::BuiltFromSource,
            velt_h: None,
            compiling: &|| {},
            first_for_target: &|| {},
            needs_redistributable: &|_, _| {},
            stop: &Default::default(),
            kept: None,
        })
        .unwrap()
    };
    let linux = "x86_64-unknown-linux-gnu";
    let base = key_of(MANIFEST, linux);
    assert_eq!(base, key_of(MANIFEST, linux));
    assert_ne!(base, key_of(MANIFEST, "aarch64-apple-darwin"));
    let changed = |text: &str| key_of(&MANIFEST.replace("X: \"1\"", text), linux);
    assert_ne!(base, changed("X: \"2\""));
    assert_ne!(base, changed("Y: \"1\""));
    assert_ne!(base, key_of(&MANIFEST.replace("1.0.0", "1.0.1"), linux));
    let with_includes = |dirs: &str| {
        let text = MANIFEST.replace("defines:", &format!("includes: [{dirs}], defines:"));
        key_of(&text, linux)
    };
    let one = with_includes("\"native/inc\"");
    assert_ne!(base, one);
    assert_ne!(one, with_includes("\"native/inc2\""));
    assert_ne!(one, with_includes("\"native/inc\", \"native/x\""));

    // Not built from these.
    std::fs::write(root.join("native/target/a.o"), "built").unwrap();
    std::fs::write(root.join("src/lib.velt"), "changed").unwrap();
    assert_eq!(base, key_of(MANIFEST, linux));

    // Any file under `native/`, which a source can include, by its bytes.
    std::fs::write(root.join("native/a.inc"), "int c;\n").unwrap();
    let included = key_of(MANIFEST, linux);
    assert_ne!(base, included);
    std::fs::write(root.join("native/a.c"), "int z;\n").unwrap();
    let source = key_of(MANIFEST, linux);
    assert_ne!(included, source);
    std::fs::write(root.join("native/new.h"), "").unwrap();
    assert_ne!(source, key_of(MANIFEST, linux));
}

/// The key as it was before `includes` and `platforms`, which a library without them keeps,
/// so the bundles already built and published stay current; all but Windows' have the link's flag since.
fn key_without_platforms(root: &Path, manifest: &Manifest, target: &str) -> String {
    let mut h = Sha256::new();
    let mut add = |bytes: &[u8]| {
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    add(zig::VERSION.as_bytes());
    add(CFLAGS.join(" ").as_bytes());
    if !target.contains("windows") {
        add(STRIP.as_bytes());
    }
    add(target.as_bytes());
    add(manifest.package.name.as_bytes());
    add(manifest.package.version.as_bytes());
    for (lib, config) in manifest.c_source_libraries(target) {
        add(lib.as_bytes());
        config.sources.iter().for_each(|s| add(s.as_bytes()));
        for (name, value) in &config.defines {
            add(name.as_bytes());
            add(value.as_bytes());
        }
    }
    for file in native_files(root).unwrap() {
        add(file.as_bytes());
        add(&std::fs::read(root.join(&file)).unwrap());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A target's key covers what its `platforms` entries add, and only those.
#[test]
fn the_key_covers_the_target_s_platforms() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("native")).unwrap();
    std::fs::write(root.join("package.velt"), MANIFEST).unwrap();
    std::fs::write(root.join("native/a.c"), "int a;\n").unwrap();
    let key_of = |text: &str, target: &str| {
        let manifest = Manifest::parse(text).unwrap();
        let req = CBuildRequest {
            root,
            manifest: &manifest,
            target,
            out: Path::new("unused"),
            origin: NativeOrigin::BuiltFromSource,
            velt_h: None,
            compiling: &|| {},
            first_for_target: &|| {},
            needs_redistributable: &|_, _| {},
            stop: &Default::default(),
            kept: None,
        };
        full_key(&req).unwrap()
    };
    let (linux, windows) = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc");
    let manifest = Manifest::parse(MANIFEST).unwrap();
    for target in [linux, windows] {
        let old = key_without_platforms(root, &manifest, target);
        assert_eq!(key_of(MANIFEST, target), old, "{target}");
    }
    let with = |platforms: &str| {
        MANIFEST.replace(
            "defines:",
            &format!("platforms: {{ {platforms} }}, defines:"),
        )
    };
    // Windows' entry is not Linux's build.
    let win32 = with("win32: { sources: [\"native/w.c\"], links: [\"gdi32\"] }");
    assert_eq!(key_of(&win32, linux), key_of(MANIFEST, linux));
    assert_ne!(key_of(&win32, windows), key_of(MANIFEST, windows));
    let links = with("win32: { links: [\"gdi32\"] }");
    assert_ne!(key_of(&links, windows), key_of(MANIFEST, windows));
    assert_ne!(key_of(&links, windows), key_of(&win32, windows));
    // Each of the Linux entry's lists.
    let base = key_of(MANIFEST, linux);
    for entry in [
        "linux: { sources: [\"native/l.c\"] }",
        "linux: { defines: { L: \"1\" } }",
        "linux: { includes: [\"native/inc\"] }",
        "native: { links: [\"m\"] }",
    ] {
        assert_ne!(key_of(&with(entry), linux), base, "{entry}");
    }
}

/// A compile for a target has the defines and include directories of its `platforms` entries.
#[test]
fn a_compile_has_the_target_s_platform_defines_and_includes() {
    let text = MANIFEST.replace(
        "defines:",
        "platforms: { linux: { defines: { L: \"1\" }, includes: [\"native/x11\"] }, win32: { defines: { W: \"1\" } } }, defines:",
    );
    let manifest = Manifest::parse(&text).unwrap();
    let lib = &manifest.c_libraries.as_ref().unwrap()["tiny"];
    let args = |target: &str| {
        let config = lib.for_target(target);
        compile_args("t", (&config, None), "native/a.c", "/o/0.o", "/o/0.d").join(" ")
    };
    let linux = args("x86_64-unknown-linux-gnu");
    assert!(
        linux.contains("-I. -DX=1 -DL=1 -Inative/x11 -c native/a.c"),
        "{linux}"
    );
    assert!(!linux.contains("-DW=1"), "{linux}");
    let windows = args("x86_64-pc-windows-msvc");
    assert!(windows.contains("-I. -DX=1 -DW=1 -c"), "{windows}");
}

#[test]
fn a_compile_has_fixed_flags_and_a_relative_source() {
    let config = CLibraryConfig {
        defines: vec![("X".into(), "a b".into())],
        ..CLibraryConfig::default()
    };
    let args = compile_args(
        "x86_64-linux-gnu",
        (&config, None),
        "native/a.c",
        "/o/0.o",
        "/o/0.d",
    );
    let all = args.join(" ");
    assert!(
        all.starts_with("cc -target x86_64-linux-gnu -O2 -g0"),
        "{all}"
    );
    assert!(
        all.ends_with("-c native/a.c -o /o/0.o -MD -MT deps -MF /o/0.d"),
        "{all}"
    );
    // One argument, whatever the value holds.
    assert!(args.contains(&"-DX=a b".to_string()), "{args:?}");
    // `includes` after the package root's `-I.`, in order.
    let config = CLibraryConfig {
        includes: vec!["native/g/include".into(), "native/x11".into()],
        ..CLibraryConfig::default()
    };
    let args = compile_args(
        "x86_64-linux-gnu",
        (&config, None),
        "native/a.c",
        "/o/0.o",
        "/o/0.d",
    );
    let all = args.join(" ");
    assert!(
        all.contains("-I. -Inative/g/include -Inative/x11 -c native/a.c"),
        "{all}"
    );
}

#[test]
fn clang_s_dependency_list_gives_the_files_read() {
    assert_eq!(
        dependency_paths("deps: headers.c /p/a\\ b.h \\\n  /p/c\\#d.h \\\r\n C:\\z\\e$$.h\n"),
        ["headers.c", "/p/a b.h", "/p/c#d.h", "C:\\z\\e$.h"]
    );
}

/// A compile may read the package's `native/` and zig's headers, nothing else of the package
/// or the machine.
#[test]
fn a_compile_reads_only_native_and_zig_s_headers() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("p");
    let zig_dir = tmp.path().join("zig");
    for dir in ["native/inc", "inc", "src"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::create_dir_all(zig_dir.join("lib")).unwrap();
    for file in ["native/a.c", "native/inc/a.h", "inc/more.h", "src/x.h"] {
        std::fs::write(root.join(file), "").unwrap();
    }
    std::fs::write(tmp.path().join("outside.h"), "").unwrap();
    std::fs::write(zig_dir.join("lib/string.h"), "").unwrap();
    let zig = zig_dir.join("zig");
    std::fs::write(&zig, "").unwrap();
    let string_h = zig_dir.join("lib/string.h");
    let ok = format!(
        "deps: native/a.c native/inc/a.h ./native/inc/a.h {}\n",
        string_h.display()
    );
    check_reads(
        &root,
        (zig.parent().unwrap(), None, None),
        "native/a.c",
        &ok,
    )
    .unwrap();
    for read in [
        "inc/more.h",
        "native/../inc/more.h",
        "src/x.h",
        "../outside.h",
    ] {
        let e = check_reads(
            &root,
            (zig.parent().unwrap(), None, None),
            "native/a.c",
            &format!("deps: native/a.c {read}\n"),
        )
        .unwrap_err();
        assert!(
            e.contains(&format!("includes `{read}`, which is outside `native/`")),
            "{e}"
        );
    }
    let absolute = tmp.path().join("outside.h");
    let list = format!("deps: native/a.c {}\n", absolute.display());
    assert!(check_reads(
        &root,
        (zig.parent().unwrap(), None, None),
        "native/a.c",
        &list
    )
    .is_err());
    // The macOS SDK's headers, where the library compiles against it.
    let sdk = tmp.path().join("MacOSX.sdk");
    std::fs::create_dir_all(sdk.join("usr/include")).unwrap();
    std::fs::write(sdk.join("usr/include/objc.h"), "").unwrap();
    let list = format!(
        "deps: native/a.c {}\n",
        sdk.join("usr/include/objc.h").display()
    );
    assert!(check_reads(
        &root,
        (zig.parent().unwrap(), None, None),
        "native/a.c",
        &list
    )
    .is_err());
    check_reads(
        &root,
        (zig.parent().unwrap(), Some(&sdk), None),
        "native/a.c",
        &list,
    )
    .unwrap();
}

/// Only an Apple target's library with Objective-C or a framework compiles against the SDK,
/// whose headers come before zig's.
#[test]
fn objective_c_and_frameworks_compile_against_the_macos_sdk() {
    let mac = "aarch64-apple-darwin";
    let with = |sources: &[&str]| CLibraryConfig {
        sources: sources.iter().map(|s| s.to_string()).collect(),
        ..CLibraryConfig::default()
    };
    let framework = ["framework:Cocoa".to_string()];
    assert!(apple_sdk::needed(
        mac,
        &with(&["native/a.c", "native/w.m"]),
        &[]
    ));
    assert!(apple_sdk::needed(mac, &with(&["native/a.c"]), &framework));
    assert!(!apple_sdk::needed(
        mac,
        &with(&["native/a.c"]),
        &["z".into()]
    ));
    let linux = "x86_64-unknown-linux-gnu";
    assert!(!apple_sdk::needed(
        linux,
        &with(&["native/w.m"]),
        &framework
    ));
    let config = with(&["native/w.m"]);
    let args = compile_args(
        "aarch64-macos",
        (&config, Some("/sdk")),
        "native/w.m",
        "/o/0.o",
        "/o/0.d",
    );
    let all = args.join(" ");
    assert!(
        all.contains("-I. -isysroot /sdk -isystem /sdk/usr/include -iframework /sdk/System/Library/Frameworks -c native/w.m"),
        "{all}"
    );
    let tmp = tempfile::tempdir().unwrap();
    let settings = "{\"DisplayName\":\"macOS 27.0\",\"Version\":\"27.0\",\"x\":1}";
    std::fs::write(tmp.path().join("SDKSettings.json"), settings).unwrap();
    assert_eq!(apple_sdk::version(tmp.path()), "27.0");
    // Written as Xcode writes it, with spaces and lines: the same version.
    let pretty = "{\n  \"DisplayName\" : \"macOS 26.1\",\n  \"Version\" : \"26.1\"\n}\n";
    std::fs::write(tmp.path().join("SDKSettings.json"), pretty).unwrap();
    assert_eq!(apple_sdk::version(tmp.path()), "26.1");
    // A version only inside another field's text is not the SDK's.
    let nested = "{\"Note\":\"\\\"Version\\\":\\\"9\\\"\"}";
    std::fs::write(tmp.path().join("SDKSettings.json"), nested).unwrap();
    assert_eq!(apple_sdk::version(tmp.path()), "");
}

/// The toolchain's velt.h is read too (#2187 step 6), and only it from its directory; its
/// content is in the build's key, so a library compiled against another velt.h is rebuilt.
#[test]
fn a_compile_reads_velt_h_and_its_key_covers_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("p");
    std::fs::create_dir_all(root.join("native")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("package.velt"), MANIFEST).unwrap();
    std::fs::write(root.join("native/a.c"), "int a;\n").unwrap();
    let include = tmp.path().join("include");
    std::fs::create_dir_all(&include).unwrap();
    std::fs::write(include.join(VELT_H), "/* 1 */\n").unwrap();
    std::fs::write(include.join("other.h"), "").unwrap();
    // zig in a directory of its own: its headers are the files beside it.
    std::fs::create_dir_all(tmp.path().join("zig")).unwrap();
    let zig = tmp.path().join("zig/zig");
    std::fs::write(&zig, "").unwrap();
    let reads = |file: &str| format!("deps: native/a.c {}\n", include.join(file).display());
    let with = Some(include.as_path());
    check_reads(
        &root,
        (zig.parent().unwrap(), None, with),
        "native/a.c",
        &reads(VELT_H),
    )
    .unwrap();
    assert!(check_reads(
        &root,
        (zig.parent().unwrap(), None, None),
        "native/a.c",
        &reads(VELT_H)
    )
    .is_err());
    assert!(check_reads(
        &root,
        (zig.parent().unwrap(), None, with),
        "native/a.c",
        &reads("other.h")
    )
    .is_err());
    let manifest = Manifest::parse(MANIFEST).unwrap();
    let key_with = |velt_h: Option<&Path>| {
        full_key(&CBuildRequest {
            root: &root,
            manifest: &manifest,
            target: "x86_64-unknown-linux-gnu",
            out: Path::new("unused"),
            origin: NativeOrigin::BuiltFromSource,
            velt_h,
            compiling: &|| {},
            first_for_target: &|| {},
            needs_redistributable: &|_, _| {},
            stop: &Default::default(),
            kept: None,
        })
        .unwrap()
    };
    let first = key_with(Some(&include));
    assert_ne!(first, key_with(None));
    std::fs::write(include.join(VELT_H), "/* 2 */\n").unwrap();
    assert_ne!(first, key_with(Some(&include)));
}

/// Bundles by their key, in memory.
#[derive(Default)]
struct InMemory(std::cell::RefCell<BTreeMap<String, Vec<u8>>>);

impl Kept for InMemory {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(key).cloned()
    }

    fn put(&self, key: &str, packed: &[u8]) {
        self.0.borrow_mut().insert(key.to_string(), packed.to_vec());
    }
}

/// A checkout takes the bundle another one built of the same sources, and only that. One whose sources
/// changed while it was built is of nobody else's, nor is a crate's.
#[test]
fn a_bundle_is_kept_for_the_sources_it_was_built_from() {
    let tmp = tempfile::tempdir().unwrap();
    let target = "x86_64-unknown-linux-gnu";
    let store = InMemory::default();
    let checkout = |name: &str, manifest: &str, source: &str| {
        let root = tmp.path().join(name);
        std::fs::create_dir_all(root.join("native")).unwrap();
        std::fs::write(root.join("package.velt"), manifest).unwrap();
        std::fs::write(root.join("native/a.c"), source).unwrap();
        (root, Manifest::parse(manifest).unwrap())
    };
    let with = |(root, manifest): &(PathBuf, Manifest), f: &dyn Fn(&CBuildRequest, &Path)| {
        let out = root.join("target/bundle");
        let req = CBuildRequest {
            root,
            manifest,
            target,
            out: &out,
            origin: NativeOrigin::BuiltFromSource,
            velt_h: None,
            compiling: &|| {},
            first_for_target: &|| {},
            needs_redistributable: &|_, _| {},
            stop: &Default::default(),
            kept: Some(&store),
        };
        f(&req, &root.join("tmp"));
    };
    // What zig would leave in `dir`.
    let made = |req: &CBuildRequest, dir: &Path| {
        let files = c_library_files("p", "tiny", target);
        for file in [Some(&files.shared), files.static_lib.as_ref()] {
            let file = dir.join(file.unwrap());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "library").unwrap();
        }
        let meta = NativeMeta {
            package: "p".into(),
            version: req.manifest.package.version.clone(),
            target: target.into(),
            abi: 0,
            exports: BTreeMap::new(),
            c: BTreeMap::from([("tiny".to_string(), files)]),
        };
        std::fs::write(dir.join(META_FILE), meta.to_json()).unwrap();
    };
    let first = checkout("first", MANIFEST, "int a;\n");
    with(&first, &|req, dir| {
        let key = full_key(req).unwrap();
        assert!(!kept::take(req, &key, dir), "nothing is kept yet");
        made(req, dir);
        kept::keep(req, &key, dir);
    });
    assert_eq!(store.0.borrow().len(), 1);
    with(&checkout("second", MANIFEST, "int a;\n"), &|req, dir| {
        assert!(kept::take(req, &full_key(req).unwrap(), dir));
        let library = dir.join(c_library_files("p", "tiny", target).shared);
        assert_eq!(std::fs::read(library).unwrap(), b"library");
    });
    // Another text, and a bundle under a key that isn't its own.
    with(&checkout("third", MANIFEST, "int b;\n"), &|req, dir| {
        assert!(!kept::take(req, &full_key(req).unwrap(), dir));
    });
    let newer = MANIFEST.replace("1.0.0", "1.0.1");
    with(&checkout("newer", &newer, "int a;\n"), &|req, dir| {
        let key = store.0.borrow().keys().next().unwrap().clone();
        assert!(!kept::take(req, &key, dir) && !dir.exists());
    });
    // Changed while zig read it.
    with(&checkout("edited", MANIFEST, "int c;\n"), &|req, dir| {
        let key = full_key(req).unwrap();
        made(req, dir);
        std::fs::write(req.root.join("native/a.c"), "int d;\n").unwrap();
        kept::keep(req, &key, dir);
    });
    let of_crate = MANIFEST.replace(
        "sources: [\"native/a.c\"], defines: { X: \"1\" }",
        "crate: \"native/k\", headers: [\"native/k.h\"]",
    );
    // Also where one is there: whether its DLL needs the redistributable is told by the build alone.
    let one = store.0.borrow().values().next().unwrap().clone();
    let crate_checkout = checkout("crate", &of_crate, "int a;\n");
    with(&crate_checkout, &|req, dir| {
        made(req, dir);
        kept::keep(req, "key", dir);
        assert_eq!(store.0.borrow().len(), 1, "one bundle was kept");
        store.put("key", &one);
        assert!(!kept::take(req, "key", &dir.join("other")));
    });
    // The same bundle serves the package without the crate.
    with(&first, &|req, dir| {
        assert!(kept::take(req, "key", &dir.join("other")));
    });
}

#[test]
fn what_steers_zig_is_kept_from_it() {
    let steers = |name: &str| super::tool::steers(name.as_ref());
    for name in [
        "CPATH",
        "Include",
        "CCC_OVERRIDE_OPTIONS",
        "ZIG_LIBC",
        "SDKROOT",
    ] {
        assert!(steers(name), "{name}");
    }
    for name in [
        "PATH",
        "HOME",
        "TMPDIR",
        "SystemRoot",
        "ZIG_LIB_DIR",
        "LIBRARY",
        "CLASS",
    ] {
        assert!(!steers(name), "{name}");
    }
}

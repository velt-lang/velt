//! `native.c` and `allowNative` of package.velt (docs/internals/design/c-ffi.md).

use super::*;

#[test]
fn c_libraries_are_decoded() {
    let m = read(&with(
        "native: { c: { sqlite3: { system: { darwin: \"sqlite3\", linux: \"sqlite3\", win32: \"winsqlite3\" } }, blas: { system: { darwin: \"framework:Accelerate\", default: \"openblas\" } } } }, allowNative: [\"sqlite\"]",
    ));
    assert_eq!(m.allow_native, ["sqlite"]);
    let libraries = m.c_libraries.as_ref().expect("native.c is decoded");
    let sqlite = &libraries["sqlite3"];
    assert_eq!(sqlite.system_for("aarch64-apple-darwin"), Some("sqlite3"));
    assert_eq!(
        sqlite.system_for("x86_64-pc-windows-msvc"),
        Some("winsqlite3")
    );
    assert_eq!(sqlite.system_for("wasm32-wasip1"), None);
    let blas = &libraries["blas"];
    // The first condition the build has, in the order written.
    assert_eq!(
        blas.system_for("aarch64-apple-darwin"),
        Some("framework:Accelerate")
    );
    assert_eq!(
        blas.system_for("x86_64-unknown-linux-gnu"),
        Some("openblas")
    );
    // A package declaring only the C library's functions says so with an empty `c`: it has
    // native code, as one with libraries does, and one without `native` has none.
    let libc_only = read(&with("native: { c: {} }"));
    assert!(libc_only.has_native_code() && !libc_only.has_bundles());
    assert!(!read(&with("define: {}")).has_native_code());
}

#[test]
fn c_library_entries_are_checked() {
    // A system library is a name, never a linker flag.
    for bad in ["-lfoo", "-Wl,-rpath,/x", "a b", "", "framework:", ".hidden"] {
        let src = with(&format!(
            "native: {{ c: {{ x: {{ system: {{ default: {bad:?} }} }} }} }}"
        ));
        let (message, _) = error(&src);
        assert!(
            message.contains("is not a system library"),
            "{bad}: {message}"
        );
    }
    // A framework only under `darwin`, even under a condition macOS also has.
    for condition in ["linux", "win32", "native", "default"] {
        let (message, covered) = error(&with(&format!(
            "native: {{ c: {{ x: {{ system: {{ {condition}: \"framework:Accelerate\" }} }} }} }}"
        )));
        assert!(
            message.contains("only macOS and iOS have frameworks: put it under `darwin` or `ios`"),
            "{condition}: {message}"
        );
        assert_eq!(covered, "\"framework:Accelerate\"");
    }
    let (message, covered) = error(&with("native: { c: { x: { system: { macos: \"x\" } } } }"));
    assert!(
        message.contains("`macos` is not a condition of a native target"),
        "{message}"
    );
    assert_eq!(covered, "macos");
    let (message, _) = error(&with(
        "native: { c: { c: { system: { default: \"c\" } } } }",
    ));
    assert!(
        message.contains("`c` is the platform's C library"),
        "{message}"
    );
    let (message, _) = error(&with("native: { c: { x: { sytem: {} } } }"));
    assert!(message.contains("unknown key `sytem`"), "{message}");
    let (message, _) = error(&with("allowNative: \"sqlite\""));
    assert_eq!(message, "`allowNative` must be an array, not a string");
}

#[test]
fn a_system_library_is_not_a_file() {
    for (file, library) in [
        ("foo.lib", "foo"),
        ("FOO.LIB", "FOO"),
        ("foo.dll", "foo"),
        ("libfoo.lib", "libfoo"),
        ("libfoo.a", "foo"),
        ("foo.a", "foo"),
        ("libfoo.so", "foo"),
        ("libfoo.so.1", "foo"),
        ("libfoo.so.1.2", "foo"),
        ("libfoo.dylib", "foo"),
        ("lib.a", "lib"),
    ] {
        let (message, covered) = error(&with(&format!(
            "native: {{ c: {{ x: {{ system: {{ linux: \"{file}\" }} }} }} }}"
        )));
        let expected = format!("name the library, not its file: `{library}`");
        assert!(message.contains(&expected), "{file}: {message}");
        assert_eq!(covered, format!("\"{file}\""));
    }
    // Under `framework:` too.
    let (message, _) = error(&with(
        "native: { c: { x: { system: { darwin: \"framework:Foo.dylib\" } } } }",
    ));
    assert!(
        message.contains("name the library, not its file"),
        "{message}"
    );
    // Dots that aren't a file's suffix.
    let ok = read(&with(
        "native: { c: { x: { system: { linux: \"python3.11\", darwin: \"foo.so.bar\", win32: \"a.b\" } } } }",
    ));
    assert!(ok.c_libraries.is_some());
}

/// Decoding goes on after an error, so what it keeps must already be checked.
#[test]
fn only_system_names_that_pass_are_kept() {
    let src = with(
        "native: { c: { x: { system: { default: \"-lfoo\", linux: \"framework:X\", macos: \"m\", win32: \"good\" } } } }",
    );
    let mut decoded = None;
    let result = read_data(FILE, &src, &PACKAGE_SHAPE, |r, v| {
        decoded = Some(r.manifest(v));
    });
    assert_eq!(result.err().expect("the manifest has errors").len(), 3);
    let libraries = decoded.unwrap().c_libraries.expect("native.c is decoded");
    assert_eq!(
        libraries["x"].system,
        [("win32".to_string(), "good".to_string())]
    );
}

#[test]
fn c_library_names_have_a_length_limit() {
    let at_limit = "x".repeat(64);
    let over = "x".repeat(65);
    // The key and the system name, the latter with and without `framework:`.
    let ok = read(&with(&format!(
        "native: {{ c: {{ {at_limit}: {{ system: {{ darwin: \"framework:{at_limit}\", default: \"{at_limit}\" }} }} }} }}"
    )));
    assert!(ok.c_libraries.is_some_and(|c| c.contains_key(&at_limit)));
    for src in [
        format!("native: {{ c: {{ {over}: {{}} }} }}"),
        format!("native: {{ c: {{ x: {{ system: {{ default: \"{over}\" }} }} }} }}"),
        format!("native: {{ c: {{ x: {{ system: {{ darwin: \"framework:{over}\" }} }} }} }}"),
    ] {
        let (message, _) = error(&with(&src));
        assert!(message.contains("too long for a library name"), "{message}");
        assert!(message.contains("65 bytes, at most 64"), "{message}");
        // The message doesn't repeat the whole name.
        assert!(!message.contains(&over), "{message}");
    }
    // Cut on a character, whatever the name holds.
    let wide = "\u{ff4d}".repeat(40);
    let (message, _) = error(&with(&format!(
        "native: {{ c: {{ x: {{ system: {{ default: \"{wide}\" }} }} }} }}"
    )));
    assert!(message.contains("too long for a library name"), "{message}");
}

#[test]
fn c_libraries_and_allow_native_are_written_back() {
    let m = read(&with(
        "native: { c: { sqlite3: { system: { linux: \"sqlite3\", default: \"winsqlite3\" } }, \"my-lib\": {} } }, allowNative: [\"sqlite\", \"llama\"]",
    ));
    let text = m.to_velt();
    assert!(
        text.contains("allowNative: [\"sqlite\", \"llama\"]"),
        "{text}"
    );
    assert!(
        text.contains("system: { linux: \"sqlite3\", default: \"winsqlite3\" }"),
        "{text}"
    );
    assert_eq!(read(&text), m, "{text}");
    // Only the C library's: `c: {}` stays, so the package still says it has native code.
    let libc = read(&with("native: { c: {} }"));
    let text = libc.to_velt();
    assert!(text.contains("native: { c: {} }"), "{text}");
    assert_eq!(read(&text), libc);
    assert_eq!(libc.to_json()["native"]["c"], serde_json::json!({}));
}

#[test]
fn headers_and_unchecked_are_read_checked_and_written_back() {
    let m = read(&with(
        "native: { c: { sqlite3: { system: { default: \"sqlite3\" }, headers: [\"native/sqlite3.h\"] }, sdk: { system: { default: \"sdk\" }, unchecked: true }, c: { headers: [\"<string.h>\", \"<sys/stat.h>\"] } } }",
    ));
    let libraries = m.c_libraries.as_ref().unwrap();
    assert_eq!(libraries["sqlite3"].headers, ["native/sqlite3.h"]);
    assert!(!libraries["sqlite3"].unchecked);
    assert!(libraries["sdk"].unchecked && libraries["sdk"].headers.is_empty());
    // The platform's C library lists only headers.
    assert_eq!(libraries["c"].headers, ["<string.h>", "<sys/stat.h>"]);
    assert!(libraries["c"].system.is_empty());
    let text = m.to_velt();
    assert!(text.contains("headers: [\"native/sqlite3.h\"]"), "{text}");
    assert!(text.contains("unchecked: true"), "{text}");
    assert_eq!(read(&text), m, "{text}");
    let json = m.to_json();
    assert_eq!(json["native"]["c"]["c"]["headers"][1], "<sys/stat.h>");
    assert_eq!(json["native"]["c"]["sdk"]["unchecked"], true);
    assert_eq!(json["native"]["c"]["sdk"]["system"]["default"], "sdk");
    assert!(json["native"]["c"]["c"].get("system").is_none(), "{json}");
    // A header is in the package or a C library's, never elsewhere.
    for bad in [
        "/usr/include/x.h",
        "../x.h",
        "a/../../x.h",
        "C:\\x.h",
        "<>",
        "<../x.h>",
        "</usr/include/x.h>",
        "<a//b.h>",
        "<a/>",
        "",
        // Written into a `#include` or read as a flag.
        "./x.h",
        "native/./x.h",
        "<./x.h>",
        "-Dx",
        "native/-Dx",
        "<-Dx>",
        "native/x\n.h",
        "<x\n.h>",
        "native/x y.h",
        "native/x\".h",
        "<x",
    ] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ headers: [{bad:?}] }} }} }}"
        )));
        assert!(message.contains("is not a header"), "{bad}: {message}");
    }
    let (message, _) = error(&with("native: { c: { x: { unchecked: \"yes\" } } }"));
    assert_eq!(message, "`unchecked` must be a boolean, not a string");
    // The two contradict each other, in either order; `unchecked: false` says nothing.
    for both in [
        "headers: [\"<a.h>\"], unchecked: true",
        "unchecked: true, headers: [\"<a.h>\"]",
    ] {
        let (message, _) = error(&with(&format!("native: {{ c: {{ x: {{ {both} }} }} }}")));
        assert!(
            message.contains("lists `headers` and says `unchecked`"),
            "{message}"
        );
    }
    read(&with(
        "native: { c: { x: { headers: [\"<a.h>\"], unchecked: false } } }",
    ));
}

#[test]
fn prebuilt_says_where_the_release_has_the_libraries() {
    let native = |fields: &str| {
        with(&format!(
            "native: {{ {fields}c: {{ x: {{ sources: [\"native/x.c\"], unchecked: true }} }} }}"
        ))
    };
    let targets = "targets: [\"aarch64-apple-darwin\"], ";
    let at = |url: &str| native(&format!("{targets}prebuilt: {{ url: \"{url}\" }}, "));
    let url = "https://example.com/v{version}/x-{triple}.bundle";
    let m = read(&at(url));
    assert_eq!(m.c_prebuilt.as_deref(), Some(url));
    assert_eq!(
        Manifest::parse(&m.to_velt()).unwrap().c_prebuilt,
        m.c_prebuilt
    );
    assert_eq!(m.to_json()["native"]["prebuilt"]["url"], url);
    for (url, why) in [
        ("https://example.com/{triple}", "must have `{version}` once"),
        (
            "https://example.com/{version}/{triple}/{triple}",
            "must have `{triple}` once",
        ),
        ("https://example.com/{triple}/{version}", "in its file name"),
        (
            "https://example.com/{version}/{name}-{triple}",
            "a placeholder",
        ),
        (
            "https://example.com/{version}/{triple}?a",
            "a query or a fragment",
        ),
        ("http://example.com/{version}/{triple}", "plain http://"),
    ] {
        let (message, covered) = error(&at(url));
        assert!(message.contains(why), "{url}: {message}");
        assert!(covered.contains(url), "{covered}");
    }
    let (message, _) = error(&native(&format!("prebuilt: {{ url: \"{url}\" }}, ")));
    assert!(message.contains("`prebuilt` needs `targets`"), "{message}");
    // What a newer velt may have published is a mistake only in one's own package.
    let newer = at(url)
        .replace("url:", "sums: \"x\", url:")
        .replace("aarch64-apple-darwin", "x86_64-unknown-linux-musl");
    assert!(Manifest::parse(&newer).is_err());
    let installed = Manifest::parse_installed(&newer).unwrap();
    assert_eq!(installed.c_prebuilt.as_deref(), Some(url));
    assert_eq!(installed.c_targets, ["x86_64-unknown-linux-musl"]);
    for bad in ["a-b", "a-b-c-d-e", "A-b-c", "a-../b-c", "a-.b-c", "a--c"] {
        let text = newer.replace("x86_64-unknown-linux-musl", bad);
        assert!(Manifest::parse_installed(&text).is_err(), "{bad}");
    }
    let (message, _) = error(&native(&format!("{targets}prebuilt: {{}}, ")));
    assert!(message.contains("`prebuilt` needs `url`"), "{message}");
}

#[test]
fn c_sources_are_decoded() {
    let m = read(&with(
        "native: { targets: [\"aarch64-apple-darwin\"], c: { tiny: { sources: [\"native/a.c\", \"native/sub/b.c\"], headers: [\"native/a.h\", \"<stddef.h>\"], defines: { TINY_X: \"2\", _Y: \"\" } } } }",
    ));
    // `targets` with `sources` is what they publish.
    assert!(m.has_bundles() && m.has_native_code());
    assert_eq!(m.c_targets, ["aarch64-apple-darwin"]);
    let lib = &m.c_libraries.as_ref().unwrap()["tiny"];
    assert_eq!(lib.sources, ["native/a.c", "native/sub/b.c"]);
    assert_eq!(
        lib.defines,
        [
            ("TINY_X".to_string(), "2".to_string()),
            ("_Y".to_string(), String::new())
        ]
    );
    let again = Manifest::parse(&m.to_velt()).unwrap();
    assert_eq!(again.c_libraries, m.c_libraries);
    assert_eq!(again.c_targets, m.c_targets);
    assert_eq!(m.to_json()["native"]["c"]["tiny"]["defines"]["TINY_X"], "2");
    assert_eq!(m.to_json()["native"]["targets"][0], "aarch64-apple-darwin");
    // No sources: nothing to publish.
    assert!(!read(&with("native: { c: { x: { unchecked: true } } }")).has_bundles());
}

#[test]
fn c_sources_that_are_not_are_errors() {
    for bad in [
        "a.c",
        "/native/a.c",
        "src/a.c",
        "native/../a.c",
        "native/./a.c",
        "native//a.c",
        "native\\a.c",
        "C:/native/a.c",
        "native/",
    ] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ sources: [{bad:?}] }} }} }}"
        )));
        assert!(
            message.contains("is not a source of the package"),
            "{bad}: {message}"
        );
    }
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.cc\"] } } }",
    ));
    assert_eq!(
        message,
        "`native/a.cc` is not a C file: `sources` builds `.c` files for now (and `.m` under `platforms.darwin`)"
    );
    let (message, _) = error(&with("native: { c: { x: { sources: [] } } }"));
    assert_eq!(message, "`sources` is empty; remove the field instead");
    let (message, _) = error(&with("native: { c: { x: { sources: \"native/a.c\" } } }"));
    assert_eq!(message, "`sources` must be an array, not a string");
    let (message, _) = error(&with("native: { c: { c: { sources: [\"native/a.c\"] } } }"));
    assert!(message.contains("it has no `sources`"), "{message}");
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], system: { default: \"x\" } } } }",
    ));
    assert!(
        message.contains("lists `sources` and `system`"),
        "{message}"
    );
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], headers: [\"include/a.h\"] } } }",
    ));
    assert!(message.contains("is not under `native/`"), "{message}");
    let (message, _) = error(&with("native: { c: { x: { defines: { A: \"1\" } } } }"));
    assert!(
        message.contains("has `defines` but no `sources`"),
        "{message}"
    );
    for bad in ["1A", "A B", "A=1", "-DA"] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ sources: [\"native/a.c\"], defines: {{ {bad:?}: \"1\" }} }} }} }}"
        )));
        assert!(
            message.contains("is not a C macro name"),
            "{bad}: {message}"
        );
    }
    // Under `native/` whichever field comes first, and an unknown key is only that: not called a
    // crate's. `fetch` (#2367) is a key to come.
    let (message, _) = error(&with(
        "native: { c: { x: { headers: [\"<a.h>\"], sources: [\"src/a.c\"] } } }",
    ));
    assert!(
        message.contains("is not a source of the package"),
        "{message}"
    );
    let (message, _) = error(&with(
        "native: { c: { x: { fetch: {}, sources: [\"native/a.c\"] } } }",
    ));
    assert!(!message.contains("Rust crate"), "{message}");
    // A crate's keys are refused, in any order.
    for crate_key in ["path: \"rust\"", "wasm: false"] {
        let (message, _) = error(&with(&format!(
            "native: {{ {crate_key}, c: {{ x: {{ sources: [\"native/a.c\"] }} }} }}"
        )));
        assert!(
            message.contains("is gone: a Rust crate is a C library"),
            "{message}"
        );
    }
    let m = "export const pkg: Package = { name: \"@s/p\", version: \"1.0.0\", native: { c: { x: { sources: [\"native/a.c\"] } } } };";
    let (message, _) = error(&format!(
        "import type {{ Package }} from \"velt/package\";\n{m}"
    ));
    assert!(message.contains("scoped name"), "{message}");
}

/// A Rust crate under `native/` is a library the package builds, as C `sources` are.
#[test]
fn c_crates_are_decoded() {
    let m = read(&with(
        "native: { targets: [\"x86_64-unknown-linux-gnu\"], c: { md: { crate: \"native/md/\", headers: [\"native/md/md.h\"] }, root: { crate: \"native\", unchecked: true } } }",
    ));
    assert!(m.has_bundles() && m.has_c_sources());
    let libs = m.c_libraries.as_ref().unwrap();
    // The trailing `/` is dropped.
    assert_eq!(libs["md"].crate_dir.as_deref(), Some("native/md"));
    assert_eq!(libs["root"].crate_dir.as_deref(), Some("native"));
    assert!(libs["md"].is_built() && libs["md"].sources.is_empty());
    assert_eq!(m.c_source_libraries("x86_64-unknown-linux-gnu").count(), 2);
    let again = Manifest::parse(&m.to_velt()).unwrap();
    assert_eq!(again.c_libraries, m.c_libraries);
    assert_eq!(m.to_json()["native"]["c"]["md"]["crate"], "native/md");
}

#[test]
fn c_crates_that_are_not_are_errors() {
    for bad in [
        "md",
        "/native/md",
        "src/md",
        "native/../md",
        "native/./md",
        "native//md",
        "native\\md",
        "C:/native/md",
        "nativex",
        "",
    ] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ crate: {bad:?} }} }} }}"
        )));
        assert!(
            message.contains("is not a crate of the package"),
            "{bad}: {message}"
        );
    }
    let (message, _) = error(&with("native: { c: { x: { crate: [\"native/md\"] } } }"));
    assert!(message.contains("must be a string"), "{message}");
    let (message, _) = error(&with("native: { c: { c: { crate: \"native/md\" } } }"));
    assert!(message.contains("it has no `crate`"), "{message}");
    for other in ["sources: [\"native/a.c\"]", "system: { default: \"x\" }"] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ crate: \"native/md\", {other} }} }} }}"
        )));
        assert!(
            message.contains("a library comes from one of them"),
            "{message}"
        );
        assert!(message.contains("`crate`"), "{message}");
    }
    let (message, _) = error(&with(
        "native: { c: { x: { crate: \"native/md\", headers: [\"include/md.h\"] } } }",
    ));
    assert!(message.contains("is not under `native/`"), "{message}");
    let (message, _) = error(&with(
        "native: { c: { x: { crate: \"native/md\", defines: { A: \"1\" } } } }",
    ));
    assert!(
        message.contains("has `defines` but no `sources`"),
        "{message}"
    );
    // `platforms` add to C sources; a crate's library has none.
    let (message, _) = error(&with(
        "native: { c: { x: { crate: \"native/md\", platforms: { linux: { links: [\"X11\"] } } } } }",
    ));
    assert!(
        message.contains("has `platforms` but no `sources`"),
        "{message}"
    );
    let (message, _) = error(&with(
        "native: { targets: [\"x86_64-unknown-linux-gnu\"], c: { x: { unchecked: true } } }",
    ));
    assert!(
        message.contains("no library here has `sources` or `crate`"),
        "{message}"
    );
}

#[test]
fn c_includes_are_decoded_and_written_back() {
    let m = read(&with(
        "native: { c: { g: { sources: [\"native/g/src/a.c\"], includes: [\"native/g/include\", \"native/x11\"] } } }",
    ));
    let lib = &m.c_libraries.as_ref().unwrap()["g"];
    assert_eq!(lib.includes, ["native/g/include", "native/x11"]);
    let again = Manifest::parse(&m.to_velt()).unwrap();
    assert_eq!(again.c_libraries, m.c_libraries);
    assert_eq!(m.to_json()["native"]["c"]["g"]["includes"][1], "native/x11");
    // With headers alone, for the header check.
    let m = read(&with(
        "native: { c: { h: { headers: [\"native/h.h\"], includes: [\"native/inc\"] } } }",
    ));
    assert_eq!(
        m.c_libraries.as_ref().unwrap()["h"].includes,
        ["native/inc"]
    );
}

#[test]
fn c_includes_outside_native_are_errors() {
    for bad in [
        "native",
        "include",
        "/native/inc",
        "native/../inc",
        "native/./inc",
        "native//inc",
        "native/inc/",
        "native\\inc",
        "C:/native/inc",
    ] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ sources: [\"native/a.c\"], includes: [{bad:?}] }} }} }}"
        )));
        assert!(
            message.contains("is not an include directory of the package"),
            "{bad}: {message}"
        );
    }
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], includes: \"native/inc\" } } }",
    ));
    assert_eq!(message, "`includes` must be an array, not a string");
    let (message, _) = error(&with(
        "native: { c: { x: { system: { default: \"x\" }, includes: [\"native/inc\"] } } }",
    ));
    assert!(
        message.contains("has `includes` but no `sources` or `headers`"),
        "{message}"
    );
}

//! `platforms` of a C library built from `sources` (docs/internals/design/c-ffi.md).

use super::*;

/// GLFW's layout: shared files, and each window system's under its condition.
const GLFW: &str = "native: { c: { gui: { sources: [\"native/glfw/init.c\"], includes: [\"native/glfw/include\"], defines: { BASE: \"1\" }, platforms: { darwin: { sources: [\"native/glfw/cocoa_init.m\"], defines: { _GLFW_COCOA: \"1\" }, links: [\"framework:Cocoa\", \"framework:IOKit\"] }, linux: { sources: [\"native/glfw/x11_init.c\"], defines: { _GLFW_X11: \"1\" }, includes: [\"native/x11\"], links: [\"X11\"] }, win32: { sources: [\"native/glfw/win32_init.c\"], defines: { _GLFW_WIN32: \"1\" }, links: [\"gdi32\", \"user32\"] }, native: { defines: { ANY: \"1\" }, links: [\"X11\", \"m\"] } } } } }";

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn define(name: &str) -> (String, String) {
    (name.to_string(), "1".to_string())
}

#[test]
fn c_platforms_are_decoded_and_written_back() {
    let m = read(&with(GLFW));
    let lib = &m.c_libraries.as_ref().unwrap()["gui"];
    let conditions: Vec<&str> = lib.platforms.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(conditions, ["darwin", "linux", "win32", "native"]);
    let darwin = &lib.platforms[0].1;
    assert_eq!(darwin.sources, ["native/glfw/cocoa_init.m"]);
    assert_eq!(darwin.links, ["framework:Cocoa", "framework:IOKit"]);
    assert_eq!(lib.platforms[1].1.includes, ["native/x11"]);
    let text = m.to_velt();
    assert!(text.contains("platforms: {"), "{text}");
    assert_eq!(read(&text), m, "{text}");
    let json = m.to_json();
    let platforms = &json["native"]["c"]["gui"]["platforms"];
    assert_eq!(
        platforms["darwin"]["sources"][0],
        "native/glfw/cocoa_init.m"
    );
    assert_eq!(platforms["win32"]["links"][1], "user32");
    assert_eq!(platforms["linux"]["defines"]["_GLFW_X11"], "1");
    assert_eq!(platforms["linux"]["includes"][0], "native/x11");
    assert!(platforms["native"].get("sources").is_none(), "{json}");
    // A library without them writes none.
    let plain = read(&with("native: { c: { x: { sources: [\"native/a.c\"] } } }"));
    assert!(!plain.to_velt().contains("platforms"));
    assert!(plain.to_json()["native"]["c"]["x"]
        .get("platforms")
        .is_none());
}

/// Every entry whose condition the target has, in the order written, after the library's own.
#[test]
fn a_target_takes_every_platform_entry_it_has_the_condition_of() {
    let m = read(&with(GLFW));
    let lib = &m.c_libraries.as_ref().unwrap()["gui"];
    let linux = lib.for_target("x86_64-unknown-linux-gnu");
    assert!(linux.platforms.is_empty());
    assert_eq!(
        linux.sources,
        strings(&["native/glfw/init.c", "native/glfw/x11_init.c"])
    );
    assert_eq!(
        linux.defines,
        [define("BASE"), define("_GLFW_X11"), define("ANY")]
    );
    assert_eq!(
        linux.includes,
        strings(&["native/glfw/include", "native/x11"])
    );
    // `X11` once, though two entries name it.
    assert_eq!(
        lib.links_for("x86_64-unknown-linux-gnu"),
        strings(&["X11", "m"])
    );
    let mac = lib.for_target("aarch64-apple-darwin");
    assert_eq!(
        mac.sources,
        strings(&["native/glfw/init.c", "native/glfw/cocoa_init.m"])
    );
    assert_eq!(
        mac.defines,
        [define("BASE"), define("_GLFW_COCOA"), define("ANY")]
    );
    assert_eq!(mac.includes, strings(&["native/glfw/include"]));
    assert_eq!(
        lib.links_for("aarch64-apple-darwin"),
        strings(&["framework:Cocoa", "framework:IOKit", "X11", "m"])
    );
    let windows = lib.for_target("x86_64-pc-windows-msvc");
    assert_eq!(
        windows.sources,
        strings(&["native/glfw/init.c", "native/glfw/win32_init.c"])
    );
    assert_eq!(
        windows.defines,
        [define("BASE"), define("_GLFW_WIN32"), define("ANY")]
    );
    assert_eq!(
        lib.links_for("x86_64-pc-windows-msvc"),
        strings(&["gdi32", "user32", "X11", "m"])
    );
    // A WebAssembly build has none of them.
    let wasm = lib.for_target("wasm32-wasip1");
    assert_eq!(wasm.sources, strings(&["native/glfw/init.c"]));
    assert!(lib.links_for("wasm32-wasip1").is_empty());
    // `default` applies everywhere, after the entries written before it.
    let m = read(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], platforms: { default: { sources: [\"native/d.c\"] }, linux: { sources: [\"native/l.c\"] } } } } }",
    ));
    let x = &m.c_libraries.as_ref().unwrap()["x"];
    assert_eq!(
        x.for_target("x86_64-unknown-linux-gnu").sources,
        strings(&["native/a.c", "native/d.c", "native/l.c"])
    );
    // Without `platforms`, the library as it is.
    let plain = read(&with("native: { c: { x: { sources: [\"native/a.c\"] } } }"));
    let x = &plain.c_libraries.as_ref().unwrap()["x"];
    assert_eq!(&x.for_target("x86_64-unknown-linux-gnu"), x);
}

/// A manifest with library `x` built from `native/a.c` and `platforms: { <platforms> }`.
/// A library that says what it does on iOS isn't given its macOS sources there; one that doesn't is
/// built as on macOS, and so for Android and Linux.
#[test]
fn a_system_s_own_entry_stands_for_its_relative_s() {
    let sources = |platforms: &str, target: &str| {
        let m = read(&with(&format!(
            "native: {{ c: {{ x: {{ sources: [\"native/a.c\"], platforms: {{ {platforms} }} }} }} }}"
        )));
        let lib = &m.c_libraries.as_ref().unwrap()["x"];
        (lib.for_target(target).sources, lib.links_for(target))
    };
    let mac = "darwin: { sources: [\"native/mac.m\"], links: [\"framework:Cocoa\"] }";
    let ios = "ios: { sources: [\"native/ios.m\"], links: [\"framework:UIKit\"] }";
    let both = format!("{mac}, {ios}, native: {{ links: [\"z\"] }}");
    let simulator = "aarch64-apple-ios-sim";
    assert_eq!(
        sources(&both, simulator),
        (
            strings(&["native/a.c", "native/ios.m"]),
            strings(&["framework:UIKit", "z"])
        )
    );
    assert_eq!(
        sources(&both, "aarch64-apple-darwin"),
        (
            strings(&["native/a.c", "native/mac.m"]),
            strings(&["framework:Cocoa", "z"])
        )
    );
    assert_eq!(
        sources(mac, simulator).0,
        strings(&["native/a.c", "native/mac.m"])
    );
    let linux = "linux: { sources: [\"native/l.c\"] }, android: { sources: [\"native/n.c\"] }";
    assert_eq!(
        sources(linux, "aarch64-linux-android").0,
        strings(&["native/a.c", "native/n.c"])
    );
    assert_eq!(
        sources(linux, "x86_64-unknown-linux-gnu").0,
        strings(&["native/a.c", "native/l.c"])
    );
}

fn platforms(platforms: &str) -> String {
    with(&format!(
        "native: {{ c: {{ x: {{ sources: [\"native/a.c\"], platforms: {{ {platforms} }} }} }} }}"
    ))
}

#[test]
fn c_platforms_that_are_not_are_errors() {
    let (message, covered) = error(&platforms("macos: { sources: [\"native/b.c\"] }"));
    assert!(
        message.contains("`macos` is not a condition of a native target"),
        "{message}"
    );
    assert_eq!(covered, "macos");
    // Objective-C only under `darwin` and `ios`, never in the library's own `sources`.
    for condition in ["linux", "win32", "native", "default"] {
        let (message, covered) = error(&platforms(&format!(
            "{condition}: {{ sources: [\"native/b.m\"] }}"
        )));
        assert!(
            message.contains(&format!(
                "`native/b.m` under `{condition}`: only macOS and iOS compile an Objective-C file"
            )),
            "{message}"
        );
        assert_eq!(covered, "\"native/b.m\"");
    }
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.c\", \"native/b.m\"] } } }",
    ));
    assert!(
        message.contains("`native/b.m` is an Objective-C file, which only macOS and iOS compile"),
        "{message}"
    );
    let (message, _) = error(&platforms("darwin: { sources: [\"native/b.cpp\"] }"));
    assert!(message.contains("is not a C file"), "{message}");
    // A platform's sources are the package's too.
    let (message, _) = error(&platforms("darwin: { sources: [\"src/b.m\"] }"));
    assert!(
        message.contains("`src/b.m` is not a source of the package"),
        "{message}"
    );
    let (message, _) = error(&platforms("linux: { includes: [\"/usr/include\"] }"));
    assert!(message.contains("is not an include directory"), "{message}");
    let (message, _) = error(&platforms("linux: { defines: { \"a-b\": \"1\" } }"));
    assert!(message.contains("is not a C macro name"), "{message}");
    // A framework only under `darwin` and `ios`; a link is a library's name, never a flag or a file.
    for condition in ["linux", "win32", "native", "default"] {
        let (message, covered) = error(&platforms(&format!(
            "{condition}: {{ links: [\"framework:Cocoa\"] }}"
        )));
        assert!(
            message.contains("only macOS and iOS have frameworks: put it under `darwin` or `ios`"),
            "{condition}: {message}"
        );
        assert_eq!(covered, "\"framework:Cocoa\"");
    }
    for bad in ["-lX11", "-Wl,-rpath,/x", "a b", "", "framework:"] {
        let (message, _) = error(&platforms(&format!("linux: {{ links: [{bad:?}] }}")));
        assert!(
            message.contains("is not a system library"),
            "{bad}: {message}"
        );
    }
    let (message, _) = error(&platforms("win32: { links: [\"gdi32.lib\"] }"));
    assert!(message.contains("is a library's file"), "{message}");
    // Without `sources`, its own or under a condition, there is nothing that needs them.
    for lib in [
        "{ headers: [\"native/x.h\"], platforms: { linux: { defines: { A: \"1\" } } } }",
        "{ system: { default: \"x\" }, platforms: { linux: { links: [\"m\"] } } }",
    ] {
        let (message, _) = error(&with(&format!("native: {{ c: {{ x: {lib} }} }}")));
        assert!(
            message.contains("C library `x` has `platforms` but no `sources`"),
            "{message}"
        );
    }
}

/// A library's C files may all be under `platforms`: it is built for the targets these name.
#[test]
fn a_library_may_have_its_sources_under_platforms_alone() {
    let x = "headers: [\"native/x.h\"], defines: { A: \"1\" }, platforms: { darwin: { sources: [\"native/x.m\"] }, linux: { links: [\"m\"] } }";
    let m = read(&with(&format!("native: {{ c: {{ x: {{ {x} }} }} }}")));
    let lib = &m.c_libraries.as_ref().unwrap()["x"];
    assert!(lib.is_built() && m.has_bundles());
    let (mac, linux) = ("aarch64-apple-darwin", "x86_64-unknown-linux-gnu");
    assert!(lib.is_built_for(mac) && !lib.is_built_for(linux));
    assert_eq!(m.c_source_libraries(mac).count(), 1);
    assert_eq!(m.c_source_libraries(linux).count(), 0);
    assert_eq!(lib.for_target(mac).sources, ["native/x.m"]);
    // It comes from one place all the same.
    for (more, says) in [
        ("crate: \"native/md\"", "lists `sources` and `crate`"),
        ("system: { default: \"x\" }", "lists `sources` and `system`"),
    ] {
        let (message, _) = error(&with(&format!(
            "native: {{ c: {{ x: {{ {more}, {x} }} }} }}"
        )));
        assert!(message.contains(says), "{message}");
    }
}

#[test]
fn c_platforms_of_the_wrong_type_are_errors() {
    let (message, _) = error(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], platforms: [\"linux\"] } } }",
    ));
    assert_eq!(message, "`platforms` must be an object, not an array");
    let (message, _) = error(&platforms("linux: \"native/b.c\""));
    assert_eq!(
        message,
        "a `platforms` entry must be an object, not a string"
    );
    let (message, _) = error(&platforms("linux: { sources: \"native/b.c\" }"));
    assert_eq!(message, "`sources` must be an array, not a string");
    let (message, _) = error(&platforms("linux: { links: \"X11\" }"));
    assert_eq!(message, "`links` must be an array, not a string");
    let (message, _) = error(&platforms("linux: { links: [1] }"));
    assert!(message.contains("a system library"), "{message}");
    let (message, _) = error(&platforms("linux: { defines: [\"A\"] }"));
    assert_eq!(message, "`defines` must be an object, not an array");
    let (message, _) = error(&platforms("linux: { source: [\"native/b.c\"] }"));
    assert!(message.contains("unknown key `source`"), "{message}");
}

/// A source listed again, in `sources` and an entry or in two entries a target has, is compiled
/// once, where it first appears: twice would link its symbols twice.
#[test]
fn a_source_listed_again_is_compiled_once() {
    let m = read(&with(
        "native: { c: { x: { sources: [\"native/a.c\"], platforms: { native: { sources: [\"native/b.c\", \"native/a.c\"] }, linux: { sources: [\"native/b.c\", \"native/c.c\"] } } } } }",
    ));
    let lib = &m.c_libraries.as_ref().unwrap()["x"];
    let linux = lib.for_target("x86_64-unknown-linux-gnu");
    assert_eq!(
        linux.sources,
        strings(&["native/a.c", "native/b.c", "native/c.c"])
    );
}

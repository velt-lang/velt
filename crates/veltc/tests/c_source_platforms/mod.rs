//! What a C library's `platforms` add on their targets: sources, defines, and the system libraries
//! (`links`) its C code calls, which the program finds in debug and release builds.

use super::*;

/// `platforms.linux` adds a source and a define on Linux, the build and the header check alike:
/// `tiny_platform` is only in that source and declared only under the define, and `TINY_PLATFORM`
/// is the define's value in the header. Under `win32` instead, this Linux build has neither.
#[cfg(target_os = "linux")]
#[test]
fn platforms_add_sources_and_defines_on_their_targets() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!("{HEADER}#ifdef TINY_OS\nint tiny_platform(void);\n#define TINY_PLATFORM TINY_OS\n#else\n#define TINY_PLATFORM 0\n#endif\n"),
    )
    .unwrap();
    std::fs::write(
        tiny.join("native/linux.c"),
        "#include \"tiny.h\"\n\nint tiny_platform(void) { return TINY_OS + 1; }\n",
    )
    .unwrap();
    let lib = format!("{LIB}\ndeclare c(\"tiny\") function tiny_platform(): i32;\ndeclare c const TINY_PLATFORM: i32;\n\nexport function platform(): i32 {{\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe {{ tiny_platform() }};\n}}\n\nexport function platformConstant(): i32 {{\n  return TINY_PLATFORM;\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { platform, platformConstant } from \"tiny\";\n\nfunction main() {\n  console.log(platform());\n  console.log(platformConstant());\n}\n",
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let linux = manifest.replace(
        "defines: {",
        "platforms: { linux: { sources: [\"native/linux.c\"], defines: { TINY_OS: \"1000\" } } }, defines: {",
    );
    assert_ne!(manifest, linux);
    std::fs::write(tiny.join("package.velt"), &linux).unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "1001\n1000\n");
    std::fs::write(
        tiny.join("package.velt"),
        linux.replace("linux: {", "win32: {"),
    )
    .unwrap();
    let o = velt(&app, &home, &[], &["run"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("tiny_platform"), "{}", text(&o));
}

/// A library whose C files are all under `platforms` is built where they are, and where there are none
/// the check says so, for a target it is given too: the linker said "undefined symbol" before.
#[cfg(target_os = "linux")]
#[test]
fn a_target_a_library_has_no_c_for_is_an_error_of_the_check() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let manifest = dir.path().join("tiny/package.velt");
    let common = std::fs::read_to_string(&manifest).unwrap();
    let linux = common.replace(
        "sources: [\"native/tiny.c\"]",
        "platforms: { linux: { sources: [\"native/tiny.c\"] } }",
    );
    assert_ne!(common, linux);
    std::fs::write(&manifest, &linux).unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "42\n4\n9\n");
    assert_eq!(run_host(&app, &home, &[], true), "42\n4\n9\n");
    let says = |o: &Output, target: &str, has: &str| {
        let said = text(o);
        assert!(!o.status.success(), "{said}");
        let want = format!("package `tiny` has no C for target `{target}`: its C library `tiny` has `sources` for `{has}` only");
        assert_eq!(said.matches(&want).count(), 1, "{said}");
        assert!(!said.contains("undefined"), "{said}");
    };
    let windows = "x86_64-pc-windows-msvc";
    for command in ["check", "build"] {
        let o = velt(&app, &home, &[], &[command, "--target", windows]);
        says(&o, windows, "linux");
    }
    std::fs::write(&manifest, linux.replace("linux: {", "win32: {")).unwrap();
    for command in ["check", "run"] {
        let o = velt(&app, &home, &[], &[command]);
        says(&o, &velt_codegen_cl::host_triple(), "win32");
    }
    let o = velt(&dir.path().join("tiny"), &home, &[], &["native", "build"]);
    assert!(
        text(&o).contains("package `tiny` has no C for"),
        "{}",
        text(&o)
    );
}

/// A library with common sources and a target's own: what the linker misses on another target is
/// followed by whose `platforms` have nothing for it.
#[cfg(target_os = "linux")]
#[test]
fn what_the_linker_misses_names_the_package_without_c_for_the_target() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let windows = manifest.replace(
        "defines: {",
        "platforms: { win32: { sources: [\"native/more.c\"] } }, defines: {",
    );
    assert_ne!(manifest, windows);
    std::fs::write(tiny.join("package.velt"), windows).unwrap();
    let header = format!("{HEADER}int tiny_more(void);\n");
    std::fs::write(tiny.join("native/tiny.h"), header).unwrap();
    let more = "#include \"tiny.h\"\nint tiny_more(void) { return 7; }\n";
    std::fs::write(tiny.join("native/more.c"), more).unwrap();
    let lib = format!("{LIB}\ndeclare c(\"tiny\") function tiny_more(): i32;\n\nexport function more(): i32 {{\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe {{ tiny_more() }};\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    let main = "import { more } from \"tiny\";\n\nconsole.log(more());\n";
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    for how in [&["build"][..], &["build", "--release"]] {
        let said = text(&velt(&app, &home, &[], how));
        assert!(said.contains("tiny_more"), "{said}");
        assert!(
            said.contains(
                "C library `tiny` of package `tiny` has `platforms` for `win32` and none for"
            ),
            "{said}"
        );
    }
}

/// Linux: the system library a package's C source calls (`links`) reaches the program in a debug
/// build too, where only the package's shared library calls it: `velt run` ended with "undefined
/// symbol" (#5712). A library made here, as no machine is sure to have another one's linker name.
#[cfg(target_os = "linux")]
#[test]
fn linux_links_of_a_source_reach_debug_and_release_programs() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    let libs = dir.path().join("libs");
    std::fs::create_dir_all(&libs).unwrap();
    std::fs::write(
        libs.join("s.c"),
        "int velt_test_system(void) { return 41; }\n",
    )
    .unwrap();
    let cc = std::process::Command::new("cc")
        .args(["-shared", "-fPIC", "-o", "libvelttestsystem.so", "s.c"])
        .arg("-Wl,-soname,libvelttestsystem.so")
        .current_dir(&libs)
        .output()
        .unwrap();
    assert!(cc.status.success(), "{}", text(&cc));
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!("{HEADER}int tiny_system(void);\n"),
    )
    .unwrap();
    std::fs::write(
        tiny.join("native/system.c"),
        "#include \"tiny.h\"\n\nint velt_test_system(void);\n\nint tiny_system(void) { return velt_test_system() + 1; }\n",
    )
    .unwrap();
    let lib = format!("{LIB}\ndeclare c(\"tiny\") function tiny_system(): i32;\n\nexport function system(): i32 {{\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe {{ tiny_system() }};\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { system } from \"tiny\";\n\nfunction main() {\n  console.log(system());\n}\n",
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let linux = manifest.replace(
        "defines: {",
        "platforms: { linux: { sources: [\"native/system.c\"], links: [\"velttestsystem\", \"dl\"] } }, defines: {",
    );
    assert_ne!(manifest, linux);
    std::fs::write(tiny.join("package.velt"), &linux).unwrap();
    let path = libs.to_str().unwrap();
    let envs = [("LIBRARY_PATH", path), ("LD_LIBRARY_PATH", path)];
    assert_eq!(run_host(&app, &home, &envs, false), "42\n");
    assert_eq!(run_host(&app, &home, &envs, true), "42\n");
}

/// Windows: a `platforms.win32` source that calls shlwapi compiles with the entry's define, and
/// its `links: ["shlwapi"]` reach the DLL, which debug and release builds both load (Windows has
/// no static C library). shlwapi, not user32: the DLL's link brings user32 unasked.
#[cfg(windows)]
#[test]
fn win32_sources_and_links_build_and_link() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!("{HEADER}#ifdef TINY_WIN\nint tiny_win(void);\n#endif\n"),
    )
    .unwrap();
    // `PathFindExtensionA` is shlwapi's alone: the extension of "main.velt" is ".velt".
    std::fs::write(
        tiny.join("native/win.c"),
        "#include <windows.h>\n#include <shlwapi.h>\n#include <string.h>\n#include \"tiny.h\"\n\nint tiny_win(void) {\n  const char *ext = PathFindExtensionA(\"main.velt\");\n  if (strcmp(ext, \".velt\") != 0) return -1;\n  return TINY_WIN + (int)strlen(ext);\n}\n",
    )
    .unwrap();
    let lib = format!("{LIB}\ndeclare c(\"tiny\") function tiny_win(): i32;\n\nexport function win(): i32 {{\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe {{ tiny_win() }};\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { win } from \"tiny\";\n\nfunction main() {\n  console.log(win());\n}\n",
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let win32 = manifest.replace(
        "defines: {",
        "platforms: { win32: { sources: [\"native/win.c\"], defines: { TINY_WIN: \"1000\" }, links: [\"shlwapi\"] } }, defines: {",
    );
    assert_ne!(manifest, win32);
    std::fs::write(tiny.join("package.velt"), &win32).unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "1005\n");
    assert_eq!(run_host(&app, &home, &[], true), "1005\n");
}

/// macOS: a `platforms.darwin` Objective-C source compiles against the macOS SDK, and its
/// `framework:` link reaches the program, in debug (the shared library) and release (the static
/// one).
#[cfg(target_os = "macos")]
#[test]
fn darwin_objective_c_sources_and_frameworks_build_and_link() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = crate::zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!("{HEADER}#ifdef TINY_MAC\nint tiny_mac(void);\n#endif\n"),
    )
    .unwrap();
    std::fs::write(
        tiny.join("native/mac.m"),
        "#import <Foundation/Foundation.h>\n#include \"tiny.h\"\n\nint tiny_mac(void) {\n  @autoreleasepool {\n    NSString *s = [NSString stringWithFormat:@\"%@-%d\", @\"cocoa\", TINY_MAC];\n    return (int)[s length];\n  }\n}\n",
    )
    .unwrap();
    let lib = format!("{LIB}\ndeclare c(\"tiny\") function tiny_mac(): i32;\n\nexport function mac(): i32 {{\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe {{ tiny_mac() }};\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { mac } from \"tiny\";\n\nfunction main() {\n  console.log(mac());\n}\n",
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let darwin = manifest.replace(
        "defines: {",
        "platforms: { darwin: { sources: [\"native/mac.m\"], defines: { TINY_MAC: \"1000\" }, links: [\"framework:Foundation\"] } }, defines: {",
    );
    assert_ne!(manifest, darwin);
    std::fs::write(tiny.join("package.velt"), &darwin).unwrap();
    // "cocoa-1000": Foundation formatted it.
    assert_eq!(run_host(&app, &home, &[], false), "10\n");
    assert_eq!(run_host(&app, &home, &[], true), "10\n");
    // An SDKROOT that is no SDK is named, before zig runs.
    let o = velt(&app, &home, &[("SDKROOT", "/nonexistent-sdk")], &["run"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("is no macOS SDK"), "{}", text(&o));
}

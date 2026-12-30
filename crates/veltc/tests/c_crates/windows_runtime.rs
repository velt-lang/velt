//! The C runtime of a crate's DLL (`crates/vpm/src/native/c_runtime.rs`): it needs no DLL that a Windows
//! without Visual C++'s redistributable lacks, whatever the crate has compiled in, unless its author asks
//! for that or the crate doesn't build otherwise. `velt` says so then.
//!
//! The crate with C and C++ code takes the `cc` crate from crates.io, in the version this repository's
//! own lock file has.

use super::*;

const BUILD_RS: &str = r#"fn main() {
    cc::Build::new().file("part.c").compile("part_c");
    cc::Build::new().cpp(true).flag("/EHsc").file("part.cpp").compile("part_cpp");
}
"#;

/// Functions of vcruntime (`strchr`, `memchr`), the heap, `printf`'s family, and an array on the stack, for
/// which the compiler adds its check.
const PART_C: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int part_c(const char *text) {
  char line[64];
  snprintf(line, sizeof line, "%s=%d", text, 7);
  char *copy = malloc(strlen(line) + 1);
  if (!copy) return -1;
  strcpy(copy, line);
  const char *sign = strchr(copy, '=');
  const char *seven = memchr(copy, '7', strlen(copy));
  int at = sign && seven ? (int)(sign - copy) * 10 + (int)(seven - copy) : -2;
  free(copy);
  return at;
}
"#;

const PART_CPP: &str = r#"#include <stdexcept>
#include <string>
#include <vector>

static std::string joined(const std::vector<std::string> &parts) {
  std::string all;
  for (const auto &part : parts) all += part;
  if (all.size() > 3) throw std::runtime_error(all);
  return all;
}

extern "C" int part_cpp(void) {
  try {
    return (int)joined({"ab", "cd", "e"}).size();
  } catch (const std::exception &e) {
    return 100 + (int)std::string(e.what()).size();
  }
}
"#;

const MIXED_RS: &str = r#"use std::ffi::{c_char, c_int};

extern "C" {
    fn part_c(text: *const c_char) -> c_int;
    fn part_cpp() -> c_int;
}

#[no_mangle]
pub extern "C" fn md_c() -> i32 {
    // SAFETY: the text ends with a NUL.
    unsafe { part_c(c"seven".as_ptr()) }
}

#[no_mangle]
pub extern "C" fn md_cpp() -> i32 {
    // SAFETY: it takes nothing.
    unsafe { part_cpp() }
}

#[no_mangle]
pub extern "C" fn md_caught(at: usize) -> i32 {
    std::panic::set_hook(Box::new(|_| {}));
    std::panic::catch_unwind(|| [1, 2][at]).unwrap_or(-1)
}
"#;

const MIXED_LIB: &str = r#"declare c("md") function md_c(): i32;
declare c("md") function md_cpp(): i32;
declare c("md") function md_caught(at: usize): i32;

export function run(): string {
  // SAFETY: the functions take numbers alone.
  unsafe {
    return `${md_c()} ${md_cpp()} ${md_caught(1)} ${md_caught(5)}`;
  }
}
"#;

/// The package `name` of this repository's lock file, as a lock file has it.
fn locked(name: &str) -> String {
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(lock).unwrap().replace('\r', "");
    let mut packages = lock.split("\n\n");
    let start = format!("[[package]]\nname = \"{name}\"\n");
    let found = packages.find(|p| p.starts_with(&start));
    let found = found.unwrap_or_else(|| panic!("{name} is not in Cargo.lock"));
    format!("\n{}\n", found.trim_end())
}

/// The crate of `project` with C and C++ code in it.
fn mixed(dir: &Path) -> PathBuf {
    let app = project_with(dir, "{ crate: \"native/md\" }");
    let md = dir.join("md");
    let native = md.join("native/md");
    std::fs::remove_file(native.join("md.h")).unwrap();
    let toml = CARGO_TOML.replace(
        "\n# Its own",
        "\n[build-dependencies]\ncc = \"1\"\n\n# Its own",
    );
    let lock = CARGO_LOCK.replace(
        "\n[[package]]\nname = \"md\"\nversion = \"0.1.0\"\n",
        &format!(
            "{}{}\n[[package]]\nname = \"md\"\nversion = \"0.1.0\"\ndependencies = [\n \"cc\",\n]\n{}",
            locked("cc"),
            locked("find-msvc-tools"),
            locked("shlex")
        ),
    );
    for (file, text) in [
        ("Cargo.toml", &*toml),
        ("Cargo.lock", &*lock),
        ("build.rs", BUILD_RS),
        ("part.c", PART_C),
        ("part.cpp", PART_CPP),
        ("src/lib.rs", MIXED_RS),
    ] {
        std::fs::write(native.join(file), text).unwrap();
    }
    std::fs::write(md.join("src/lib.velt"), MIXED_LIB).unwrap();
    app
}

/// The DLLs that the package's DLL under `dir` imports, in lower case.
fn imports(dir: &Path) -> Vec<String> {
    use object::Object;
    let bundles = dir.join("md/target/velt-native");
    let mut found: Vec<PathBuf> = std::fs::read_dir(bundles)
        .unwrap()
        .flatten()
        .map(|e| e.path().join("shared/velt_c_md__md.dll"))
        .filter(|dll| dll.is_file())
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    let data = std::fs::read(found.remove(0)).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let mut names: Vec<String> = (file.imports().unwrap().iter())
        .map(|i| String::from_utf8_lossy(i.library()).to_lowercase())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn of_the_redistributable(names: &[String]) -> Vec<&String> {
    let starts = ["vcruntime", "msvcp1", "concrt"];
    let is = |name: &&String| starts.iter().any(|s| name.starts_with(s));
    names.iter().filter(is).collect()
}

#[test]
fn a_dll_with_c_and_cxx_needs_no_redistributable() {
    let Some(_zig) = zig_env::zig("build a package's Rust crate") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = mixed(dir.path());
    let o = velt(&dir.path().join("md"), &home, &["native", "build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("redistributable"), "{}", text(&o));
    let names = imports(dir.path());
    assert!(of_the_redistributable(&names).is_empty(), "{names:?}");
    // The Universal CRT is the system's, so the heap is the program's.
    let ucrt = |n: &String| n == "ucrtbase.dll" || n.starts_with("api-ms-win-crt-heap-");
    assert!(names.iter().any(ucrt), "{names:?}");

    let expected = "56 105 2 -1\n";
    assert_eq!(run(&app, &home, false), expected);
    assert_eq!(run(&app, &home, true), expected);
    for args in [&["run"][..], &["run", "--release"]] {
        let mut linked = velt_command(&app, &home, args);
        let o = linked.env("VELT_LINKER", "system").output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", text(&o));
        let said = String::from_utf8_lossy(&o.stdout);
        assert_eq!(said.replace('\r', ""), expected, "{args:?}");
    }
    let env = [("VELT_HOME", home.to_str().unwrap())];
    let dev = reload_support::Dev::start_of(&app, "src/main.velt", &[], &env);
    dev.wait_stdout(reload_support::Mark::default(), expected.trim_end())
        .unwrap_or_else(|e| panic!("{e}"));
}

/// The author's own flags win, and whoever builds the package hears what its DLL needs.
#[test]
fn an_author_may_ask_for_the_redistributable_s_runtime() {
    let Some(_zig) = zig_env::zig("build a package's Rust crate") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let config = dir.path().join("md/native/md/.cargo");
    std::fs::create_dir_all(&config).unwrap();
    let flags = "[build]\nrustflags = [\"-C\", \"target-feature=-crt-static\"]\n";
    std::fs::write(config.join("config.toml"), flags).unwrap();
    says_what_it_needs(dir.path(), &app, &home);
}

/// A build script that takes only the runtime of the DLLs still builds, as before.
#[test]
fn a_crate_that_builds_only_with_the_dlls_does() {
    let Some(_zig) = zig_env::zig("build a package's Rust crate") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let script = "fn main() {\n    let has = std::env::var(\"CARGO_CFG_TARGET_FEATURE\").unwrap_or_default();\n    assert!(!has.contains(\"crt-static\"), \"no library for the static runtime\");\n}\n";
    std::fs::write(dir.path().join("md/native/md/build.rs"), script).unwrap();
    says_what_it_needs(dir.path(), &app, &home);
}

#[track_caller]
fn says_what_it_needs(dir: &Path, app: &Path, home: &Path) {
    let o = velt(&dir.join("md"), home, &["native", "build"]);
    assert!(o.status.success(), "{}", text(&o));
    let names = imports(dir);
    let needed = of_the_redistributable(&names);
    assert!(!needed.is_empty(), "{names:?}");
    let said = format!(
        "warning: the DLL of `md`'s C library `md` needs {}",
        needed[0]
    );
    assert!(text(&o).contains(&said), "{}", text(&o));
    assert_eq!(run(app, home, false), "42 3 5 70\n");
}

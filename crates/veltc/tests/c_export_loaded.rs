//! Functions a program exports to C (`@export("c_name")`) that only a library loaded while it runs
//! calls, as a plugin host's: nothing the link sees refers to them, and the program must still
//! have them. macOS only: Linux's executables export nothing to `dlopen`ed libraries, and a DLL
//! can't call into the executable. Needs `VELT_ZIG` as tests/c_export.rs does.

#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod zig_env;

const HEADER: &str = "#include <stdint.h>\n\nint64_t host_run_plugin(void);\n";

/// Loads the library `$PLUGIN_FILE` and calls its `plugin_run`: -1 when it can't be loaded.
const SOURCE: &str = r#"#include "host.h"
#include <dlfcn.h>
#include <stdlib.h>

int64_t host_run_plugin(void) {
  const char *file = getenv("PLUGIN_FILE");
  void *lib = file ? dlopen(file, RTLD_NOW) : 0;
  int64_t (*run)(void) = lib ? (int64_t (*)(void))dlsym(lib, "plugin_run") : 0;
  return run ? run() : -1;
}
"#;

/// Calls the program's exports, which it leaves to the loader to find; one is named as std's own
/// are, which the link may drop.
const PLUGIN: &str = r#"long long host_answer(long long x);
long long std_mine(long long x);
long long plugin_run(void) { return std_mine(host_answer(20)); }
"#;

const LIB: &str = r#"import { export as cExport } from "velt/ffi";

declare c("host") function host_run_plugin(): i64;

/** Only the plugin calls it. */
@cExport("host_answer")
function answer(x: i64): i64 {
  return x + 1;
}

@cExport("std_mine")
function mine(x: i64): i64 {
  return x * 2;
}

export function runPlugin(): i64 {
  // SAFETY: it calls back into Velt with a number.
  return unsafe { host_run_plugin() };
}
"#;

const MAIN: &str = r#"import { runPlugin } from "host";

function main() {
  console.log(`the plugin got ${runPlugin()}`);
}
"#;

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn a_loaded_library_finds_the_programs_export() {
    let Some(zig) = zig_env::zig("build a plugin calling exported functions") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(
        &dir.join("host/package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"host\", version: \"0.1.0\", native: { c: { host: { sources: [\"native/host.c\"], headers: [\"native/host.h\"] } } } };\n",
    );
    write(&dir.join("host/src/lib.velt"), LIB);
    write(&dir.join("host/native/host.h"), HEADER);
    write(&dir.join("host/native/host.c"), SOURCE);
    write(
        &dir.join("app/package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"host\"],\n  dependencies: { host: { path: \"../host\" } },\n};\n",
    );
    write(&dir.join("app/src/main.velt"), MAIN);
    write(&dir.join("plugin.c"), PLUGIN);
    let plugin = dir.join("plugin.dylib");
    let built = Command::new(zig)
        .args(["cc", "-shared", "-Wl,-undefined,dynamic_lookup", "-o"])
        .args([&plugin, &dir.join("plugin.c")])
        .env("ZIG_GLOBAL_CACHE_DIR", dir.join("zig-cache"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for args in [&["run"][..], &["run", "--release"][..]] {
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.join("app"))
            .env("NO_COLOR", "1")
            .env("PLUGIN_FILE", &plugin)
            .env("VELT_HOME", dir.join("home"))
            .env("VELT_REGISTRY", dir.join("home/registry"))
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&o.stdout);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {out}{err}");
        assert_eq!(out, "the plugin got 42\n", "{args:?}: {err}");
    }
}

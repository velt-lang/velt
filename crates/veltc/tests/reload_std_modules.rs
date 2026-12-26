//! An edit whose code first needs a module of std that nothing in the program needed before, in a
//! package beside the program (the program's own: `tests/reload/first_std_module`).

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use std::path::Path;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

/// A manifest of `name`, with `more` fields.
fn package(name: &str, more: &str) -> String {
    format!(
        "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = \
         {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n"
    )
}

/// Writes `path` as an editor does: beside it, then renamed into place.
fn save(path: &Path, text: &str) {
    let beside = path.with_extension("tmp");
    std::fs::write(&beside, text).unwrap();
    std::fs::rename(&beside, path).unwrap();
}

/// A text becomes the first argument of the package's `console.log`, which reads it as a format.
#[test]
fn a_packages_code_may_first_need_a_module_of_std() {
    let dir = TestDir::new();
    let kit = dir.path().join("_kit");
    std::fs::create_dir_all(kit.join("src")).unwrap();
    save(&kit.join("package.velt"), &package("kit", ""));
    let more = ", dependencies: { kit: { path: \"_kit\" } }";
    save(&dir.path().join("package.velt"), &package("uses-kit", more));
    let lib = |told: &str| {
        format!("export function tell(x: [number, string]): void {{ console.log({told}, 5); }}\n")
    };
    save(&kit.join("src/lib.velt"), &lib("x[0]"));
    let main = "import { tell } from \"kit\";
async function main() {
  while (true) {
    tell([7, \"a %d b\"]);
    await sleep(20);
  }
}
";
    save(&dir.path().join("main.velt"), main);
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEV_WARM", "1")]);
    let shown = |mark: Mark, line: &str| {
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{e}"));
    };
    shown(Mark::default(), "7 5");
    let mark = dev.mark();
    save(&kit.join("src/lib.velt"), &lib("x[1]"));
    shown(mark, "a 5 b");
}

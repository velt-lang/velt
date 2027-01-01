//! `velt dev` while the program's `define` changes: a module is read with its own package's
//! `define` and the program's over it, so a save of the program's manifest gives the dependency's
//! code its new values. (A save of a dependency's own manifest is not seen by `velt dev`, which
//! watches the program's manifest and lockfile alone: `dev/packages.rs` `manifest_files`.)

use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};

fn save(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let beside = path.with_extension("tmp");
    std::fs::write(&beside, text).unwrap();
    std::fs::rename(&beside, path).unwrap();
}

fn manifest(rest: &str) -> String {
    format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
}

fn lib(root: &Path) {
    let rest = "name: \"lib\", define: { __DEV__: \"false\", __NAME__: '\"lib\"' }";
    save(&root.join("lib/package.velt"), &manifest(rest));
}

fn app(root: &Path, define: &str) {
    let rest = format!("name: \"app\", {define}dependencies: {{ lib: {{ path: \"../lib\" }} }}");
    save(&root.join("app/package.velt"), &manifest(&rest));
}

#[test]
fn a_save_of_the_program_s_manifest_gives_a_dependency_its_new_values() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    lib(root);
    save(
        &root.join("lib/src/env.d.ts"),
        "declare const __DEV__: boolean;\ndeclare const __NAME__: string;\n",
    );
    save(
        &root.join("lib/src/lib.velt"),
        "export function said(): string {\n  return `${__NAME__} ${__DEV__ ? \"dev\" : \"prod\"}`;\n}\n",
    );
    app(root, "");
    save(
        &root.join("app/main.velt"),
        "import { said } from \"lib\";\n\nasync function main() {\n  console.log(said());\n  while (true) {\n    await sleep(5);\n  }\n}\n",
    );
    let cache = root.join("cache").to_string_lossy().into_owned();
    let env = [("VELT_BUILD_CACHE", cache.as_str())];
    let dev = Dev::start_with_env(&root.join("app"), &["-v"], &env);
    let wait = |mark: Mark, line: &str| {
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{line}: {e}\n{}", dev.transcript()))
    };
    wait(Mark::default(), "lib prod");
    // The program lays its own over the dependency's.
    let mark = dev.mark();
    app(root, "define: { __DEV__: \"true\" }, ");
    wait(mark, "lib dev");
    // And takes it away again.
    let mark = dev.mark();
    app(root, "");
    wait(mark, "lib prod");
}

//! `velt dev` while the program's `define` changes: a module is read with its own package's
//! `define` and the program's over it, so a save of the program's manifest gives the dependency's
//! code its new values, and so does a save of the manifest of a dependency that can be edited here.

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

fn lib(root: &Path, name: &str) {
    let rest = format!("name: \"lib\", define: {{ __DEV__: \"false\", __NAME__: '\"{name}\"' }}");
    save(&root.join("lib/package.velt"), &manifest(&rest));
}

fn app(root: &Path, define: &str) {
    let rest = format!("name: \"app\", {define}dependencies: {{ lib: {{ path: \"../lib\" }} }}");
    save(&root.join("app/package.velt"), &manifest(&rest));
}

fn the_program_and_its_dependency(args: &[&str]) {
    let made = test_dir::TestDir::new();
    let root = made.path();
    lib(root, "lib");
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
    let dev = Dev::start_with_env(&root.join("app"), args, &env);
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
    // The dependency's own manifest, twice: the version after the first save looks for the next one.
    for name in ["other", "third"] {
        let mark = dev.mark();
        lib(root, name);
        wait(mark, &format!("{name} prod"));
    }
    // One that is wrong, and then mended.
    let mark = dev.mark();
    save(
        &root.join("lib/package.velt"),
        "export const pkg: Package = {",
    );
    dev.wait_stderr(mark, "build failed")
        .unwrap_or_else(|e| panic!("{e}\n{}", dev.transcript()));
    lib(root, "mended");
    wait(mark, "mended prod");
}

#[test]
fn a_save_of_a_manifest_gives_a_dependency_its_new_values() {
    the_program_and_its_dependency(&["-v"]);
}

#[test]
fn a_save_of_a_manifest_gives_a_dependency_its_new_values_in_an_executable() {
    the_program_and_its_dependency(&["-v", "--exe"]);
}

//! Which std files a module may load ([`super::visibility`]).

use super::tests::{load, messages, paths, Tree};
use super::*;

/// A std root with the module `velt/x` (`x/index.velt`), its internal file `x/inner.velt` and a
/// white-box test of it next to them.
fn std_with_a_test(t: &Tree) -> PathBuf {
    t.write(
        "std/x/index.velt",
        "export { one } from \"velt/x/inner\";\n",
    );
    t.write(
        "std/x/inner.velt",
        "export function one(): i64 { return 1; }\n",
    );
    t.write(
        "std/x/inner.test.velt",
        "import { one } from \"velt/x/inner\";\nexport function test_one() { one(); }\n",
    );
    t.path("std")
}

#[test]
fn std_test_files_are_std_code_wherever_they_are_imported_from() {
    // `velt test std/`: its generated harness, a virtual file in std/, imports the test files
    // relatively, and they import the internals they test.
    let t = Tree::new();
    let std = std_with_a_test(&t);
    let harness = std.join("harness.velt");
    let (l, d, _) = load(
        &harness,
        LoadOptions {
            std_root: Some(std.clone()),
            root_source: Some(
                "import * as t from \"./x/inner.test.velt\";\nfunction main() { t.test_one(); }\n"
                    .into(),
            ),
            test_harness: true,
            ..Default::default()
        },
    );
    assert!(d.is_empty(), "{:?}", messages(&d));
    assert_eq!(paths(&l), ["main", "std/x/inner.test", "std/x/inner"]);
    assert!(l.modules[1].is_std && l.modules[2].is_std);

    // Any other std file reached that way is still an error.
    let (_, d, _) = load(
        &harness,
        LoadOptions {
            std_root: Some(std),
            root_source: Some("import { one } from \"./x/inner\";\nfunction main() {}\n".into()),
            test_harness: true,
            ..Default::default()
        },
    );
    assert_eq!(
        messages(&d),
        [
            "module `./x/inner` is a file of the standard library: `velt/x/inner` is internal to \
          `velt/x`; import what you need from \"velt/x\", the module's public API"
        ]
    );
}

/// Only `velt test`'s harness gets std's test files as std code: a program (a written root, or
/// a module the harness imports) that imports one is refused, by specifier or relative path.
#[test]
fn std_test_files_are_not_importable_by_programs() {
    let t = Tree::new();
    let std = std_with_a_test(&t);
    let main = t.path("main.velt");
    // A written root.
    t.write(
        "main.velt",
        "import * as t from \"velt/x/inner.test\";\nfunction main() {}\n",
    );
    let (l, d, _) = load(
        &main,
        LoadOptions {
            std_root: Some(std.clone()),
            ..Default::default()
        },
    );
    assert!(!d.is_empty(), "{:?}", paths(&l));
    assert!(
        l.modules.iter().all(|m| !m.path.ends_with(".test")),
        "{:?}",
        paths(&l)
    );
    t.write(
        "main.velt",
        "import * as t from \"./std/x/inner.test.velt\";\nfunction main() {}\n",
    );
    let (_, d, _) = load(
        &main,
        LoadOptions {
            std_root: Some(std.clone()),
            ..Default::default()
        },
    );
    assert!(!d.is_empty());
    // A user test file the harness imports, which imports std's test file.
    t.write(
        "mine.test.velt",
        "import * as t from \"velt/x/inner.test\";\nexport function f() {}\n",
    );
    let (l, d, _) = load(
        &t.path("harness.velt"),
        LoadOptions {
            std_root: Some(std),
            root_source: Some(
                "import * as m from \"./mine.test.velt\";\nfunction main() {}\n".into(),
            ),
            test_harness: true,
            ..Default::default()
        },
    );
    assert!(!d.is_empty(), "{:?}", paths(&l));
}

/// A std root with modules, their internal files, the prelude and `lang/`.
fn std_tree(t: &Tree) -> PathBuf {
    t.write(
        "std/encoding/index.velt",
        "export { hex } from \"velt/encoding/hex\";\n",
    );
    t.write(
        "std/encoding/hex.velt",
        "export function hex(): i64 { return 1; }\n",
    );
    t.write(
        "std/encoding/json/index.velt",
        "export { scan } from \"velt/encoding/json/scan\";\n",
    );
    t.write(
        "std/encoding/json/scan.velt",
        "import { hex } from \"velt/encoding/hex\";\nexport function scan(): i64 { return hex(); }\n",
    );
    t.write(
        "std/encoding/json/tape/cells.velt",
        "export const CELLS: i64 = 2;\n",
    );
    t.write("std/stray/loose.velt", "export const LOOSE: i64 = 3;\n");
    t.write("std/prelude/index.velt", "import \"./core\";\n");
    t.write(
        "std/prelude/core.velt",
        "export function id(): i64 { return 0; }\n",
    );
    t.write("std/lang/symbol/index.velt", "export class Symbol {}\n");
    t.write(
        "std/lang/intrinsics/index.velt",
        "export { strLen } from \"velt/lang/intrinsics/string\";\n",
    );
    t.write(
        "std/lang/intrinsics/string.velt",
        "@intrinsic\nexport declare function strLen(s: string): usize;\n",
    );
    t.path("std")
}

fn errors(t: &Tree, std: &Path, main: &str) -> Vec<String> {
    let root = t.write("p/main.velt", main);
    let opts = LoadOptions {
        std_root: Some(std.to_path_buf()),
        ..Default::default()
    };
    let (_, d, _) = load(&root, opts);
    d.iter()
        .map(|d| {
            let notes: Vec<&str> = d.notes.iter().map(|n| n.as_str()).collect();
            format!("{} / {}", d.message, notes.join(" / "))
        })
        .collect()
}

#[test]
fn user_code_imports_only_public_std_modules() {
    let t = Tree::new();
    let std = std_tree(&t);
    // Modules, and std's own imports of each other's internals.
    let ok =
        "import { scan } from \"velt/encoding/json\";\nimport { hex } from \"velt/encoding\";\n\
              function main() {}\n";
    assert_eq!(errors(&t, &std, ok), Vec::<String>::new());
    assert_eq!(
        errors(
            &t,
            &std,
            "import { scan } from \"velt/encoding/json/scan\";\n"
        ),
        [
            "`velt/encoding/json/scan` is internal to `velt/encoding/json` / import what you need \
          from \"velt/encoding/json\", the module's public API"
        ]
    );
    // An implementation folder's file belongs to the nearest module above it.
    assert_eq!(
        errors(&t, &std, "import { CELLS } from \"velt/encoding/json/tape/cells\";\n"),
        ["`velt/encoding/json/tape/cells` is internal to `velt/encoding/json` / import what you \
          need from \"velt/encoding/json\", the module's public API"]
    );
    assert_eq!(
        errors(&t, &std, "import { LOOSE } from \"velt/stray/loose\";\n"),
        ["`velt/stray/loose` is internal to the standard library / user code imports a module's \
          `index.velt` (the modules: https://veltlang.com/docs/std/)"]
    );
    assert_eq!(
        errors(&t, &std, "import { Symbol } from \"velt/lang/symbol\";\n"),
        [
            "`velt/lang/symbol` is internal to the standard library: `lang/` implements the \
          language / what a program uses of it is global (`Symbol`, `Proxy`, `Uint8Array`, …) or \
          syntax (`import.meta`), used without an import; the rest is the compiler's"
        ]
    );
    // The intrinsics are std's own, whichever file of theirs is named.
    for spec in ["velt/lang/intrinsics", "velt/lang/intrinsics/string"] {
        assert_eq!(
            errors(&t, &std, &format!("import {{ strLen }} from \"{spec}\";\n")),
            [format!(
                "`{spec}` is internal to the standard library: the compiler's intrinsics are \
                 std's own building blocks / use the public API std builds on them (an array's \
                 `reserve`, `truncate` and `swap`, velt/encoding's `utf8ByteAt`, …)"
            )]
        );
    }
    assert_eq!(
        errors(&t, &std, "import { id } from \"velt/prelude/core\";\n"),
        ["`velt/prelude/core` is part of the prelude, which no module imports / its names are in \
          scope in every module without an import"]
    );
    assert_eq!(
        errors(&t, &std, "import \"velt/prelude\";\n"),
        [
            "`velt/prelude` is part of the prelude, which no module imports / its names are in \
          scope in every module without an import"
        ]
    );
}

#[test]
fn a_package_is_user_code() {
    let t = Tree::new();
    let std = std_tree(&t);
    t.write(
        "deps/json/src/lib.velt",
        "import { scan } from \"velt/encoding/json/scan\";\nexport const X: i64 = 1;\n",
    );
    let root = t.write(
        "p/main.velt",
        "import { X } from \"json\";\nfunction main() {}\n",
    );
    let resolver = super::tests::MapResolver([("json".to_string(), t.path("deps/json"))].into());
    let (_, d, _) = load(
        &root,
        LoadOptions {
            std_root: Some(std),
            packages: Some(&resolver),
            ..Default::default()
        },
    );
    assert_eq!(
        messages(&d),
        ["`velt/encoding/json/scan` is internal to `velt/encoding/json`"]
    );
}

#[test]
fn the_import_the_parser_adds_for_an_async_c_function_is_not_the_users() {
    let t = Tree::new();
    let std = std_tree(&t);
    t.write("std/ffi/index.velt", "export const x = 1;\n");
    t.write(
        "std/ffi/native_call.velt",
        "export function nativeCall(library: string): void {}\n",
    );
    let main = "declare c(\"c\") async function abs(n: i32): i32;\nfunction main() {}\n";
    assert_eq!(errors(&t, &std, main), Vec::<String>::new());
    // Written by hand, the same import is an error, also under the parser's alias.
    let main = "import { nativeCall } from \"velt/ffi/native_call\";\nfunction main() {}\n";
    assert_eq!(errors(&t, &std, main).len(), 1);
    let main = "import { nativeCall as __nativeCall } from \"velt/ffi/native_call\";\n\
                function main() {}\n";
    assert_eq!(errors(&t, &std, main).len(), 1);
}

#[test]
fn the_import_the_parser_adds_for_import_meta_is_not_the_users() {
    let t = Tree::new();
    let std = std_tree(&t);
    t.write(
        "std/lang/import_meta/index.velt",
        "export class ImportMeta {\n  url: string;\n  constructor(d: string, f: string, m: bool, url: string) {\n    this.url = url;\n  }\n}\n",
    );
    let main = "function main() {\n  console.log(import.meta.url);\n}\n";
    assert_eq!(errors(&t, &std, main), Vec::<String>::new());
    // Written by hand, the same import is an error, also under the parser's alias.
    let main = "import { ImportMeta } from \"velt/lang/import_meta\";\nfunction main() {}\n";
    assert_eq!(errors(&t, &std, main).len(), 1);
    let main = "import { ImportMeta as __ImportMeta } from \"velt/lang/import_meta\";\n\
                function main() {\n  console.log(import.meta.url);\n}\n";
    assert_eq!(errors(&t, &std, main).len(), 1);
}

#[test]
fn only_the_test_harness_imports_the_runners_hooks() {
    let t = Tree::new();
    t.write(
        "std/test/index.velt",
        "export { it } from \"velt/test/suite\";\n",
    );
    t.write("std/test/suite.velt", "export function it() {}\n");
    t.write(
        "std/test/run.velt",
        "export async function runRegistered() {}\n",
    );
    let main = "import { runRegistered } from \"velt/test/run\";\n\
                async function main() {\n  await runRegistered();\n}\n";
    let opts = |harness: bool| LoadOptions {
        std_root: Some(t.path("std")),
        root_source: Some(main.into()),
        test_harness: harness,
        ..Default::default()
    };
    let root = t.path("main.velt");
    let (_, d, _) = load(&root, opts(true));
    assert!(d.is_empty(), "{:?}", messages(&d));
    let (_, d, _) = load(&root, opts(false));
    assert_eq!(messages(&d), ["`velt/test/run` is internal to `velt/test`"]);
}

/// The generator host of a std generator is a virtual root placed in std, loaded as std
/// (`std_root_as_std`): it may import the generator, an internal std file. The root's file does
/// not exist, so its key is its directory's canonical path joined with its name: on Windows a
/// canonical path is verbatim (`\?\C:\…`), and a std root reached through a link canonicalizes
/// to its target, where the plain absolute path of the virtual file matched neither.
fn host_in_std(std_root: PathBuf, host_dir: &Path) -> Vec<String> {
    let (l, d, _) = load(
        &host_dir.join("__velt_generate_host.velt"),
        LoadOptions {
            std_root: Some(std_root),
            std_root_as_std: true,
            root_source: Some(
                "import { one } from \"velt/x/inner\";\nfunction main() { one(); }\n".into(),
            ),
            ..Default::default()
        },
    );
    assert!(
        l.modules.iter().any(|m| m.path == "std/x/inner"),
        "{:?}",
        paths(&l)
    );
    messages(&d)
}

#[test]
fn a_virtual_root_in_std_is_std() {
    let t = Tree::new();
    let std = std_with_a_test(&t);
    // The key of the virtual root agrees with its directory's, as std's own key does.
    let virtual_file = std.join("__velt_generate_host.velt");
    assert!(file_key(&virtual_file).starts_with(file_key(&std)));
    assert_eq!(host_in_std(std.clone(), &std), Vec::<String>::new());
}

/// The same with the std root named through a link (`std` → a directory elsewhere), which the
/// keys resolve as Windows' verbatim prefix differs: the host placed beside it is std all the same.
#[cfg(unix)]
#[test]
fn a_virtual_root_in_a_linked_std_is_std() {
    let t = Tree::new();
    let real = std_with_a_test(&t);
    let link = t.path("linked-std");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(host_in_std(link.clone(), &link), Vec::<String>::new());
}

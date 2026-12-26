use std::collections::BTreeMap;

use super::*;

/// A temp dir with helpers to write `.velt` files.
pub(super) struct Tree(tempfile::TempDir);

impl Tree {
    pub(super) fn new() -> Tree {
        Tree(tempfile::tempdir().unwrap())
    }
    pub(super) fn path(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }
    pub(super) fn write(&self, rel: &str, src: &str) -> PathBuf {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, src).unwrap();
        p
    }
}

pub(super) fn load(root: &Path, opts: LoadOptions) -> (Loaded, Diagnostics, SourceMap) {
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let loaded = load_program(&mut sm, root, opts, &mut diags).unwrap();
    (loaded, diags, sm)
}

pub(super) fn paths(l: &Loaded) -> Vec<&str> {
    l.modules.iter().map(|m| m.path.as_str()).collect()
}

pub(super) fn imports(l: &Loaded, module: &str) -> Vec<(String, String)> {
    l.modules
        .iter()
        .find(|m| m.path == module)
        .unwrap()
        .imports
        .to_vec()
}

pub(super) fn messages(diags: &Diagnostics) -> Vec<String> {
    diags.iter().map(|d| d.message.clone()).collect()
}

#[test]
fn relative_imports_cycles_and_dedupe() {
    let t = Tree::new();
    let root = t.write(
        "app/main.velt",
        "import { a } from \"./a\";\nimport { b } from \"./lib/b\";\nfunction main() {}\n",
    );
    t.write(
        "app/a.velt",
        "import { b } from \"./lib/b\";\nexport function a() {}\n",
    );
    t.write(
        "app/lib/b.velt",
        "import { a } from \"../a\";\nimport { main } from \"../main\";\nexport function b() {}\n",
    );
    let (l, diags, _) = load(&root, LoadOptions::default());
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(paths(&l), ["main", "a", "lib/b"]);
    assert_eq!(l.root, 0);
    assert_eq!(
        imports(&l, "main"),
        [
            ("./a".into(), "a".into()),
            ("./lib/b".into(), "lib/b".into())
        ]
    );
    assert_eq!(
        imports(&l, "lib/b"),
        [
            ("../a".into(), "a".into()),
            ("../main".into(), "main".into())
        ]
    );
}

#[test]
fn missing_module_reports_tried_paths_at_the_specifier() {
    let t = Tree::new();
    let src = "import { x } from \"./nope\";\nfunction main() {}\n";
    let root = t.write("main.velt", src);
    let (l, diags, sm) = load(&root, LoadOptions::default());
    assert_eq!(messages(&diags), ["cannot find module `./nope`"]);
    assert!(diags[0].notes[0].starts_with("tried `") && diags[0].notes[0].contains("nope.velt"));
    let rendered = diags[0].render(&sm);
    assert!(rendered.contains("main.velt:1:19"), "{rendered}");
    assert!(l.modules[0].imports.is_empty());
}

#[test]
fn std_modules_and_prelude_come_first() {
    let t = Tree::new();
    let std = t.path("std");
    // The index decides the prelude's order, not the file names.
    t.write(
        "std/prelude/index.velt",
        "// Prelude.\nimport \"./b_array\";\nimport \"./a_core\";\n",
    );
    t.write(
        "std/prelude/b_array.velt",
        "export function len(): i64 { return 0; }\n",
    );
    t.write(
        "std/prelude/a_core.velt",
        "import { clamp } from \"velt/math\";\nexport function id(): i64 { return 0; }\n",
    );
    t.write(
        "std/math/index.velt",
        "export function clamp(x: i64, lo: i64, hi: i64): i64 { return x; }\n",
    );
    t.write(
        "std/net/index.velt",
        "import { clamp } from \"../math\";\nexport function connect() {}\n",
    );
    let root = t.write("p/main.velt", "import { clamp } from \"velt/math\";\nimport { connect } from \"velt/net\";\nfunction main() {}\n");
    let (l, diags, _) = load(
        &root,
        LoadOptions {
            std_root: Some(std),
            ..Default::default()
        },
    );
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(
        paths(&l),
        [
            "std/prelude/b_array",
            "std/prelude/a_core",
            "main",
            "std/math",
            "std/net"
        ]
    );
    assert_eq!(l.root, 2);
    assert_eq!(
        imports(&l, "std/net"),
        [("../math".into(), "std/math".into())]
    );
    assert_eq!(
        imports(&l, "std/prelude/a_core"),
        [("velt/math".into(), "std/math".into())]
    );
}

#[test]
fn std_import_without_std_root() {
    let t = Tree::new();
    let root = t.write(
        "main.velt",
        "import { f } from \"velt/fs\";\nfunction main() {}\n",
    );
    let (_, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(messages(&diags), ["cannot find module `velt/fs`"]);
    assert!(diags[0].notes[0].contains("VELT_STD"));
}

pub(super) struct MapResolver(pub(super) BTreeMap<String, PathBuf>);

impl PackageResolver for MapResolver {
    fn dependency_root(&self, _importer: &Path, name: &str) -> Result<PathBuf, String> {
        self.0
            .get(name)
            .cloned()
            .ok_or_else(|| vpm::graph::not_provided(name))
    }
}

#[test]
fn package_imports() {
    let t = Tree::new();
    t.write(
        "json/src/lib.velt",
        "import { tok } from \"./lexer\";\nexport function parse() {}\n",
    );
    t.write("json/src/lexer.velt", "export function tok() {}\n");
    let root = t.write(
        "app/src/main.velt",
        "import { parse } from \"json\";\nimport { tok } from \"json/lexer\";\nimport { y } from \"yaml\";\nfunction main() {}\n",
    );
    let resolver = MapResolver(BTreeMap::from([("json".to_string(), t.path("json"))]));
    let (l, diags, _) = load(
        &root,
        LoadOptions {
            packages: Some(&resolver),
            ..Default::default()
        },
    );
    assert_eq!(paths(&l), ["main", "json", "json/lexer"]);
    assert_eq!(
        imports(&l, "json"),
        [("./lexer".into(), "json/lexer".into())]
    );
    assert_eq!(
        messages(&diags),
        ["package `yaml` is not a dependency, and no npm package of that name was found (add it with `velt add yaml`, or install it into `node_modules`)"]
    );
}

#[test]
fn root_source_override_and_bad_specs() {
    let t = Tree::new();
    t.write("dir/math.test.velt", "export function test_add() {}\n");
    let virtual_root = t.path("dir/__harness.velt");
    let src = "import { test_add } from \"./math.test\";\nimport { q } from \"./q.velt\";\nfunction main() {}\n".to_string();
    let (l, diags, _) = load(
        &virtual_root,
        LoadOptions {
            root_source: Some(src),
            ..Default::default()
        },
    );
    assert_eq!(paths(&l), ["main", "math.test"]);
    assert_eq!(messages(&diags), ["cannot find module `./q.velt`"]);
}

#[test]
fn missing_root_file() {
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let err = load_program(
        &mut sm,
        Path::new("definitely/missing.velt"),
        LoadOptions::default(),
        &mut diags,
    )
    .err()
    .unwrap();
    assert!(err.contains("cannot read"), "{err}");
}

#[test]
fn overlay_wins_over_disk_and_supplies_unsaved_files() {
    let t = Tree::new();
    let root = t.write("main.velt", "function main() {}\n");
    t.write("a.velt", "export function old() {}\n");
    let overlay = HashMap::from([
        (
            root.clone(),
            "import { a } from \"./a\";\nimport { n } from \"./new\";\nfunction main() {}\n".into(),
        ),
        (t.path("a.velt"), "export function a() {}\n".into()),
        (t.path("new.velt"), "export function n() {}\n".into()),
    ]);
    let (l, diags, sm) = load(
        &root,
        LoadOptions {
            overlay: Some(&overlay),
            ..Default::default()
        },
    );
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(paths(&l), ["main", "a", "new"]);
    assert!(sm.get(l.modules[1].file).src.contains("function a()"));
}

#[test]
fn folder_modules_load_index_velt() {
    let t = Tree::new();
    t.write(
        "app/shapes/index.velt",
        "export { square } from \"./square\";\n",
    );
    t.write("app/shapes/square.velt", "export function square() {}\n");
    let root = t.write(
        "app/main.velt",
        "import { square } from \"./shapes\";\nexport { square as sq };\nfunction main() {}\n",
    );
    let (l, diags, _) = load(&root, LoadOptions::default());
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(paths(&l), ["main", "shapes", "shapes/square"]);
    assert_eq!(imports(&l, "main"), [("./shapes".into(), "shapes".into())]);

    let missing = t.write("other/main.velt", "import { x } from \"./gone\";\n");
    let (_, diags, _) = load(&missing, LoadOptions::default());
    assert!(
        diags[0].notes.iter().any(|n| n.contains("index.velt")),
        "{:?}",
        diags[0]
    );
}

/// Aliases `@app/*` → `<root>/src/*` for every importer; no dependencies.
pub(super) struct AliasResolver(pub(super) PathBuf);

impl PackageResolver for AliasResolver {
    fn dependency_root(&self, _importer: &Path, name: &str) -> Result<PathBuf, String> {
        Err(vpm::graph::not_provided(name))
    }

    fn path_alias(&self, _importer: &Path, spec: &str) -> Option<PathBuf> {
        let rest = spec.strip_prefix("@app/")?;
        Some(self.0.join("src").join(rest))
    }
}

#[test]
fn path_aliases_resolve_like_relative_imports() {
    let t = Tree::new();
    t.write("p/src/util/strings.velt", "export function up() {}\n");
    t.write("p/src/ui/index.velt", "export function draw() {}\n");
    let root = t.write(
        "p/src/main.velt",
        "import { up } from \"@app/util/strings\";\nimport { draw } from \"@app/ui\";\nimport { x } from \"@other/x\";\nfunction main() {}\n",
    );
    let resolver = AliasResolver(t.path("p"));
    let (l, diags, _) = load(
        &root,
        LoadOptions {
            packages: Some(&resolver),
            ..Default::default()
        },
    );
    assert_eq!(paths(&l), ["main", "util/strings", "ui"]);
    assert_eq!(
        messages(&diags),
        ["package `@other/x` is not a dependency, and no npm package of that name was found (add it to `dependencies` with a `path`, or install it into `node_modules`)"]
    );
}

pub(super) fn jsx_runtime<'l>(l: &'l Loaded, module: &str) -> Option<&'l str> {
    l.modules
        .iter()
        .find(|m| m.path == module)
        .and_then(|m| m.jsx_runtime.as_deref())
}

#[test]
fn jsx_runtime_from_the_pragma() {
    let t = Tree::new();
    t.write("app/ui/jsx-runtime.velt", "export class Element {}\n");
    let root = t.write(
        "app/main.velt",
        "// @jsxImportSource ./ui\nimport { f } from \"./plain\";\nfunction main() { const e = <p />; }\n",
    );
    t.write(
        "app/plain.velt",
        "// @jsxImportSource ./nowhere\nexport function f(a: i64, b: i64): bool { return a < b; }\n",
    );
    let (l, diags, _) = load(&root, LoadOptions::default());
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(paths(&l), ["main", "plain", "ui/jsx-runtime"]);
    assert_eq!(jsx_runtime(&l, "main"), Some("ui/jsx-runtime"));
    assert_eq!(jsx_runtime(&l, "plain"), None, "no JSX, no runtime");
}

/// Every importer's package has `jsx: { importSource: "<0>" }`.
pub(super) struct JsxResolver(pub(super) String);

impl PackageResolver for JsxResolver {
    fn dependency_root(&self, _importer: &Path, name: &str) -> Result<PathBuf, String> {
        Err(vpm::graph::not_provided(name))
    }

    fn jsx_import_source(&self, _importer: &Path) -> Option<String> {
        Some(self.0.clone())
    }
}

#[test]
fn jsx_runtime_from_the_package_unless_the_file_names_one() {
    let t = Tree::new();
    t.write("app/pkg-ui/jsx-runtime.velt", "export class Element {}\n");
    t.write("app/own/jsx-runtime.velt", "export class Element {}\n");
    let root = t.write(
        "app/main.velt",
        "import { g } from \"./other\";\nfunction main() { const e = <></>; }\n",
    );
    t.write(
        "app/other.velt",
        "// @jsxImportSource ./own\nexport function g() { const e = <b />; }\n",
    );
    let resolver = JsxResolver("./pkg-ui".into());
    let (l, diags, _) = load(
        &root,
        LoadOptions {
            packages: Some(&resolver),
            ..Default::default()
        },
    );
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(jsx_runtime(&l, "main"), Some("pkg-ui/jsx-runtime"));
    assert_eq!(jsx_runtime(&l, "other"), Some("own/jsx-runtime"));
}

#[test]
fn missing_jsx_runtime_says_where_it_came_from() {
    let t = Tree::new();
    let root = t.write("app/main.velt", "function main() { const e = <p />; }\n");
    let (l, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(
        messages(&diags),
        ["cannot find module `velt/jsx/jsx-runtime`"]
    );
    let note = diags[0].notes.last().unwrap();
    assert!(note.contains("from the default"), "{note}");
    assert_eq!(jsx_runtime(&l, "main"), None);
}

/// Loads `p/main.velt` (with `main`) against the std root `std/` of `t`.
fn load_with_std(t: &Tree, main: &str) -> (Loaded, Diagnostics) {
    let root = t.write("p/main.velt", main);
    let (l, d, _) = load(
        &root,
        LoadOptions {
            std_root: Some(t.path("std")),
            ..Default::default()
        },
    );
    (l, d)
}

#[test]
fn only_files_below_the_std_root_are_std() {
    let t = Tree::new();
    t.write(
        "std/math/index.velt",
        "export function one(): i64 { return 1; }\n",
    );
    t.write(
        "std/escape/index.velt",
        "import { x } from \"../../outside\";\nexport function y() {}\n",
    );
    t.write("outside.velt", "export function x() {}\n");
    // std modules are std; the root and its own modules are not.
    let (l, d) = load_with_std(
        &t,
        "import { one } from \"velt/math\";\nfunction main() {}\n",
    );
    assert!(d.is_empty(), "{:?}", messages(&d));
    let std_flags: Vec<(&str, bool)> = l
        .modules
        .iter()
        .map(|m| (m.path.as_str(), m.is_std))
        .collect();
    assert_eq!(std_flags, [("main", false), ("std/math", true)]);
    // A std module whose relative import leaves the std root.
    let (_, d) = load_with_std(
        &t,
        "import { y } from \"velt/escape\";\nfunction main() {}\n",
    );
    assert_eq!(
        messages(&d),
        ["module `../../outside` resolves to a file outside the standard library"]
    );
    // A user's relative import of a std file.
    let (_, d) = load_with_std(
        &t,
        "import { one } from \"../std/math\";\nfunction main() {}\n",
    );
    assert_eq!(
        messages(&d),
        ["module `../std/math` is a file of the standard library: import it as `velt/math`"]
    );
}

/// `velt/db` was a std module in 0.6.0: its import names the packages that took its place.
#[test]
fn an_import_of_the_removed_db_module_says_where_it_went() {
    let t = Tree::new();
    t.write(
        "std/math/index.velt",
        "export function one(): i64 { return 1; }\n",
    );
    for spec in ["velt/db", "velt/db/read"] {
        let main = format!("import {{ RowError }} from \"{spec}\";\nfunction main() {{}}\n");
        let (_, d) = load_with_std(&t, &main);
        assert_eq!(
            messages(&d),
            [format!(
                "`{spec}` is no longer part of the standard library: each database package reads its own rows"
            )]
        );
        let notes = d[0].notes.join("\n");
        for part in [
            "`velt add velt/db/sqlite`",
            "velt/db/postgres",
            "velt/db/redis",
            "`RowError`",
            "`readRows`",
        ] {
            assert!(notes.contains(part), "{part}: {notes}");
        }
    }
    // A package that exists keeps its own message, and so does a module that never did.
    let (_, d) = load_with_std(
        &t,
        "import { a } from \"velt/db/sqlite\";\nfunction main() {}\n",
    );
    assert!(!messages(&d)[0].contains("no longer"), "{:?}", messages(&d));
    let (_, d) = load_with_std(&t, "import { a } from \"velt/dbx\";\nfunction main() {}\n");
    assert_eq!(messages(&d), ["cannot find module `velt/dbx`"]);
}

/// On Windows, `\` and drive letters would let a `velt/` path leave the std root; the specifier is
/// rejected before any file is looked up.
#[cfg(windows)]
#[test]
fn windows_std_specifiers_cannot_leave_the_std_root() {
    let t = Tree::new();
    t.write(
        "std/math/index.velt",
        "export function one(): i64 { return 1; }\n",
    );
    let evil = t.write("evil.velt", "export function x() {}\n");
    let absolute = evil
        .with_extension("")
        .display()
        .to_string()
        .replace('\\', "/");
    for spec in [
        r"velt/..\evil".to_string(),
        r"velt/..\std\..\evil".to_string(),
        format!("velt/{absolute}"),
    ] {
        // In the source text a `\` is written `\\`.
        let quoted = spec.replace('\\', r"\\");
        let main = format!("import {{ x }} from \"{quoted}\";\nfunction main() {{}}\n");
        let (l, d) = load_with_std(&t, &main);
        assert!(
            messages(&d)
                .iter()
                .any(|m| m.contains("invalid standard library module")),
            "{spec}: {:?}",
            messages(&d)
        );
        assert!(l.modules.iter().all(|m| m.path == "main"), "{spec}");
    }
}

/// The modules asked for of a package come with it: after the program's own, once, and not where the
/// program has none of the package, nor one the package lacks.
#[test]
fn modules_of_a_package_come_with_it() {
    let t = Tree::new();
    t.write("json/src/lib.velt", "export function parse() {}\n");
    t.write(
        "json/src/more/index.velt",
        "import { tok } from \"../lexer\";\n",
    );
    t.write("json/src/lexer.velt", "export function tok() {}\n");
    t.write("yaml/src/more.velt", "");
    let load = |main: &str| {
        let root = t.write("app/src/main.velt", main);
        let of = |name: &str| (name.to_string(), t.path(name));
        let resolver = MapResolver(BTreeMap::from([of("json"), of("yaml")]));
        let asked = [("json", "more"), ("json", "none"), ("yaml", "more")];
        let (l, diags, _) = load(
            &root,
            LoadOptions {
                packages: Some(&resolver),
                package_modules: asked.map(|(p, m)| (p.to_string(), m)).to_vec(),
                ..LoadOptions::default()
            },
        );
        assert!(diags.is_empty(), "{:?}", messages(&diags));
        l
    };
    let with = load("import { parse } from \"json\";\n");
    let all = ["main", "json", "json/more", "json/lexer"];
    assert_eq!(paths(&with), all);
    assert_eq!(imports(&with, "json"), []);
    let both = load("import { parse } from \"json\";\nimport \"json/more\";\n");
    assert_eq!(paths(&both), all);
    assert_eq!(paths(&load("const x = 1;\n")), ["main"]);
}

#[test]
fn extra_roots_load_once_after_the_root_program() {
    let t = Tree::new();
    let root = t.write(
        "pkg/src/main.velt",
        "import { a } from \"./a\";\nfunction main() {}\n",
    );
    let a = t.write("pkg/src/a.velt", "export function a() {}\n");
    let lib = t.write(
        "pkg/src/lib.velt",
        "import { a } from \"./a\";\nimport { h } from \"./util/h\";\n",
    );
    t.write("pkg/src/util/h.velt", "export function h() {}\n");
    let test = t.write(
        "pkg/tests/lib.test.velt",
        "import { h } from \"../src/util/h\";\n",
    );
    let main = t.write("pkg/tests/main.velt", "");
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let extra = [a, lib, test, root.clone(), main];
    let opts = LoadOptions {
        extra_roots: &extra,
        ..LoadOptions::default()
    };
    let l = load_program(&mut sm, &root, opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(
        paths(&l),
        [
            "main",
            "a",
            "lib",
            "util/h",
            "../tests/lib.test",
            "../tests/main"
        ]
    );
    assert_eq!(imports(&l, "../tests/lib.test")[0].1, "util/h");
}

#[test]
fn extra_roots_with_taken_or_reserved_paths_get_fallback_names() {
    let t = Tree::new();
    t.write("package.velt", "");
    let root = t.write("src/app.velt", "function main() {}\n");
    let main = t.write("src/main.velt", "");
    let std = t.write("src/std/x.velt", "");
    let b = t.write(
        "src/b.velt",
        "import { f } from \"./main\";\nimport { g } from \"./main/index\";\n",
    );
    t.write("src/main/index.velt", "");
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let extra = [main.clone(), std, b];
    let opts = LoadOptions {
        extra_roots: &extra,
        ..LoadOptions::default()
    };
    let l = load_program(&mut sm, &root, opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{:?}", messages(&diags));
    assert_eq!(paths(&l), ["main", "#main", "#std/x", "b", "#main#2"]);
    // The relative import finds the extra root by its file, under its fallback name.
    let b_imports: Vec<String> = imports(&l, "b").into_iter().map(|(_, p)| p).collect();
    assert_eq!(b_imports, ["#main", "#main#2"]);
    // Diagnostics show the file, not the name.
    assert_eq!(sm.get(l.modules[1].file).path, main);
}

#[test]
fn unreadable_extra_roots_are_reported_in_their_file() {
    let t = Tree::new();
    t.write("package.velt", "");
    let root = t.write("src/main.velt", "function main() {}\n");
    let gone = t.path("src/gone.velt");
    let mut sm = SourceMap::new();
    let mut diags = vec![];
    let extra = [gone.clone()];
    let opts = LoadOptions {
        extra_roots: &extra,
        ..LoadOptions::default()
    };
    let l = load_program(&mut sm, &root, opts, &mut diags).unwrap();
    assert_eq!(paths(&l), ["main"]);
    let msgs = messages(&diags);
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(
        msgs[0].starts_with("cannot read `src/gone.velt`: "),
        "{msgs:?}"
    );
    let span = diags[0].labels[0].span;
    assert_eq!(sm.get(span.file).path, gone);
}

#[test]
fn npm_workspace_packages_load_from_their_sources() {
    let t = Tree::new();
    t.write("pnpm-workspace.yaml", "packages:\n  - packages/*\n");
    t.write(
        "packages/reactivity/package.json",
        r#"{ "name": "@sigx/reactivity", "exports": {
            ".": { "types": "./dist/index.d.ts", "import": "./dist/index.js" },
            "./internals": { "types": "./dist/internals.d.ts", "import": "./dist/internals.js" } } }"#,
    );
    t.write(
        "packages/reactivity/src/index.ts",
        "import { track } from \"./internals.js\";\nexport function signal(): void { track(); }\n",
    );
    t.write(
        "packages/reactivity/src/internals.ts",
        "export function track(): void {}\n",
    );
    t.write("packages/json/src/lib.velt", "export function parse() {}\n");
    t.write(
        "packages/json/package.json",
        r#"{ "name": "json", "main": "./dist/x.js" }"#,
    );
    let root = t.write(
        "packages/app/src/main.ts",
        "import { signal } from \"@sigx/reactivity\";\nimport { track } from \"@sigx/reactivity/internals\";\nimport { parse } from \"json\";\nimport { x } from \"@sigx/reactivity/nope\";\nimport { y } from \"@sigx/missing\";\nfunction main() {}\n",
    );
    // `json` is a Velt dependency of the importer: it wins over the workspace's npm package.
    let resolver = MapResolver(BTreeMap::from([(
        "json".to_string(),
        t.path("packages/json"),
    )]));
    let (l, diags, _) = load(
        &root,
        LoadOptions {
            packages: Some(&resolver),
            ..Default::default()
        },
    );
    assert_eq!(
        paths(&l),
        [
            "main",
            "../../reactivity/src",
            "../../reactivity/src/internals",
            "json"
        ]
    );
    assert_eq!(
        messages(&diags),
        [
            "package `@sigx/reactivity` does not export `./nope` (`exports` in its package.json)",
            "package `@sigx/missing` is not a dependency, and no npm package of that name was found (add it to `dependencies` with a `path`, or install it into `node_modules`)",
        ]
    );
}

#[test]
fn ambient_constants_without_a_define_are_errors_only_when_used() {
    let t = Tree::new();
    t.write("lib/package.json", r#"{ "name": "lib" }"#);
    t.write(
        "lib/src/env.d.ts",
        "declare const __DEV__: boolean;\ndeclare module 'x' { }\n",
    );
    // Declared and named in a string, never used as a value: no error.
    let root = t.write(
        "lib/src/main.ts",
        "declare global {\n  var __HOOK__: number;\n}\nconst KEY: string = \"__HOOK__\";\nfunction main(): void {\n  if (__DEV__) {\n    console.log(KEY);\n  }\n}\n",
    );
    let (_, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(
        messages(&diags),
        ["`__DEV__` is declared here but has no value"]
    );
}

#[test]
fn ambient_declarations_of_modules_are_not_global() {
    // #1091 review: `export declare const` (and any `declare const` of a file with imports or
    // exports) belongs to its module; a local of the same name elsewhere is no use of it.
    let t = Tree::new();
    t.write("lib/package.json", r#"{ "name": "lib" }"#);
    t.write(
        "lib/index.d.ts",
        "export declare const version: string;\nexport declare function label(): string;\n",
    );
    t.write(
        "lib/src/env.d.ts",
        "declare const MISSING: number;\ndeclare const FLAG: boolean;\n",
    );
    t.write(
        "lib/src/own.ts",
        "declare const LOCAL: number;\nexport function own(): number {\n  return LOCAL;\n}\n",
    );
    // A script (no imports or exports) whose top-level `const` declares the name itself.
    let root = t.write(
        "lib/src/main.ts",
        "const MISSING: number = 3;\nfunction named(): string {\n  const version = \"local\";\n  return version;\n}\nconsole.log(MISSING);\nconsole.log(named());\nconsole.log(FLAG ? 1 : 2);\n",
    );
    let (_, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(
        messages(&diags),
        ["`FLAG` is declared here but has no value"]
    );
    // A module's own ambient declaration is checked against its own uses.
    let root = t.write(
        "lib/src/main.ts",
        "import { own } from \"./own\";\nconsole.log(own());\n",
    );
    let (_, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(
        messages(&diags),
        ["`LOCAL` is declared here but has no value"]
    );
}

#[test]
fn declare_global_in_a_declaration_file_gives_variables_and_keeps_interfaces() {
    // `declare global` is parsed once (`parse_augment`): its interfaces are an augmentation,
    // its variables ambient declarations, read from a package's `.d.ts` too.
    let t = Tree::new();
    t.write("lib/package.json", r#"{ "name": "lib" }"#);
    t.write(
        "lib/src/globals.d.ts",
        "export {};\ndeclare global {\n  var __HOOK__: number;\n  interface Hooks {\n    a: number;\n  }\n}\n",
    );
    let root = t.write(
        "lib/src/main.ts",
        "export {};\ndeclare global {\n  var __OTHER__: string;\n  interface Window {\n    x: number;\n  }\n}\nconsole.log(__HOOK__);\n",
    );
    let (_, diags, _) = load(&root, LoadOptions::default());
    assert_eq!(
        messages(&diags),
        ["`__HOOK__` is declared here but has no value"]
    );
}

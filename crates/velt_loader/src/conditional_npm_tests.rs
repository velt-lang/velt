//! `#name`s of npm packages: resolved through their own `package.json` `imports`, as in Node.

use super::{graph, io_package, map, opts, IO};
use crate::tests::{load, messages, paths, Tree};

/// An npm package's `#name` resolves through its own `package.json` `imports`, as in Node, never
/// through the map of the Velt package around it.
#[test]
fn an_npm_package_resolves_its_own_names() {
    let t = Tree::new();
    t.write(
        "app/src/util.velt",
        "export function u(): i64 { return 1; }\n",
    );
    t.write(
        "app/node_modules/foo/package.json",
        r##"{ "name": "foo", "exports": "./dist/index.js", "imports": { "#util": "./dist/util.js", "#dep": "other-package" } }"##,
    );
    t.write(
        "app/node_modules/foo/src/index.ts",
        "import { u } from \"#util\";\nexport function f(): number { return u(); }\n",
    );
    t.write(
        "app/node_modules/foo/src/util.ts",
        "export function u(): number { return 2; }\n",
    );
    let root = t.write(
        "app/src/main.velt",
        "import { f } from \"foo\";\nimport { u } from \"#util\";\nfunction main() { f(); u(); }\n",
    );
    let g = graph(&t, map(&[("#util", &[("default", "./src/util.velt")])]));
    let (l, d, _) = load(&root, opts(&g, "aarch64-apple-darwin"));
    assert!(d.is_empty(), "{:?}", messages(&d));
    let files: Vec<String> = l.modules.iter().map(|m| m.path.clone()).collect();
    assert!(
        files.iter().any(|p| p.ends_with("foo/src/util")),
        "{files:?}"
    );
    assert!(files.iter().any(|p| p == "util"), "{files:?}");
    // A name the npm package does not define is its error, not a lookup in app's map.
    t.write(
        "app/node_modules/foo/src/index.ts",
        "import { u } from \"#dep\";\nexport function f(): number { return 1; }\n",
    );
    let (_, d, _) = load(&root, opts(&g, "aarch64-apple-darwin"));
    assert_eq!(
        messages(&d),
        ["npm package `foo` maps `#dep` to the package `other-package` (`imports` in its package.json), which Velt does not follow"]
    );
}

/// A Velt program at the root of an npm workspace (sigx's layout): a workspace package below it
/// (`pnpm-workspace.yaml` `packages/*`, or a `workspaces` field) resolves its own `#name`s through
/// its `package.json`, as Node does, whether or not it names itself.
#[test]
fn a_workspace_package_resolves_its_own_names() {
    for (named, listing) in [(true, "pnpm"), (false, "pnpm"), (false, "npm")] {
        let t = Tree::new();
        t.write(
            "app/src/util.velt",
            "export function u(): string { return \"app\"; }\n",
        );
        match listing {
            "pnpm" => t.write("app/pnpm-workspace.yaml", "packages:\n  - packages/*\n"),
            _ => t.write(
                "app/package.json",
                r#"{ "private": true, "workspaces": ["packages/*"] }"#,
            ),
        };
        let name = if named {
            r#""name": "foo", "exports": "./dist/index.js", "#
        } else {
            ""
        };
        t.write(
            "app/packages/foo/package.json",
            &format!(r##"{{ {name}"imports": {{ "#util": "./dist/util.js" }} }}"##),
        );
        t.write(
            "app/packages/foo/src/index.ts",
            "import { u } from \"#util\";\nexport function f(): number { return u(); }\n",
        );
        t.write(
            "app/packages/foo/src/util.ts",
            "export function u(): number { return 2; }\n",
        );
        let root = t.write(
            "app/src/main.velt",
            "import { f } from \"../packages/foo/src/index\";\nimport { u } from \"#util\";\nfunction main() { f(); u(); }\n",
        );
        let g = graph(&t, map(&[("#util", &[("default", "./src/util.velt")])]));
        let (l, d, _) = load(&root, opts(&g, "aarch64-apple-darwin"));
        assert!(d.is_empty(), "{named} {listing}: {:?}", messages(&d));
        let files: Vec<&str> = paths(&l);
        assert!(
            files.iter().any(|p| p.ends_with("foo/src/util")),
            "{named} {listing}: {files:?}"
        );
        assert!(files.contains(&"util"), "{files:?}");
    }
}

/// An npm package's `imports` entry with a `velt` condition gives a Velt build that target, and
/// Node the one it matches, wherever `velt` is written in the entry (sigx's `#escape-html`: Velt's
/// own escaper in a Velt build, the portable one under Node). Both for a package in
/// `node_modules` and for a workspace package of the program's own tree.
#[test]
fn an_npm_imports_velt_condition_picks_the_velt_target() {
    let orders = [
        r#"{ "velt": "./src/escape.velt.ts", "default": "./src/escape.ts" }"#,
        r#"{ "node": "./src/escape.ts", "velt": "./src/escape.velt.ts", "default": "./src/escape.ts" }"#,
    ];
    for (dir, import) in [
        ("app/node_modules/foo", "foo"),
        ("app/packages/foo", "../packages/foo/src/index"),
    ] {
        for entry in orders {
            let t = Tree::new();
            t.write("app/pnpm-workspace.yaml", "packages:\n  - packages/*\n");
            t.write(
                &format!("{dir}/package.json"),
                &format!(
                    r##"{{ "name": "foo", "exports": {{ ".": {{ "velt": "./src/index.ts", "default": "./dist/index.js" }} }}, "imports": {{ "#escape": {entry} }} }}"##
                ),
            );
            t.write(
                &format!("{dir}/src/index.ts"),
                "import { esc } from \"#escape\";\nexport function f(): string { return esc(\"a\"); }\n",
            );
            t.write(
                &format!("{dir}/src/escape.ts"),
                "export function esc(s: string): string { return s; }\n",
            );
            t.write(
                &format!("{dir}/src/escape.velt.ts"),
                "export function esc(s: string): string { return s + \"!\"; }\n",
            );
            let root = t.write(
                "app/src/main.velt",
                &format!("import {{ f }} from \"{import}\";\nfunction main() {{ f(); }}\n"),
            );
            let g = graph(&t, map(&[]));
            let (l, d, _) = load(&root, opts(&g, "x86_64-unknown-linux-gnu"));
            assert!(d.is_empty(), "{dir} {entry}: {:?}", messages(&d));
            let files: Vec<&str> = paths(&l);
            assert!(
                files.iter().any(|p| p.ends_with("foo/src/escape.velt")),
                "{dir} {entry}: {files:?}"
            );
            assert!(
                !files.iter().any(|p| p.ends_with("foo/src/escape")),
                "{dir} {entry}: {files:?}"
            );
        }
    }
}

/// A file under a nameless folder `package.json` inside a workspace npm package belongs to that
/// package: its `#name`s are the npm package's business (Node: the folder file is its scope,
/// with no `imports`, so an error), never the Velt root's map.
#[test]
fn a_folder_package_json_inside_an_npm_package_is_not_the_velt_package() {
    let t = Tree::new();
    t.write(
        "app/src/util.velt",
        "export function u(): string { return \"app\"; }\n",
    );
    t.write("app/pnpm-workspace.yaml", "packages:\n  - packages/*\n");
    t.write(
        "app/packages/foo/package.json",
        r##"{ "name": "foo", "exports": "./dist/index.js", "imports": { "#util": "./dist/util.js" } }"##,
    );
    t.write(
        "app/packages/foo/src/esm/package.json",
        r#"{ "type": "module" }"#,
    );
    t.write(
        "app/packages/foo/src/esm/inner.ts",
        "import { u } from \"#util\";\nexport function v(): number { return u(); }\n",
    );
    let root = t.write(
        "app/src/main.velt",
        "import { v } from \"../packages/foo/src/esm/inner\";\nfunction main() { v(); }\n",
    );
    let g = graph(&t, map(&[("#util", &[("default", "./src/util.velt")])]));
    let (_, d, _) = load(&root, opts(&g, "aarch64-apple-darwin"));
    assert_eq!(d.len(), 1, "{:?}", messages(&d));
    assert!(
        d[0].message.contains("does not define `#util`"),
        "{}",
        d[0].message
    );
}

/// A `package.json` inside a Velt package that is not an npm package's (a folder's
/// `{ "type": "module" }`, the root's for TypeScript tools) leaves its files' `#name`s to
/// `package.velt`.
#[test]
fn a_package_json_in_a_velt_package_is_not_an_npm_scope() {
    let t = Tree::new();
    let root = io_package(&t);
    t.write("app/package.json", r#"{ "name": "app", "type": "module" }"#);
    t.write("app/src/sub/package.json", r#"{ "type": "module" }"#);
    t.write(
        "app/src/sub/w.velt",
        "import { name } from \"#io\";\nexport function w(): string { return name(); }\n",
    );
    t.write(
        "app/src/main.velt",
        "import { name } from \"#io\";\nimport { w } from \"./sub/w\";\nfunction main() { name(); w(); }\n",
    );
    let g = graph(&t, map(&[("#io", IO)]));
    let (l, d, _) = load(&root, opts(&g, "aarch64-apple-darwin"));
    assert!(d.is_empty(), "{:?}", messages(&d));
    assert!(paths(&l).contains(&"io/native"), "{:?}", paths(&l));
}

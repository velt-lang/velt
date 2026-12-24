//! npm packages compiled from their TypeScript sources, end to end through the `velt` binary:
//! a pnpm workspace laid out like signalxjs/core (scoped packages whose `package.json`
//! `exports` point at `dist/`, sources in `src/`, an `env.d.ts` declaring `__DEV__`), an app
//! with a scoped name whose `package.velt` has no `paths` and sets `define`.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn velt(cwd: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(cwd)
        .env("VELT_HOME", cwd.join("../../home"))
        .env("VELT_REGISTRY", cwd.join("../../home/registry"))
        .env_remove("VELT_LAUNCHER")
        .output()
        .unwrap()
}

const APP_MANIFEST: &str = r#"import type { Package } from "velt/package";

export const pkg: Package = {
  name: "@demo/app",
  version: "0.1.0",
  entry: "src/main.ts",
  define: { __DEV__: "false", __VERSION__: "\"1.2.3\"" },
};
"#;

fn workspace(root: &Path) {
    write(
        root,
        "package.json",
        r#"{ "name": "demo", "private": true }"#,
    );
    write(
        root,
        "pnpm-workspace.yaml",
        "packages:\n  - packages/*\n  - apps/*\n",
    );
    write(
        root,
        "packages/reactivity/package.json",
        r#"{
  "name": "@demo/reactivity",
  "type": "module",
  "main": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    ".": { "types": "./dist/index.d.ts", "development": "./dist/index.js", "production": "./dist/index.prod.js", "import": "./dist/index.js" },
    "./internals": { "types": "./dist/internals.d.ts", "import": "./dist/internals.js" }
  }
}"#,
    );
    write(
        root,
        "packages/reactivity/src/env.d.ts",
        "/** Replaced at build time. */\ndeclare const __DEV__: boolean;\ndeclare const __VERSION__: string;\n",
    );
    write(
        root,
        "packages/reactivity/src/index.ts",
        "import { warn } from \"./internals.js\";\n\nexport function describe(): string {\n  if (__DEV__) {\n    warn(\"dev build\");\n    return \"dev\";\n  }\n  return \"prod \" + __VERSION__;\n}\n",
    );
    write(
        root,
        "packages/reactivity/src/internals.ts",
        "export function warn(message: string): void {\n  console.log(\"warn: \" + message);\n}\n\nexport const LIMIT: number = 3;\n",
    );
    // A package whose server build is chosen by condition: `browser` names a DOM-only file.
    write(
        root,
        "packages/platform/package.json",
        r#"{ "name": "@demo/platform", "exports": { ".": { "browser": "./src/dom.ts", "node": "./src/server.ts", "default": "./src/dom.ts" } } }"#,
    );
    write(
        root,
        "packages/platform/src/server.ts",
        "export function where(): string {\n  return \"server\";\n}\n",
    );
    write(
        root,
        "packages/platform/src/dom.ts",
        "export function where(): string {\n  return document.title;\n}\n",
    );
    write(root, "apps/web/package.json", r#"{ "name": "@demo/web" }"#);
    write(root, "apps/web/package.velt", APP_MANIFEST);
    write(
        root,
        "apps/web/src/main.ts",
        "import { describe } from \"@demo/reactivity\";\nimport { LIMIT } from \"@demo/reactivity/internals\";\nimport { where } from \"@demo/platform\";\n\nconsole.log(describe());\nconsole.log(LIMIT);\nconsole.log(where());\n",
    );
}

#[test]
fn workspace_packages_compile_from_source_with_defines() {
    let tmp = test_dir::TestDir::new();
    let root = tmp.path();
    workspace(root);
    let app = root.join("apps/web");

    let out = velt(&app, &["run"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "velt run failed:\n{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "prod 1.2.3\n3\nserver\n"
    );

    // With `__DEV__` true the dev branch runs.
    let dev = APP_MANIFEST.replace("__DEV__: \"false\"", "__DEV__: \"true\"");
    write(root, "apps/web/package.velt", &dev);
    let out = velt(&app, &["run"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "warn: dev build\ndev\n3\nserver\n"
    );

    // Without a define, the declaration says what to add.
    let none = APP_MANIFEST.replace("__DEV__: \"false\", ", "");
    write(root, "apps/web/package.velt", &none);
    let out = velt(&app, &["check"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("`__DEV__` is declared here but has no value")
            && stderr.contains("`define: { __DEV__: \"false\" }` in package.velt"),
        "{stderr}"
    );

    // A subpath the package does not export.
    write(root, "apps/web/package.velt", APP_MANIFEST);
    write(
        root,
        "apps/web/src/main.ts",
        "import { x } from \"@demo/reactivity/src/index\";\n",
    );
    let out = velt(&app, &["check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "package `@demo/reactivity` does not export `./src/index` (`exports` in its package.json)"
        ),
        "{stderr}"
    );
}

/// `define` replaces only the references nothing in scope declares (as esbuild's `define`,
/// whose output for this program is the expected one), and an `export declare const` of a
/// package's `index.d.ts` is that module's, not a global the app's own `version` must define.
#[test]
fn define_leaves_the_programs_own_names_alone() {
    let tmp = test_dir::TestDir::new();
    let root = tmp.path();
    write(
        root,
        "app/package.velt",
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"scoped\",\n  version: \"0.1.0\",\n  entry: \"src/main.ts\",\n  define: { __DEV__: \"false\" },\n};\n",
    );
    write(
        root,
        "app/src/e2.ts",
        "export const __DEV__: boolean = true;\n",
    );
    write(
        root,
        "app/src/other.ts",
        "import { __DEV__ } from \"./e2\";\n\nexport function fromImport(): boolean {\n  return __DEV__;\n}\n",
    );
    write(
        root,
        "app/node_modules/versioned/package.json",
        r#"{ "name": "versioned", "exports": { ".": { "types": "./index.d.ts", "import": "./dist/index.js" } } }"#,
    );
    write(
        root,
        "app/node_modules/versioned/index.d.ts",
        "export declare const version: string;\nexport declare function label(): string;\n",
    );
    write(
        root,
        "app/node_modules/versioned/src/index.ts",
        "export function label(): string {\n  return \"versioned\";\n}\n",
    );
    // `types` written first does not pick another source than the build Node loads (#1091).
    write(
        root,
        "app/node_modules/cond/package.json",
        r#"{ "name": "cond", "exports": { ".": { "types": "./dist/index.d.ts", "node": "./dist/index.node.js", "default": "./dist/index.js" } } }"#,
    );
    write(
        root,
        "app/node_modules/cond/src/index.ts",
        "export function side(): string {\n  return \"client\";\n}\n",
    );
    write(
        root,
        "app/node_modules/cond/src/index.node.ts",
        "export function side(): string {\n  return \"server\";\n}\n",
    );
    write(
        root,
        "app/src/main.ts",
        r#"import { fromImport } from "./other";
import { label } from "versioned";
import { side } from "cond";

declare const __DEV__: boolean;
const typed: typeof __DEV__ = true;

function f(__DEV__: boolean): boolean {
  return __DEV__;
}

function local(): boolean {
  const __DEV__ = true;
  return __DEV__;
}

function named(): string {
  const version = "local";
  return version;
}

console.log(f(true));
console.log(local());
console.log(fromImport());
for (const __DEV__ of [1, 2]) {
  console.log(__DEV__);
}
const o = { __DEV__ };
console.log(o.__DEV__);
console.log(__DEV__);
console.log(named() + " " + label());
console.log(side() + " " + typed + " " + __DEV__);
"#,
    );
    let out = velt(&root.join("app"), &["run"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "velt run failed:\n{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "true\ntrue\ntrue\n1\n2\nfalse\nfalse\nlocal versioned\nserver true false\n"
    );
}

/// An app with the npm package `greet` in `node_modules`, and a Velt package of that name beside it.
fn greeting(root: &Path, main: &str, dependencies: &str) {
    let manifest = |name: &str, more: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"{name}\",\n  version: \"0.1.0\",\n{more}}};\n"
        )
    };
    let more = format!("  entry: \"{main}\",\n  dependencies: {{ {dependencies} }},\n");
    write(root, "apps/web/package.velt", &manifest("web", &more));
    write(
        root,
        &format!("apps/web/{main}"),
        "import { hello } from \"greet\";\nimport { bye } from \"greet/parting\";\n\nfunction main() {\n  console.log(hello());\n  console.log(bye());\n}\n\nmain();\n",
    );
    write(
        root,
        "apps/web/node_modules/greet/package.json",
        r#"{ "name": "greet", "exports": { ".": "./index.ts", "./parting": "./parting.ts" } }"#,
    );
    write(
        root,
        "apps/web/node_modules/greet/index.ts",
        "export function hello(): string {\n  return \"npm hello\";\n}\n",
    );
    write(
        root,
        "apps/web/node_modules/greet/parting.ts",
        "export function bye(): string {\n  return \"npm bye\";\n}\n",
    );
    write(root, "greet/package.velt", &manifest("greet", ""));
    write(
        root,
        "greet/src/lib.velt",
        "export function hello(): string {\n  return \"velt hello\";\n}\n",
    );
    write(
        root,
        "greet/src/parting.velt",
        "export function bye(): string {\n  return \"velt bye\";\n}\n",
    );
}

/// What `velt run` in the app prints, and what it says.
fn run_app(root: &Path) -> (String, String) {
    let o = velt(&root.join("apps/web"), &["run"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{err}");
    let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    (out, err)
}

/// A `.ts` file with npm imports goes on working when it is renamed to `.velt` (#6262).
#[test]
fn npm_imports_are_the_same_in_a_renamed_file() {
    for main in ["src/main.ts", "src/main.velt"] {
        let tmp = test_dir::TestDir::new();
        greeting(tmp.path(), main, "");
        if main.ends_with(".velt") {
            // A Velt program calls `main` itself.
            let file = tmp.path().join("apps/web").join(main);
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace("\nmain();\n", "")).unwrap();
        }
        let (out, err) = run_app(tmp.path());
        assert_eq!(out, "npm hello\nnpm bye\n", "{main}");
        assert!(!err.contains("warning"), "{main}: {err}");
    }
}

/// A Velt dependency wins over an npm package that has the same module, and the compiler says so,
/// once (#2619).
#[test]
fn a_dependency_wins_over_an_npm_package_with_a_warning() {
    let tmp = test_dir::TestDir::new();
    let root = tmp.path();
    greeting(root, "src/main.velt", "greet: { path: \"../../greet\" }");
    let file = root.join("apps/web/src/main.velt");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\nmain();\n", "")).unwrap();
    let (out, err) = run_app(root);
    assert_eq!(out, "velt hello\nvelt bye\n");
    let said = "`greet` comes from the dependency `greet` in package.velt; the npm package at `";
    assert_eq!(err.matches(said).count(), 1, "{err}");
    assert_eq!(err.matches("is not used").count(), 1, "{err}");
    // The Velt package's own directory, with a `package.json` too, is no other package.
    std::fs::remove_dir_all(root.join("apps/web/node_modules")).unwrap();
    write(
        root,
        "package.json",
        r#"{ "name": "all", "workspaces": ["greet", "apps/*"] }"#,
    );
    write(
        root,
        "greet/package.json",
        r#"{ "name": "greet", "main": "./src/lib.velt" }"#,
    );
    let (out, err) = run_app(root);
    assert_eq!(out, "velt hello\nvelt bye\n");
    assert!(!err.contains("is not used"), "{err}");
}

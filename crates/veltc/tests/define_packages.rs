//! `define` of a dependency, end to end through the `velt` binary: a module is read with its own
//! package's `define`, and the program's laid over it. So a dependency brings the values its code
//! needs, the program decides where both name one, one dependency never sees another's, and the
//! program gets no name from a dependency.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn velt(root: &Path, app: &str, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(root.join(app))
        .env("VELT_HOME", root.join("home"))
        .env("VELT_REGISTRY", root.join("home/registry"))
        .env_remove("VELT_LAUNCHER")
        .output()
        .unwrap()
}

fn manifest(name: &str, more: &str) -> String {
    format!(
        "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"{name}\",\n  version: \"0.1.0\",\n{more}}};\n"
    )
}

/// `lib`, which depends on `deep`; each has constants of its own, declared in its `env.d.ts`.
fn packages(root: &Path, lib_define: &str) {
    let more = format!(
        "  define: {{ {lib_define} }},\n  dependencies: {{ deep: {{ path: \"../deep\" }} }},\n"
    );
    write(root, "lib/package.velt", &manifest("lib", &more));
    write(
        root,
        "lib/src/env.d.ts",
        "declare const __DEV__: boolean;\ndeclare const __NAME__: string;\n",
    );
    write(
        root,
        "lib/src/lib.velt",
        "import { depth } from \"deep\";\n\nexport function mode(): string {\n  return __DEV__ ? \"dev\" : \"prod\";\n}\n\nexport function name(): string {\n  return __NAME__;\n}\n\nexport function viaDeep(): number {\n  return depth() + 1;\n}\n",
    );
    write(
        root,
        "deep/package.velt",
        &manifest(
            "deep",
            "  define: { __DEEP__: \"7\", __NAME__: \"\\\"deep\\\"\" },\n",
        ),
    );
    write(
        root,
        "deep/src/env.d.ts",
        "declare const __DEEP__: number;\ndeclare const __NAME__: string;\n",
    );
    write(
        root,
        "deep/src/lib.velt",
        "export function depth(): number {\n  return __DEEP__;\n}\n\nexport function deepName(): string {\n  return __NAME__;\n}\n",
    );
}

/// An app in `dir` with `define` and a `main` that prints `prints`.
fn app(root: &Path, dir: &str, define: &str, prints: &str) {
    let define = match define {
        "" => String::new(),
        d => format!("  define: {{ {d} }},\n"),
    };
    let more = format!(
        "  entry: \"src/main.velt\",\n{define}  dependencies: {{ lib: {{ path: \"../lib\" }}, deep: {{ path: \"../deep\" }} }},\n"
    );
    write(root, &format!("{dir}/package.velt"), &manifest(dir, &more));
    write(
        root,
        &format!("{dir}/src/main.velt"),
        &format!(
            "import {{ mode, name, viaDeep }} from \"lib\";\nimport {{ deepName }} from \"deep\";\n\nfunction main() {{\n  console.log({prints});\n}}\n\nmain();\n"
        ),
    );
}

#[track_caller]
fn runs(root: &Path, app: &str) -> String {
    let o = velt(root, app, &["run"]);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{err}");
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

#[track_caller]
fn refused(root: &Path, app: &str) -> String {
    let o = velt(root, app, &["check"]);
    assert!(!o.status.success(), "the check went through");
    String::from_utf8_lossy(&o.stderr).replace('\\', "/")
}

const ALL: &str = "mode(), name(), viaDeep(), deepName()";

#[test]
fn a_dependency_s_modules_have_its_own_define() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"false\", __NAME__: \"\\\"lib\\\"\"");
    // The app defines nothing: each package's code has its own values, `deep` too, which only
    // `lib` and the app depend on, and each its own `__NAME__`.
    app(root, "web", "", ALL);
    assert_eq!(runs(root, "web"), "prod lib 8 deep\n");
}

#[test]
fn the_program_s_define_is_laid_over_a_dependency_s() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"false\", __NAME__: \"\\\"lib\\\"\"");
    app(root, "web", "__DEV__: \"true\", __DEEP__: \"40\"", ALL);
    assert_eq!(runs(root, "web"), "dev lib 41 deep\n");
    // One name in both dependencies, which the program gives once for all.
    app(root, "web", "__NAME__: \"\\\"app\\\"\"", ALL);
    assert_eq!(runs(root, "web"), "prod app 8 app\n");
}

#[test]
fn the_program_gets_no_name_from_a_dependency() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"false\", __NAME__: \"\\\"lib\\\"\"");
    // `__NAME__` is global by the packages' declaration files, and both give it a value: for
    // their own modules.
    app(root, "web", "", "mode(), __NAME__");
    write(
        root,
        "web/src/env.d.ts",
        "declare const __NAME__: string;\n",
    );
    let said = refused(root, "web");
    assert!(
        said.contains("`__NAME__` is declared here but has no value"),
        "{said}"
    );
    app(
        root,
        "web",
        "__NAME__: \"\\\"mine\\\"\"",
        "mode(), __NAME__, name()",
    );
    assert_eq!(runs(root, "web"), "prod mine mine\n");
}

#[test]
fn one_dependency_never_sees_another_s_define() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    // `lib` has no `__NAME__` of its own; `deep`, which it depends on, has one.
    packages(root, "__DEV__: \"false\"");
    app(root, "web", "", "mode(), viaDeep(), deepName()");
    let said = refused(root, "web");
    assert!(
        said.contains("`__NAME__` is declared here but has no value"),
        "{said}"
    );
    assert!(said.contains("lib/src/env.d.ts"), "{said}");
}

/// What a dependency gives a name counted for nothing once, so a program that did with that is not refused now: a
/// value of another type is a warning where no module of the dependency reads the name, or the program's value is laid over it.
#[test]
fn a_define_of_another_type_that_does_no_harm_is_a_warning() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"\\\"yes\\\"\", __NAME__: \"\\\"lib\\\"\"");
    // A comment and a name of its own aren't the constant.
    write(
        root,
        "lib/src/lib.velt",
        "// __DEV__ is read nowhere\nexport function mode(): string {\n  const __DEV__ = 1;\n  return `mode ${__DEV__}`;\n}\nexport function name(): string {\n  return __NAME__;\n}\nexport function viaDeep(): number {\n  return 1;\n}\n",
    );
    app(root, "web", "", ALL);
    let o = velt(root, "web", &["check"]);
    let said = String::from_utf8_lossy(&o.stderr);
    let told = "warning: `__DEV__` is declared `boolean` in the package `lib`, but its own `define` is `\"yes\"`, a string";
    assert!(o.status.success() && said.contains(told), "{said}");
    assert_eq!(runs(root, "web"), "mode 1 lib 1 deep\n");
    // The program's value of one package's type, for a name that another declares otherwise.
    packages(root, "__DEV__: \"false\"");
    write(
        root,
        "deep/src/env.d.ts",
        "declare const __DEEP__: number;\ndeclare const __NAME__: number;\n",
    );
    app(root, "web", "__NAME__: \"\\\"app\\\"\"", ALL);
    let o = velt(root, "web", &["check"]);
    let said = String::from_utf8_lossy(&o.stderr);
    let told = "warning: `__NAME__` is declared `number` in the package `deep`, but the program's `define` is `\"app\"`, a string";
    assert!(o.status.success() && said.contains(told), "{said}");
    assert_eq!(runs(root, "web"), "prod app 8 app\n");
}

#[test]
fn a_define_of_another_type_than_declared_is_an_error_in_a_dependency_too() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"\\\"yes\\\"\", __NAME__: \"\\\"lib\\\"\"");
    app(root, "web", "", ALL);
    let said = refused(root, "web");
    assert!(
        said.contains("`__DEV__` is declared `boolean`, but its `define` in package.velt is"),
        "{said}"
    );
}

/// Each package declares a name for its own modules: one's `string` is another's `number`, each with
/// a value of its type, and a value of another type is said at the declaration it is against.
#[test]
fn two_dependencies_give_one_name_different_types() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    packages(root, "__DEV__: \"false\", __NAME__: \"\\\"lib\\\"\"");
    let deep = |define: &str| {
        write(
            root,
            "deep/package.velt",
            &manifest(
                "deep",
                &format!("  define: {{ __DEEP__: \"7\", __NAME__: {define} }},\n"),
            ),
        );
    };
    write(
        root,
        "deep/src/env.d.ts",
        "declare const __DEEP__: number;\ndeclare const __NAME__: number;\n",
    );
    write(
        root,
        "deep/src/lib.velt",
        "export function depth(): number {\n  return __DEEP__;\n}\n\nexport function deepName(): number {\n  return __NAME__ + 1;\n}\n",
    );
    deep("\"41\"");
    app(root, "web", "", ALL);
    assert_eq!(runs(root, "web"), "prod lib 8 42\n");
    // The second declaration of the name is looked at too.
    deep("\"\\\"deep\\\"\"");
    let said = refused(root, "web");
    let told =
        "`__NAME__` is declared `number`, but its `define` in package.velt is `\"deep\"`, a string";
    assert!(!said.contains("lib/src/env.d.ts"), "{said}");
    assert!(
        said.contains(told) && said.contains("deep/src/env.d.ts"),
        "{said}"
    );
    // A value the program gives counts for both, and is of one's type alone.
    deep("\"41\"");
    app(root, "web", "__NAME__: \"5\"", ALL);
    let said = refused(root, "web");
    assert!(
        said.contains("`__NAME__` is declared `string`") && said.contains("lib/src/env.d.ts"),
        "{said}"
    );
    assert!(!said.contains("deep/src/env.d.ts"), "{said}");
    // Without one in `deep`, that is said at its own declaration.
    write(
        root,
        "deep/package.velt",
        &manifest("deep", "  define: { __DEEP__: \"7\" },\n"),
    );
    app(root, "web", "", ALL);
    let said = refused(root, "web");
    assert!(
        said.contains("`__NAME__` is declared here but has no value")
            && said.contains("deep/src/env.d.ts")
            && !said.contains("lib/src/env.d.ts"),
        "{said}"
    );
}

/// Two apps with one cache, whose values for the dependency's code differ: each gets its own, in
/// both orders, and a change of either `define` is seen by the next run.
#[test]
fn two_apps_with_one_cache_get_their_own_values() {
    for first in ["dev", "prod"] {
        let made = test_dir::TestDir::new();
        let root = made.path();
        packages(root, "__DEV__: \"false\", __NAME__: \"\\\"lib\\\"\"");
        app(root, "dev", "__DEV__: \"true\"", ALL);
        app(root, "prod", "", ALL);
        let want = |app: &str| match app {
            "dev" => "dev lib 8 deep\n",
            _ => "prod lib 8 deep\n",
        };
        let second = if first == "dev" { "prod" } else { "dev" };
        for app in [first, second, first, second] {
            assert_eq!(runs(root, app), want(app), "{app} after {first} first");
        }
        // The dependency's own value changes: the app that leaves it alone sees it.
        packages(root, "__DEV__: \"true\", __NAME__: \"\\\"other\\\"\"");
        assert_eq!(runs(root, "prod"), "dev other 8 deep\n");
        assert_eq!(runs(root, "dev"), "dev other 8 deep\n");
        // The app's value changes.
        app(root, "dev", "__DEV__: \"false\"", ALL);
        assert_eq!(runs(root, "dev"), "prod other 8 deep\n");
        assert_eq!(runs(root, "prod"), "dev other 8 deep\n");
    }
}

/// The members of a workspace are packages like any other: each is read with its own `define`,
/// and the one that is built lays its own over them.
#[test]
fn the_members_of_a_workspace_have_their_own_define() {
    let made = test_dir::TestDir::new();
    let root = made.path();
    write(
        root,
        "velt.workspace.velt",
        "export const workspace: Workspace = { members: [\"packages/*\", \"apps/*\"] };\n",
    );
    let package = |name: &str, more: &str| {
        format!("export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", {more} }};\n")
    };
    let env = "declare const __DEV__: boolean;\ndeclare const __NAME__: string;\n";
    let code = "export function FUNC(): string {\n  return `${__NAME__} ${__DEV__ ? \"dev\" : \"prod\"}`;\n}\n";
    for (name, define) in [
        (
            "one",
            "define: { __DEV__: \"false\", __NAME__: \"\\\"one\\\"\" }",
        ),
        (
            "two",
            "define: { __DEV__: \"true\", __NAME__: \"\\\"two\\\"\" }",
        ),
    ] {
        let dir = format!("packages/{name}");
        write(root, &format!("{dir}/package.velt"), &package(name, define));
        write(root, &format!("{dir}/src/env.d.ts"), env);
        write(
            root,
            &format!("{dir}/src/lib.velt"),
            &code.replace("FUNC", name),
        );
    }
    let main =
        "import { one } from \"one\";\nimport { two } from \"two\";\nconsole.log(one(), two());\n";
    let dependencies = "dependencies: { one: \"workspace\", two: \"workspace\" }";
    write(
        root,
        "apps/plain/package.velt",
        &package("plain", dependencies),
    );
    write(root, "apps/plain/src/main.velt", main);
    let over = format!("define: {{ __DEV__: \"true\" }}, {dependencies}");
    write(root, "apps/over/package.velt", &package("over", &over));
    write(root, "apps/over/src/main.velt", main);
    assert_eq!(runs(root, "apps/plain"), "one prod two dev\n");
    assert_eq!(runs(root, "apps/over"), "one dev two dev\n");
    assert_eq!(runs(root, "apps/plain"), "one prod two dev\n");
}

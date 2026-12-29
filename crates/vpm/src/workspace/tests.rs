use std::path::{Path, PathBuf};

use super::*;

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

fn env(workspace: &str) -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = relpath::absolute(tmp.path()).join("repo");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join(WORKSPACE_FILE),
        format!("export const workspace: Workspace = {workspace};\n"),
    )
    .unwrap();
    Env { _tmp: tmp, root }
}

fn write_package(dir: &Path, name: &str, fields: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join(MANIFEST_FILE),
        format!(
            "export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", {fields} }};"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.velt"), format!("// {name}\n")).unwrap();
}

impl Env {
    fn member(&self, rel: &str, name: &str, deps: &str) -> PathBuf {
        let dir = self.root.join(rel);
        write_package(&dir, name, &format!("dependencies: {{ {deps} }}"));
        dir
    }
}

#[test]
fn load_checks_members_and_their_manifests() {
    let e = env("{\n  members: [\"packages/*\", \"apps/*\"],\n  velt: \"0.2\",\n}");
    e.member(
        "packages/a",
        "a",
        r#"b: "0.1", json: "workspace", jsno: "workspace""#,
    );
    write_package(
        &e.root.join("packages/b"),
        "b",
        r#"velt: "0.2", registry: "https://r.example.com""#,
    );
    write_package(&e.root.join("packages/b2"), "b", "");
    let err = Workspace::load(&e.root).unwrap_err();
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(
        lines,
        [
            "velt.workspace.velt:2:27: error: `apps/*` matches no package (no directory it names has a package.velt)",
            "packages/b2/package.velt:1:38: error: two members are named `b`: packages/b and this one",
            "packages/a/package.velt:1:80: error: `b` is a member of this workspace; write `b: \"workspace\"`",
            "packages/a/package.velt:1:112: error: `jsno: \"workspace\"`, but no member and no workspace dependency is named `jsno`",
            "packages/a/package.velt:1:93: error: `json: \"workspace\"`, but no member and no workspace dependency is named `json`",
            "packages/b/package.velt:1:67: error: `velt` is set by the workspace (velt.workspace.velt:3); remove it here",
            "packages/b/package.velt:1:84: error: `registry` of a member is the workspace's: move it to velt.workspace.velt",
        ]
    );
}

#[test]
fn unknown_workspace_dependencies_get_a_suggestion() {
    let e = env(r#"{ members: ["*"], dependencies: { json: "1.2" } }"#);
    e.member("a", "a", r#"jsno: "workspace""#);
    let err = Workspace::load(&e.root).unwrap_err();
    assert!(err.ends_with("(did you mean `json`?)"), "{err}");
}

#[test]
fn a_cycle_between_members_is_an_error() {
    let e = env(r#"{ members: ["*"] }"#);
    e.member("a", "a", r#"core: "workspace""#);
    e.member("core", "core", r#"b: "workspace""#);
    e.member("b", "b", r#"a: "workspace""#);
    e.member("leaf", "leaf", r#"a: "workspace""#);
    let err = Workspace::load(&e.root).unwrap_err();
    assert_eq!(
        err,
        "a/package.velt:1:83: error: members depend on each other in a cycle: a → core → b → a"
    );
}

#[test]
fn a_glob_of_another_case_matches_no_member() {
    let e = env(r#"{ members: ["Apps/*"] }"#);
    e.member("apps/a", "a", "");
    let err = Workspace::load(&e.root).unwrap_err();
    assert!(
        err.ends_with("`Apps/*` matches no package (no directory it names has a package.velt)"),
        "{err}"
    );
}

#[test]
fn excluded_and_root_members() {
    let e = env(r#"{ members: [".", "packages/*", "!packages/old"] }"#);
    write_package(&e.root, "root", "");
    e.member("packages/new", "new", "");
    e.member("packages/old", "old", "");
    let ws = Workspace::load(&e.root).unwrap();
    let names: Vec<&str> = ws.members.iter().map(Member::name).collect();
    assert_eq!(names, ["root", "new"]);
    assert_eq!(
        ws.member_at(&e.root.join("packages/new")).unwrap().name(),
        "new"
    );
    assert!(ws.member("old").is_none());
}

#[test]
fn effective_manifests_resolve_workspace_requirements() {
    let e = env(
        r#"{ members: ["*"], velt: "0.2", registry: "https://r.example.com",
             dependencies: { json: "1.2", util: { path: "vendor/util" } } }"#,
    );
    e.member("a", "a", "");
    e.member(
        "b",
        "b",
        r#"a: "workspace", json: "workspace", util: "workspace", log: "0.3""#,
    );
    let ws = Workspace::load(&e.root).unwrap();
    let b = ws.effective_manifest(ws.member("b").unwrap());
    assert_eq!(b.toolchain.as_deref(), Some("0.2"));
    assert_eq!(b.registry.as_deref(), Some("https://r.example.com"));
    let path = |name: &str| b.dependencies[name].path().map(PathBuf::from);
    assert_eq!(path("a"), Some(e.root.join("a")));
    assert_eq!(path("util"), Some(e.root.join("vendor/util")));
    assert_eq!(b.dependencies["json"].version(), Some("1.2"));
    assert_eq!(b.dependencies["log"].version(), Some("0.3"));
}

#[test]
fn find_root_is_the_nearest_workspace_file() {
    let e = env(r#"{ members: ["a"] }"#);
    let a = e.member("a", "a", "");
    assert_eq!(find_root(&a.join("src")), Some(e.root.clone()));
    assert_eq!(find_root(e.root.parent().unwrap()), None);
}

#[test]
fn dev_dependencies_of_members() {
    let e = env(r#"{ members: ["*"], dependencies: { json: "1.2" } }"#);
    // `core`'s tests use `kit`, which is built on `core`: no cycle.
    let dev = r#"devDependencies: { kit: "workspace", json: "workspace" }"#;
    write_package(&e.root.join("core"), "core", dev);
    e.member("kit", "kit", r#"core: "workspace""#);
    let ws = Workspace::load(&e.root).unwrap();
    let core = ws.effective_manifest(ws.member("core").unwrap());
    let kit = core.dev_dependencies["kit"].path().map(PathBuf::from);
    assert_eq!(kit, Some(e.root.join("kit")));
    assert_eq!(core.dev_dependencies["json"].version(), Some("1.2"));
    write_package(
        &e.root.join("core"),
        "core",
        r#"devDependencies: { kit: "1", jsno: "workspace" }"#,
    );
    let err = Workspace::load(&e.root).unwrap_err();
    let errors: Vec<&str> = err.lines().collect();
    assert_eq!(errors.len(), 2, "{err}");
    assert!(errors[0].contains("(did you mean `json`?)"), "{err}");
    assert!(errors[1].contains("write `kit: \"workspace\"`"), "{err}");
}

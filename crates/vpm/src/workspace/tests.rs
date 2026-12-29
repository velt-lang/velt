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

/// `"workspace"` as a member's version is the workspace's number for every reader of its directory, and
/// an error that names both files where there is none.
#[test]
fn a_member_s_version_may_be_the_workspace_s() {
    let e = env(r#"{ members: ["packages/*"], version: "0.7.0" }"#);
    let versioned = |rel: &str, name: &str, version: &str| {
        let dir = e.root.join(rel);
        write_package(&dir, name, "");
        let file = dir.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("0.1.0", version)).unwrap();
        dir
    };
    let a = versioned("packages/a", "a", "workspace");
    let b = versioned("packages/b", "b", "2.0.0");
    let version = |dir: &Path| Manifest::from_dir(dir).map(|m| m.version().to_string());
    assert_eq!(version(&a).as_deref(), Ok("0.7.0"));
    assert_eq!(version(&b).as_deref(), Ok("2.0.0"));
    let installed = Manifest::installed_at(&a).unwrap();
    assert_eq!(installed.package.version, "0.7.0");
    let ws = Workspace::load(&e.root).unwrap();
    let member = ws.member("a").unwrap();
    assert_eq!(ws.effective_manifest(member).package.version, "0.7.0");

    // Not listed, no version there, and no workspace at all.
    let file = e.root.join(WORKSPACE_FILE);
    let other = versioned("tools/c", "c", "workspace");
    let said = |dir: &Path, why: &str| {
        let err = version(dir).unwrap_err();
        let at = format!("{}:1:52: error: ", dir.join(MANIFEST_FILE).display());
        assert_eq!(err, format!("{at}`version` is `\"workspace\"`, but {why}"));
    };
    let not_listed = "does not list this package in its `members`";
    said(&other, &format!("{} {not_listed}", file.display()));
    std::fs::write(
        &file,
        "export const workspace: Workspace = { members: [\"packages/*\"] };\n",
    )
    .unwrap();
    let add = "has no `version`: add one there, or write the version here";
    said(&a, &format!("{} {add}", file.display()));
    let err = Workspace::load(&e.root).unwrap_err();
    assert!(err.contains(add), "{err}");
    std::fs::remove_file(&file).unwrap();
    said(
        &a,
        "no folder above has a velt.workspace.velt: write the version here",
    );

    // What is no version is the workspace's fault.
    std::fs::write(
        &file,
        "export const workspace: Workspace = { members: [\"packages/*\"], version: \"workspace\" };\n",
    )
    .unwrap();
    let err = version(&a).unwrap_err();
    let at = format!("{}:1:73: error: version `workspace`", file.display());
    assert!(err.contains(&at), "{err}");
}

/// A link to a member, as npm's `node_modules` has them, has the version of what it leads to.
#[cfg(unix)]
#[test]
fn a_linked_member_has_its_workspace_s_version() {
    let e = env(r#"{ members: ["a"], version: "0.7.0" }"#);
    let a = e.root.join("a");
    write_package(&a, "a", "");
    let text = std::fs::read_to_string(a.join(MANIFEST_FILE)).unwrap();
    std::fs::write(a.join(MANIFEST_FILE), text.replace("0.1.0", "workspace")).unwrap();
    let modules = e.root.parent().unwrap().join("app/node_modules");
    std::fs::create_dir_all(&modules).unwrap();
    std::os::unix::fs::symlink(&a, modules.join("a")).unwrap();
    let manifest = Manifest::from_dir(&modules.join("a")).unwrap();
    assert_eq!(manifest.package.version, "0.7.0");
}

/// Reached through a link above it, as macOS's `/var` is one, a package's error names the workspace by the
/// path that was given.
#[cfg(unix)]
#[test]
fn an_error_names_both_files_by_the_path_that_was_given() {
    let e = env(r#"{ members: ["a"], version: "0.7.0" }"#);
    let other = e.root.join("other");
    write_package(&other, "other", "");
    let text = std::fs::read_to_string(other.join(MANIFEST_FILE)).unwrap();
    std::fs::write(
        other.join(MANIFEST_FILE),
        text.replace("0.1.0", "workspace"),
    )
    .unwrap();
    let link = e.root.parent().unwrap().join("link");
    std::os::unix::fs::symlink(&e.root, &link).unwrap();
    let err = Manifest::from_dir(&link.join("other")).unwrap_err();
    let file = link.join(WORKSPACE_FILE);
    let why = format!("but {} does not list this package", file.display());
    assert!(err.contains(&why), "{err}");
}

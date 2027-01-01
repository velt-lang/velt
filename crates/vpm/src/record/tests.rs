//! A record is used only while everything it depends on is as it was.

use super::*;

const TARGET: &str = "x86_64-unknown-linux-gnu";

struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    loc: Locations,
}

/// A package `app` with a directory dependency `util` and a registry one `json`, and its record.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let base = crate::relpath::absolute(tmp.path());
    let w = World {
        root: base.join("app"),
        loc: Locations::under(&base.join("home")),
        _tmp: tmp,
    };
    w.package(
        &w.root,
        "app",
        "allowNative: [\"sqlite\"], define: { DEBUG: \"true\" }",
    );
    w.package(&w.util(), "util", "");
    w.package(&w.json(), "json", "paths: { \"@/*\": \"./src/*\" }");
    std::fs::write(w.root.join("velt.lock.json"), "{}").unwrap();
    w.write(|_| {});
    w
}

impl World {
    fn util(&self) -> PathBuf {
        self.root.with_file_name("util")
    }

    fn json(&self) -> PathBuf {
        self.loc.cache.join("json-1.0.0")
    }

    fn package(&self, dir: &Path, name: &str, fields: &str) {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let text = format!(
            "export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\", {fields} }};"
        );
        std::fs::write(dir.join("package.velt"), text).unwrap();
        std::fs::write(dir.join("src/lib.velt"), "export const v = 1;\n").unwrap();
    }

    /// Writes the record of this package as it is now, changed by `edit`.
    fn write(&self, edit: impl FnOnce(&mut serde_json::Value)) {
        let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let inputs: BTreeMap<String, String> = [
            self.root.join("package.velt"),
            self.util().join("package.velt"),
            self.root.join("velt.lock.json"),
        ]
        .iter()
        .map(|p| (text(p), hash_of(p)))
        .collect();
        let package = |name: &str, root: &Path, deps: &[(&str, PathBuf)], fetched: bool| {
            let deps: BTreeMap<&str, String> = deps.iter().map(|(n, d)| (*n, text(d))).collect();
            serde_json::json!({
                "name": name, "root": text(root), "dependencies": deps, "npm": {},
                "fetched": fetched, "checkout": false, "prebuilt": null, "fromSource": null,
            })
        };
        let mut record = serde_json::json!({
            "format": FORMAT,
            "velt": env!("CARGO_PKG_VERSION"),
            "commit": commit(),
            "target": TARGET,
            "registry": text(&self.loc.registry),
            "cache": text(&self.loc.cache),
            "fromSource": "",
            "locked": true,
            "workspace": null,
            "members": [],
            "inputs": inputs,
            "localChoice": "auto",
            "localFound": false,
            "localFiles": [],
            "localLine": null,
            "localShort": null,
            "localManifest": null,
            "warnings": ["`json` 1.0.0 was yanked"],
            "packages": [
                package("app", &self.root, &[("util", self.util()), ("json", self.json())], false),
                package("util", &self.util(), &[], false),
                package("json", &self.json(), &[], true),
            ],
            "trees": [{
                "kind": "package",
                "dir": text(&self.json()),
                "checksum": crate::contents::checksum(&self.json()).unwrap(),
                "fetchedAt": text(&self.json()),
            }],
        });
        edit(&mut record);
        let file = record_file(&self.root, Some(TARGET));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, record.to_string()).unwrap();
    }

    fn read(&self) -> Option<Opened> {
        self.read_with(false)
    }

    fn read_with(&self, locked: bool) -> Option<Opened> {
        let target = Some(TARGET);
        read(&self.root, OpenOptions { target, locked }, &self.loc)
    }
}

#[test]
fn a_current_record_is_the_graph() {
    let w = world();
    let opened = w.read().unwrap();
    assert_eq!(opened.warnings, ["`json` 1.0.0 was yanked"]);
    let packages = opened.graph.packages();
    let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["app", "util", "json"]);
    assert_eq!(packages[0].dependencies["util"], w.util());
    assert_eq!(packages[0].define["DEBUG"], "true");
    assert_eq!(packages[2].paths["@/*"], "./src/*");
    assert!(packages[2].fetched && !packages[1].fetched);
    // Sources are no input: only what the install looked at.
    std::fs::write(w.util().join("src/lib.velt"), "export const v = 2;\n").unwrap();
    assert!(w.read().is_some());
}

#[test]
fn a_changed_input_or_fetched_package_ends_a_record() {
    for file in [
        "app/package.velt",
        "util/package.velt",
        "app/velt.lock.json",
        "home/cache/json-1.0.0/src/lib.velt",
    ] {
        let w = world();
        assert!(w.read().is_some());
        std::fs::write(w.root.with_file_name("").join(file), "changed").unwrap();
        assert!(w.read().is_none(), "{file}");
    }
    let w = world();
    std::fs::remove_file(w.root.join("velt.lock.json")).unwrap();
    assert!(w.read().is_none(), "a removed lock");
}

#[test]
fn a_copied_package_has_no_record() {
    let mut w = world();
    let copy = w.root.with_file_name("copy");
    let record = |root: &Path| record_file(root, Some(TARGET));
    std::fs::create_dir_all(record(&copy).parent().unwrap()).unwrap();
    std::fs::copy(record(&w.root), record(&copy)).unwrap();
    // The original is as it was, so nothing the record lists has changed.
    assert!(w.read().is_some());
    w.root = copy;
    assert!(w.read().is_none());
}

#[test]
fn another_environment_ends_a_record() {
    use serde_json::json;
    for (field, value) in [
        ("format", json!(FORMAT + 1)),
        ("velt", json!("0.0.1")),
        ("commit", json!("of another build")),
        ("target", json!("aarch64-apple-darwin")),
        ("registry", json!("https://registry.example")),
        ("cache", json!("/elsewhere/cache")),
        ("fromSource", json!("1")),
        ("workspace", json!("/elsewhere")),
        ("packages", json!(7)),
    ] {
        let w = world();
        w.write(|r| r[field] = value);
        assert!(w.read().is_none(), "{field}");
    }
}

#[test]
fn locked_needs_a_lock_that_was_accepted() {
    let w = world();
    assert!(w.read_with(true).is_some());
    w.write(|r| r["locked"] = false.into());
    assert!(w.read_with(false).is_some());
    assert!(w.read_with(true).is_none());
}

/// A new directory that one of the workspace's globs matches is a member, without any file that
/// was there changing.
#[test]
fn a_new_member_ends_a_record() {
    let w = world();
    let base = w.root.parent().unwrap().to_path_buf();
    std::fs::write(
        base.join(WORKSPACE_FILE),
        "export const workspace: Workspace = { members: [\"app\", \"util\", \"new*\"] };",
    )
    .unwrap();
    assert!(w.read().is_none(), "there was no workspace");
    let text = |p: PathBuf| serde_json::json!(p.to_string_lossy().replace('\\', "/"));
    w.write(|r| {
        r["workspace"] = text(base.clone());
        r["members"] = serde_json::json!([text(w.util()), text(w.root.clone())]);
    });
    assert!(w.read().is_some());
    w.package(&base.join("new1"), "new1", "");
    assert!(w.read().is_none());
}

#[test]
fn a_record_is_of_the_local_files_that_were_asked_for() {
    let w = world();
    let text = "export const pkg: Package = { name: \"app\", version: \"0.1.0\", define: { DEBUG: \"false\" } };";
    w.write(|r| {
        r["localFound"] = true.into();
        r["localLine"] = "package.local.velt: define.DEBUG".into();
        r["localManifest"] = text.into();
    });
    let opened = w.read().unwrap();
    assert_eq!(opened.graph.packages()[0].define["DEBUG"], "false");
    assert_eq!(
        opened.local.line.as_deref(),
        Some("package.local.velt: define.DEBUG")
    );
    assert!(opened.local.manifest.is_some());
    assert_eq!(opened.graph.local_choice(), "auto");
    // `--locked` uses none of them.
    assert!(w.read_with(true).is_none());
    // One made for another choice is no record of this one, unless there is no local file.
    w.write(|r| r["localChoice"] = "none".into());
    assert_eq!(w.read().unwrap().graph.local_choice(), "");
    w.write(|r| {
        r["localChoice"] = "none".into();
        r["localFound"] = true.into();
    });
    assert!(w.read().is_none());
}

/// A file asked for by its path isn't one of the places a record without a local file knows.
#[test]
fn a_record_without_a_local_file_is_not_of_one_named_by_its_path() {
    let w = world();
    let text = std::fs::read_to_string(record_file(&w.root, Some(TARGET))).unwrap();
    let mut record: Record = serde_json::from_str(&text).unwrap();
    for (found, now, same) in [
        (false, "auto", true),
        (false, "none", true),
        (false, "locked", true),
        (false, "held:", true),
        (false, "/desk/other.velt", false),
        (true, "auto", true),
        (true, "none", false),
        (true, "/desk/other.velt", false),
    ] {
        record.local_found = found;
        assert_eq!(record.is_of_choice(now), same, "{found} {now}");
    }
}

/// The path in the environment is as a user writes it, and the record's as the package manager does.
#[test]
fn a_named_file_is_absolute_with_slashes() {
    let here = std::env::current_dir().unwrap();
    let up = here.parent().unwrap().join("x/mine.velt");
    let shown = |p: &Path| match cfg!(windows) {
        true => p.to_string_lossy().replace('\\', "/"),
        false => p.to_string_lossy().into_owned(),
    };
    assert_eq!(settled(Path::new("../x/./mine.velt")), shown(&up));
    assert_eq!(settled(&up), shown(&up));
    let written: &[(&str, &str)] = match cfg!(windows) {
        true => &[
            (r"C:\desk\mine.velt", "C:/desk/mine.velt"),
            (r"C:\desk/sub\..\mine.velt", "C:/desk/mine.velt"),
            (r"\\?\C:\desk\mine.velt", "C:/desk/mine.velt"),
            ("C:/desk/mine.velt", "C:/desk/mine.velt"),
        ],
        // There `\` is a character of a name.
        false => &[("/desk//a\\b.velt", "/desk/a\\b.velt")],
    };
    for (written, is) in written {
        assert_eq!(settled(Path::new(written)), *is);
    }
}

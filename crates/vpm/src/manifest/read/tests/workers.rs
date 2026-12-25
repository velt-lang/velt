//! `workers` (#5224): module paths and dependency names, checked on the text.

use super::*;

#[test]
fn workers_lists_modules_and_checked_dependencies() {
    let m = read(&with(
        r#"dependencies: { ui: { path: "../ui" } },
        workers: { process: ["src/store.ts"], perWorker: ["src/cache.velt"], checked: ["ui"] }"#,
    ));
    let w = m.workers.expect("workers is read");
    assert_eq!(w.process, ["src/store.ts"]);
    assert_eq!(w.per_worker, ["src/cache.velt"]);
    assert_eq!(w.checked, ["ui"]);
    assert_eq!(read(&with("")).workers, None);
}

#[test]
fn workers_module_paths_are_files_inside_the_package() {
    for bad in [
        "../store.ts",
        "src/store",
        "/src/store.ts",
        "src\\\\store.ts",
        "./store.ts",
    ] {
        let (message, _) = error(&with(&format!("workers: {{ process: [\"{bad}\"] }}")));
        assert!(
            message.starts_with("`workers.process` entry") && message.contains("module file"),
            "{bad}: {message}"
        );
    }
}

#[test]
fn workers_names_each_module_once_in_one_list() {
    let (message, covered) = error(&with(
        r#"workers: { process: ["src/store.ts", "src/Store.ts"] }"#,
    ));
    assert_eq!(message, "`workers.process` lists `src/Store.ts` twice");
    assert_eq!(covered, "\"src/Store.ts\"");
    let (message, _) = error(&with(
        r#"workers: { process: ["src/store.ts"], perWorker: ["src/store.ts"] }"#,
    ));
    assert_eq!(
        message,
        "`workers` lists `src/store.ts` in both `process` and `perWorker`: pick one"
    );
}

#[test]
fn workers_checked_names_a_dependency() {
    let (message, covered) = error(&with(r#"workers: { checked: ["ui"] }"#));
    assert_eq!(
        message,
        "`workers.checked` names `ui`, which is not in `dependencies`"
    );
    // At the entry, not at the manifest.
    assert_eq!(covered, "\"ui\"");
}

#[test]
fn workers_refuses_npm_modules() {
    let (message, covered) = error(&with(
        r#"workers: { perWorker: ["node_modules/x/index.js"] }"#,
    ));
    assert_eq!(
        message,
        "`workers.perWorker` entry `node_modules/x/index.js` is a module of an npm package: \
         `perWorker` takes the package's own modules; name a dependency in `workers.checked` to \
         check its module state as the package's"
    );
    assert_eq!(covered, "\"node_modules/x/index.js\"");
}

#[test]
fn workers_files_are_the_packages_own_files_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src/cache.velt")).unwrap();
    std::fs::create_dir_all(root.join("vendor/ui/src")).unwrap();
    std::fs::write(root.join("src/store.ts"), "").unwrap();
    std::fs::write(root.join("vendor/ui/src/a.ts"), "").unwrap();
    let src = with(
        r#"dependencies: { ui: { path: "vendor/ui" } },
        workers: { process: ["src/store.ts", "src/stor.ts"], perWorker: ["src/cache.velt", "vendor/ui/src/a.ts"] }"#,
    );
    let got: Vec<(String, &str)> = missing_workers_files(FILE, &src, root)
        .iter()
        .map(|d| {
            let span = d.labels[0].span;
            (d.message.clone(), &src[span.lo as usize..span.hi as usize])
        })
        .collect();
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(
        got[0]
            .0
            .contains("`src/stor.ts`, which is not a file of the package"),
        "{got:?}"
    );
    assert_eq!(got[0].1, "\"src/stor.ts\"");
    assert_eq!(
        got[1].0,
        "`workers.perWorker` lists `src/cache.velt`, which is not a file"
    );
    assert!(
        got[2].0.contains("a module of dependency `ui`") && got[2].0.contains("`workers.checked`"),
        "{got:?}"
    );
    assert_eq!(got[2].1, "\"vendor/ui/src/a.ts\"");
    // Reading the manifest from its folder refuses it.
    std::fs::write(root.join("package.velt"), &src).unwrap();
    let err = Manifest::from_dir(root).unwrap_err();
    assert!(
        err.contains("`src/stor.ts`, which is not a file of the package"),
        "{err}"
    );
    // A package that depends on it doesn't: a published copy has no tests, for one.
    let dependency = Manifest::from_dependency(root).unwrap();
    assert_eq!(dependency.workers.unwrap().process.len(), 2);
    // An unreadable manifest is the reader's to report.
    assert!(missing_workers_files(FILE, "export const", root).is_empty());
}

#[test]
fn workers_unknown_keys_and_types_are_errors() {
    let (message, _) = error(&with(r#"workers: { proces: ["src/a.ts"] }"#));
    assert!(message.contains("proces"), "{message}");
    let (message, _) = error(&with(r#"workers: { process: "src/a.ts" }"#));
    assert_eq!(message, "`workers.process` must be an array, not a string");
    let (message, _) = error(&with(r#"workers: ["src/a.ts"]"#));
    assert!(
        message.starts_with("`workers` must be an object"),
        "{message}"
    );
}

#[test]
fn workers_are_written_back() {
    let lists = r#"dependencies: { ui: { path: "../ui" } },
        workers: { process: ["src/a.ts"], perWorker: ["src/b.ts"], checked: ["ui"] }"#;
    for (text, json) in [
        (
            lists,
            r#"{"process":["src/a.ts"],"perWorker":["src/b.ts"],"checked":["ui"]}"#,
        ),
        ("workers: {}", "{}"),
    ] {
        let manifest = Manifest::parse(&with(text)).unwrap();
        let written = manifest.to_velt();
        assert_eq!(Manifest::parse(&written).unwrap(), manifest, "{written}");
        let json: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.to_json()["workers"], json);
    }
}

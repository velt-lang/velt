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
    let (message, _) = error(&with(r#"workers: { checked: ["ui"] }"#));
    assert_eq!(
        message,
        "`workers.checked` names `ui`, which is not in `dependencies`"
    );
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

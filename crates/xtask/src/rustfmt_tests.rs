//! The format check in pieces (`rustfmt.rs`).

use super::*;

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the repository")
}

fn length(paths: &[String]) -> usize {
    paths.iter().map(|p| p.chars().count() + 3).sum()
}

#[test]
fn a_list_too_long_for_one_command_line_is_cut_up() {
    let targets: Vec<Target> = (0..1000)
        .map(|k| {
            let edition = if k < 990 { "2021" } else { "2024" };
            (
                format!("E:\\velt\\crates\\veltc\\tests\\test_{k:04}.rs"),
                edition.to_string(),
            )
        })
        .collect();
    let cut = pieces(targets.clone(), 5_000);
    assert!(cut.len() > 8, "{}", cut.len());
    assert!(cut.iter().all(|(_, p)| !p.is_empty() && length(p) <= 5_000));
    // Every file once, in its edition.
    let again: Vec<Target> = (cut.into_iter())
        .flat_map(|(e, paths)| paths.into_iter().map(move |p| (p, e.clone())))
        .collect();
    assert_eq!(again, targets);
}

#[test]
fn a_path_longer_than_a_piece_has_one_of_its_own() {
    let t = |p: &str| (p.to_string(), "2021".to_string());
    let cut = pieces(vec![t("a.rs"), t("a/very/long/one.rs"), t("b.rs")], 10);
    assert_eq!(cut.iter().map(|c| c.1.len()).collect::<Vec<_>>(), [1, 1, 1]);
    assert!(pieces(vec![], 10).is_empty());
}

#[test]
fn the_targets_are_read_from_what_cargo_says() {
    let said = r#"{"packages":[{"name":"a","targets":[{"kind":["lib"],"name":"a","src_path":"E:\\velt\\crates\\a\\src\\lib.rs","edition":"2021","doc":true},{"kind":["test"],"name":"t","src_path":"E:\\velt\\crates\\a\\tests\\t.rs","edition":"2024","doc":false}]},{"name":"b","targets":[{"name":"a","src_path":"E:\\velt\\crates\\a\\src\\lib.rs","edition":"2021"}]}]}"#;
    let t = |p: &str, e: &str| (p.to_string(), e.to_string());
    let lib = "E:\\velt\\crates\\a\\src\\lib.rs";
    let test = "E:\\velt\\crates\\a\\tests\\t.rs";
    assert_eq!(targets(said), Some(vec![t(lib, "2021"), t(test, "2024")]));
    // One without its edition isn't left out in silence.
    assert_eq!(
        targets(&said.replacen("\"edition\":\"2021\",", "", 1)),
        None
    );
    assert_eq!(crate_of(lib).as_deref(), Some("a"));
}

/// Every crate of the workspace is checked, under its directory's name, and no command line comes near
/// what Windows takes.
#[test]
fn every_crate_is_in_a_piece() {
    let mut ask = cargo(&[
        "metadata",
        "--no-deps",
        "--offline",
        "--format-version",
        "1",
    ]);
    let said = ask.current_dir(repo()).output().expect("cargo metadata");
    let all = targets(&String::from_utf8_lossy(&said.stdout)).expect("targets");
    let mut named: Vec<String> = all.iter().filter_map(|t| crate_of(&t.0)).collect();
    named.dedup();
    named.sort_unstable();
    named.dedup();
    let dirs = std::fs::read_dir(repo().join("crates")).expect("crates/");
    let mut crates: Vec<String> = (dirs.flatten())
        .filter(|d| d.path().join("Cargo.toml").is_file())
        .map(|d| d.file_name().to_string_lossy().into_owned())
        .collect();
    crates.sort_unstable();
    assert_eq!(named, crates);
    let (count, cut) = (all.len(), pieces(all, LIMIT));
    assert_eq!(cut.iter().map(|c| c.1.len()).sum::<usize>(), count);
    assert!(cut.len() > 1 && cut.iter().all(|(_, p)| length(p) <= LIMIT));
}

/// A badly formatted file is found, in whatever piece it is.
#[test]
fn a_file_that_is_not_formatted_is_found() {
    let dir = std::env::temp_dir().join(format!("velt-rustfmt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let write = |name: &str, text: &str| {
        let at = dir.join(name);
        std::fs::write(&at, text).expect("written");
        at.to_string_lossy().into_owned()
    };
    let good = write("good.rs", "fn main() {}\n");
    let bad = write("bad.rs", "fn main( ) { }\n");
    assert!(is_formatted(&dir, "2021", std::slice::from_ref(&good)));
    assert!(!is_formatted(&dir, "2021", &[good, bad]));
    let _ = std::fs::remove_dir_all(&dir);
}

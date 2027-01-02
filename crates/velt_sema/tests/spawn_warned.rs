//! What a task's change of an element through a copy of its array is told of, line by line: a golden only
//! asks that a warning is there, not that there is no other.

mod common;

use common::programs::{load_file, repo_root};

/// The lines of `text` that say a task's change is lost, each as the line of the program it names.
fn lines(text: &str) -> Vec<usize> {
    let mut out: Vec<usize> = (text.lines())
        .filter(|l| l.contains("such a change is lost"))
        .filter_map(|l| l.split(": warning:").next()?.rsplit(':').nth(1))
        .filter_map(|n| n.parse().ok())
        .collect();
    out.sort_unstable();
    out
}

/// The lines of golden `lang/<name>` that the check warns at, and those its `.stderr` names.
fn warned(name: &str) -> (Vec<usize>, Vec<usize>) {
    let path = repo_root().join("tests/golden/lang").join(name);
    let program = load_file(&path.with_extension("velt"));
    let (_, diags) = program.check();
    let named = std::fs::read_to_string(path.with_extension("stderr")).unwrap_or_default();
    (lines(&program.render(&diags)), lines(&named))
}

#[test]
fn an_element_of_another_number_is_no_change() {
    let (said, named) = warned("spawn_copied_elements_other");
    assert_eq!(said, named);
    assert!(named.is_empty());
}

#[test]
fn an_element_that_may_be_the_one_changed_is_told_of() {
    let (said, named) = warned("spawn_copied_elements_same");
    assert_eq!(said, named);
    assert_eq!(named.len(), 32);
}

#[test]
fn what_is_made_anew_is_no_change() {
    let (said, _) = warned("spawn_copied_elements_new");
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn a_change_under_a_condition_is_told_of() {
    let (said, named) = warned("spawn_changes_maybe");
    assert_eq!(said, named);
    assert_eq!(named.len(), 14);
}

#[test]
fn an_element_read_after_a_map_started_its_task_is_told_of() {
    let (said, named) = warned("spawn_map_started");
    assert_eq!(said, named);
    assert_eq!(named.len(), 15);
    let (said, _) = warned("spawn_map_started_right");
    assert!(said.is_empty(), "{said:?}");
}

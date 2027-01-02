//! A comment or a blank line changes nothing but places: no check runs for it, and what is known of the
//! program is what a check of the new text would say.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri};
use super::demand::{real_std, RealLoader};
use super::while_checking::start;
use crate::analysis::{analyze, Analysis};
use crate::server::moved_along;

const TEXT: &str = "function twice(n: number): number {\n  return n * 2;\n}\nfunction main() {\n  const s: string = twice(1);\n  console.log(s);\n}\n";

fn line_of_mark(said: &Value) -> Value {
    assert_eq!(said["diagnostics"].as_array().unwrap().len(), 1, "{said}");
    said["diagnostics"][0]["range"]["start"]["line"].clone()
}

/// The hover over the call of `twice` in `text`.
fn hovers(client: &mut super::client::Client, doc: &Url, text: &str) {
    let (line, col) = pos_of(text, "twice(1)", 0);
    let said = client.request("textDocument/hover", at(doc, line, col));
    assert!(said.to_string().contains("twice(n: "), "{said}");
    assert_eq!(
        said["range"]["start"],
        json!({ "line": line, "character": col })
    );
}

#[test]
fn a_comment_is_not_checked_and_moves_what_is_known() {
    let (mut client, checks) = start();
    let doc = uri("comments.velt");
    client.open(&doc, TEXT);
    checks.begins_with(TEXT);
    checks.go_on();
    assert_eq!(line_of_mark(&client.diagnostics(&doc)), 4);
    let mut text = TEXT.to_string();
    for (version, (from, to)) in [
        ("  return", "  // I\n  return"),
        ("// I\n", "// It\n"),
        ("// It\n", "// It is twice.\n\n"),
        ("(1)", "(/* one */ 1)"),
    ]
    .into_iter()
    .enumerate()
    {
        text = text.replacen(from, to, 1);
        client.change(&doc, version as i32 + 2, &text);
    }
    // The answer comes without another check, which nobody lets go on.
    let (line, col) = pos_of(&text, "twice(/*", 0);
    let said = client.request("textDocument/hover", at(&doc, line, col));
    assert_eq!(
        said["range"]["start"],
        json!({ "line": line, "character": col })
    );
    let mut last = client.diagnostics(&doc);
    while client.unread(&doc) > 0 {
        last = client.diagnostics(&doc);
    }
    assert_eq!(line_of_mark(&last), 6);
    assert!(checks.is_idle());
    // What says something else is checked.
    let other = text.replace("string", "number");
    client.change(&doc, 9, &other);
    checks.begins_with(&other);
    drop(checks);
    client.shutdown();
}

/// Letters that begin, or end, with the same byte, in a text whose lines end as on Windows.
#[test]
fn a_comment_in_any_letters_moves_what_is_known() {
    let (mut client, checks) = start();
    let doc = uri("comments_letters.velt");
    let mut text = format!("/* é */ {TEXT}").replace('\n', "\r\n");
    client.open(&doc, &text);
    checks.begins_with(&text);
    checks.go_on();
    assert_eq!(line_of_mark(&client.diagnostics(&doc)), 4);
    for (version, (from, to)) in [("é", "è"), ("è", "Ũ"), ("Ũ", "è longer\r\n")]
        .into_iter()
        .enumerate()
    {
        text = text.replacen(from, to, 1);
        client.change(&doc, version as i32 + 2, &text);
        hovers(&mut client, &doc, &text);
    }
    let mut last = client.diagnostics(&doc);
    while client.unread(&doc) > 0 {
        last = client.diagnostics(&doc);
    }
    assert_eq!(line_of_mark(&last), 5);
    assert!(checks.is_idle());
    drop(checks);
    client.shutdown();
}

#[test]
fn a_comment_does_not_end_the_check_that_runs() {
    let (mut client, checks) = start();
    let doc = uri("comments_running.velt");
    client.open(&doc, TEXT);
    checks.begins_with(TEXT);
    let text = format!("// First.\n{TEXT}");
    client.change(&doc, 2, &text);
    checks.go_on();
    let said = client.diagnostics(&doc);
    assert_eq!(said["version"], 2, "{said}");
    assert_eq!(line_of_mark(&said), 5);
    hovers(&mut client, &doc, &text);
    assert!(checks.is_idle());
    drop(checks);
    client.shutdown();
}

/// All that the queries say of `a`'s document, by where it is.
fn knows(a: &Analysis) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let file = a.file();
    for d in a.diagnostics.iter().chain(&a.lint) {
        out.insert(format!("{d:?}"));
    }
    let ide = a.ide.as_ref().expect("checked");
    for at in 0..=a.text().len() as u32 {
        out.insert(format!(
            "{at} {:?} {:?}",
            ide.def_at(file, at),
            ide.type_at(file, at)
        ));
        if at % 16 == 0 {
            let mut names = ide.scope_at(file, at);
            names.sort_by(|a, b| a.0.cmp(&b.0));
            let own = |d: &velt_sema::ide::DefRef| d.span.file == file;
            names.retain(|(_, d)| own(d));
            out.insert(format!("{at} {names:?}"));
        }
    }
    out.insert(format!("{:?}", a.module().ast));
    out
}

/// Goldens of all sorts, a comment put before each fifth line and taken out again: the analysis moved
/// along says what a check of that text says.
#[test]
fn a_moved_analysis_is_a_fresh_one() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let mut all: Vec<PathBuf> = (std::fs::read_dir(dir).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .filter(|p| p.metadata().is_ok_and(|m| (900..2000).contains(&m.len())))
        .collect();
    all.sort();
    let loader = RealLoader(real_std());
    let checked = |path: &PathBuf, text: &str| {
        let overlay = [(path.clone(), text.to_string())].into();
        analyze(&loader, path, &overlay, &mut Default::default())
    };
    let mut moved = 0;
    // (New goldens make it another sample: of about ten, fewer than half were moved once.)
    let step = all.len() / 16;
    for path in all.iter().step_by(step) {
        let old = std::fs::read_to_string(path).unwrap();
        let mut new = String::new();
        for (i, line) in old.split_inclusive('\n').enumerate() {
            if i % 5 == 0 {
                new.push_str("  /* å */ // put in\n");
            }
            new.push_str(line);
        }
        // One change at a time, as they are typed.
        let mut there = checked(path, &old);
        let (mut text, mut whole) = (old.clone(), true);
        for i in (0..old.lines().count()).step_by(5) {
            let at: usize = text
                .split_inclusive('\n')
                .take(i + i / 5)
                .map(str::len)
                .sum();
            let mut next = text.clone();
            next.insert_str(at, "  /* å */ // put in\n");
            whole &= moved_along(path, &text, &next, &mut there);
            text = next;
        }
        // (In a template or an element's text it is no comment.)
        if !whole {
            continue;
        }
        assert_eq!(text, new);
        moved += 1;
        let fresh = checked(path, &new);
        let (is, was) = (knows(&there), knows(&fresh));
        let only = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
            a.difference(b).take(3).cloned().collect::<Vec<_>>()
        };
        assert!(
            is == was,
            "{}: {:#?}\nnot {:#?}",
            path.display(),
            only(&is, &was),
            only(&was, &is)
        );
    }
    assert!(moved >= 8, "{moved} programs");
}

/// Who reads the file through a link has it by another path: that analysis isn't moved, nor taken for
/// one that doesn't read the file.
#[cfg(unix)]
#[test]
fn what_reads_the_file_through_a_link_is_not_moved() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().canonicalize().unwrap().join(name);
    let dep = "export const x = 1;\n";
    std::fs::write(file("dep.velt"), dep).unwrap();
    std::os::unix::fs::symlink(file("dep.velt"), file("alias.velt")).unwrap();
    let loader = RealLoader(real_std());
    let moves = |import: &str| {
        let app = file("app.velt");
        let text = format!("{import}function main() {{\n  console.log(1);\n}}\n");
        std::fs::write(&app, text).unwrap();
        let mut a = analyze(&loader, &app, &Default::default(), &mut Default::default());
        let new = format!("// One.\n{dep}");
        moved_along(&file("dep.velt"), dep, &new, &mut a)
    };
    assert!(moves("import { x } from \"./dep\";\n"));
    assert!(moves(""));
    assert!(!moves("import { x } from \"./alias\";\n"));
}

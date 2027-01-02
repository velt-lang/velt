//! A check in which source generators ran is kept like any other: the first edit after `velt dev`
//! starts, whose build finds no code generated before, reloads warm.

use super::*;

/// The library of the golden `lang/generated_functions`: `describe`, and `marked`, whose code has a
/// closure and so is checked in a check of its own.
const LIBRARY: [(&str, &str); 3] = [
    (
        "_generators/index.velt",
        include_str!("../../../../../../tests/golden/lang/_generators/index.velt"),
    ),
    (
        "_generators/gen.velt",
        include_str!("../../../../../../tests/golden/lang/_generators/gen.velt"),
    ),
    (
        "_generators/impure.velt",
        include_str!("../../../../../../tests/golden/lang/_generators/impure.velt"),
    ),
];

/// The first build of `files`, which must keep its check and run `stage`, one of the driver's: the
/// kept check owns all it borrows. Its stages.
fn first_build(files: &[(&str, &str)], stage: &str) -> Vec<&'static str> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    write(dir.path(), files);
    let opts = BuildOptions {
        input: dir.path().join("main.velt"),
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    sess.keep_check = true;
    if let Err(e) = driver::compile_for_jit(&mut sess, &opts) {
        panic!("{e:?}: {}", sess.render_diagnostics());
    }
    let stages: Vec<_> = sess.timings.iter().map(|(s, _)| *s).collect();
    assert!(stages.contains(&stage), "no {stage}: {stages:?}");
    let kept = sess.kept.take().expect("a kept check");
    let paths = kept.module_paths();
    let made = paths
        .iter()
        .filter(|p| p.starts_with("<generated>"))
        .count();
    assert!(made > 0, "no generated module: {paths:?}");
    assert!(kept.borrows_only_what_it_owns());
    assert!(kept.items() > 0);
    stages
}

/// The edits, each from the version before, all warm (`Differential::reload` compares each with a
/// cold build).
fn all_warm(files: &[(&str, &str)], edits: &[(&str, &str)]) {
    let mut d = Differential::start(files).expect("the program builds");
    let mut text = files[0].1.to_string();
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replace(from, to);
        let out = d.reload(&[("main.velt", &text)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
    }
}

/// Code a generator writes during the check, for two rounds of demands: `JSON.parse<Shape>` and the
/// `JSON.stringify` of what it holds.
#[test]
fn an_edit_after_a_start_that_generated_code_is_warm() {
    let files = [(
        "main.velt",
        "interface Point { x: number; y: number; }
interface Shape { name: string; at: Point[]; }
function read(text: string): Shape { return JSON.parse<Shape>(text); }
function show(s: Shape): string { return JSON.stringify(s) + JSON.stringify(s.at[0]); }
function twice(n: number): number { return n * 2; }
function main() { console.log(show(read(`{\"name\":\"a\",\"at\":[{\"x\":1,\"y\":2}]}`)), twice(4)); }
",
    )];
    first_build(&files, "generate");
    all_warm(
        &files,
        &[
            ("n * 2", "n * 3"),
            ("JSON.stringify(s) +", "\"shape \" + JSON.stringify(s) +"),
        ],
    );
}

/// Generated code that needs a check of its own (it has a closure) is a module of the program in
/// the check that is kept, the second one.
#[test]
fn an_edit_after_a_start_that_checked_again_for_generated_code_is_warm() {
    let main = "import { describe, marked } from \"./_generators/index\";
interface Pair { left: number; right: string; }
function names(): string { return marked<Pair>(); }
function twice(n: number): number { return n * 2; }
function main() { console.log(names(), describe<Pair>(), twice(4)); }
";
    let [index, gen, impure] = LIBRARY;
    let files = [("main.velt", main), index, gen, impure];
    first_build(&files, "sema (again)");
    all_warm(
        &files,
        &[
            ("n * 2", "n * 3"),
            ("marked<Pair>();", "marked<Pair>() + \"!\";"),
        ],
    );
}

/// The code of another generator, which needs no check of its own (`JSON.stringify`), goes with
/// the program into the check that generated code with a closure asks for: a check without it would
/// have the generator write it again.
#[test]
fn the_check_again_has_what_every_generator_wrote() {
    let main = "import { marked } from \"./_generators/index\";
interface Pair { left: number; right: string; }
function names(): string { return marked<Pair>(); }
function text(p: Pair): string { return JSON.stringify(p); }
function twice(n: number): number { return n * 2; }
function main() { console.log(names(), text({ left: twice(4), right: \"b\" })); }
";
    let [index, gen, impure] = LIBRARY;
    let files = [("main.velt", main), index, gen, impure];
    let stages = first_build(&files, "sema (again)");
    let again = stages.iter().position(|s| *s == "sema (again)");
    let after = &stages[again.unwrap_or(0)..];
    assert!(!after.contains(&"generate"), "written again: {stages:?}");
    all_warm(
        &files,
        &[
            ("n * 2", "n * 3"),
            ("JSON.stringify(p);", "JSON.stringify(p) + \"!\";"),
        ],
    );
}

/// A version built ahead of need is taken while what it read is there as it was: the code generated for it
/// is no file, but what it was generated from counts, and so do the generators' own files.
#[test]
fn a_version_built_ahead_counts_what_its_code_was_generated_from() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let main = "import { describe } from \"./_generators/index\";
import { Row } from \"./row\";
function main() { console.log(describe<Row>(), JSON.stringify(JSON.parse<Row>(`{\"n\":1}`))); }
";
    let row = "export type Row = { n: number };\n";
    write(dir.path(), &LIBRARY);
    write(dir.path(), &[("main.velt", main), ("row.velt", row)]);
    let opts = BuildOptions {
        input: dir.path().join("main.velt"),
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    if let Err(e) = driver::compile_for_jit(&mut sess, &opts) {
        panic!("{e:?}: {}", sess.render_diagnostics());
    }
    let generated = |p: &std::path::Path| p.starts_with(crate::generate::GENERATED_DIR);
    let wrote = sess.sm.files().filter(|(_, f)| generated(&f.path)).count();
    assert!(wrote >= 2, "the library's code and JSON's: {wrote}");
    // What isn't as it was read: files, and what the generators read, each by itself.
    let others = || {
        let files = crate::dev::read_files_ahead(&sess);
        let files = files.iter().filter(|f| !f.is_current());
        let mut others: Vec<String> = files.map(|f| f.path.display().to_string()).collect();
        let one = |line: &&String| !driver::stamp::holds(std::slice::from_ref(line));
        others.extend(sess.generator_inputs.iter().filter(one).cloned());
        others
    };
    assert_eq!(others(), Vec::<String>::new(), "nothing changed");
    for (file, text) in [
        ("row.velt", row),
        ("_generators/gen.velt", LIBRARY[1].1),
        ("_generators/index.velt", LIBRARY[0].1),
    ] {
        write(dir.path(), &[(file, &format!("{text}\n// edited\n"))]);
        assert!(!others().is_empty(), "{file} was edited");
        write(dir.path(), &[(file, text)]);
        assert_eq!(others(), Vec::<String>::new(), "{file} is as it was");
    }
}

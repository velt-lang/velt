use super::*;

fn edit(before: &str, after: &str) -> Edit {
    let p = Path::new("main.velt");
    classify(&Snapshot::of([(p, before)]), &Snapshot::of([(p, after)]))
}

const V1: &str = "import { helper } from \"./util\";

class User {
  name: string = \"a\";
  constructor(n: string) { this.name = n; }
  greet(): string { return `hi ${this.name}`; }
}

function twice(n: number): number {
  return n * 2;
}

function main() {
  console.log(new User(\"x\").greet(), twice(2), helper());
}
";

#[test]
fn nothing_changed() {
    assert_eq!(edit(V1, V1), Edit::None);
}

#[test]
fn a_function_body_or_a_method_body() {
    let after = V1.replace("return n * 2;", "return n * 2 + 1;");
    assert_eq!(edit(V1, &after), Edit::Bodies(vec!["twice".into()]));
    let after = V1.replace("`hi ${this.name}`", "`hello ${this.name}`");
    assert_eq!(edit(V1, &after), Edit::Bodies(vec!["User.greet".into()]));
    let after = V1
        .replace("this.name = n;", "this.name = n + \"!\";")
        .replace("twice(2)", "twice(3)");
    let both = vec!["User.constructor".into(), "main".into()];
    assert_eq!(edit(V1, &after), Edit::Bodies(both));
}

/// The parser adds items of its own to a module with a `using`, an `import.meta`, an
/// `import("m")` type or an `export default` before a declaration.
#[test]
fn a_body_in_a_file_with_items_of_the_parsers_own() {
    let main = || Edit::Bodies(vec!["main".into()]);
    for own in [
        "using d = new D();",
        "console.log(import.meta.url);",
        "let u: import(\"./util\").U | null = null;",
    ] {
        for first in ["", "// A comment.\n"] {
            let v = format!(
                "{first}class D {{ [Symbol.dispose](): void {{}} }}
function main() {{
  {own}
  console.log(1);
}}
"
            );
            assert_eq!(edit(&v, &v.replace("log(1)", "log(2)")), main(), "{own}");
            // The first of them brings its import, which the running program may not have.
            let without = edit(&v.replace(own, ""), &v);
            assert!(matches!(without, Edit::Other(_)), "{own}");
            let another = edit(&v, &v.replace("./util", "./other"));
            assert_eq!(matches!(another, Edit::Other(_)), own.contains("util"));
        }
    }
    // Each declaration stays a definition of its own.
    let rest = "console.log(2);\nfunction g(): void { console.log(3); }\n";
    for (decl, body) in [
        ("function f() {\n  console.log(1);\n}\n", "f"),
        ("async function f() {\n  console.log(1);\n}\n", "f"),
        ("class C {\n  m() { console.log(1); }\n}\n", "C.m"),
    ] {
        let v = format!("export default {decl}{rest}");
        let names: Vec<String> = File::of(&v).defs.into_iter().map(|d| d.name).collect();
        assert_eq!(names, [&body[..1], "g"], "{decl}");
        let to = |a: &str, b: &str| edit(&v, &v.replace(a, b));
        assert_eq!(to("log(1)", "log(5)"), Edit::Bodies(vec![body.into()]));
        assert_eq!(to("log(3)", "log(5)"), Edit::Bodies(vec!["g".into()]));
        assert!(matches!(to("default ", ""), Edit::Other(_)));
    }
}

#[test]
fn a_function_literal_in_an_initializer_is_a_body() {
    let v = "const App = component((n: number) => {\n  return n;\n}, 1);
const on = [() => 1, () => 2];
class T { static f = () => { return 3; }; }
const SPEED = 5;
";
    let bodies = |names: &[&str]| Edit::Bodies(names.iter().map(|s| s.to_string()).collect());
    let to = |a: &str, b: &str| edit(v, &v.replace(a, b));
    assert_eq!(to("return n;", "return n + 1;"), bodies(&["const App"]));
    assert_eq!(
        edit(
            v,
            &v.replace("() => 1", "() => 10")
                .replace("() => 2", "() => 20")
        ),
        bodies(&["const on"])
    );
    assert_eq!(to("return 3;", "return 4;"), bodies(&["const T.f"]));
    // One that makes its value, or has no function literal, is a body as a whole.
    assert_eq!(to("= 5", "= [6, 7]"), bodies(&["const SPEED"]));
    assert_eq!(to("}, 1);", "}, 2);"), bodies(&["const App"]));
    for (a, b) in [
        ("App = component(", "App: Part = component("),
        ("SPEED = 5", "SPEED: number = 5"),
        ("() => 1", "(x) => 1"),
    ] {
        assert!(matches!(to(a, b), Edit::Other(_)), "{b}");
    }
}

#[test]
fn a_body_edit_that_moves_later_definitions_is_still_one() {
    // Later definitions move down; their text, shape and bodies stay the same.
    let after = V1.replace("return n * 2;", "const m = n;\n  return m * 2;");
    assert_eq!(edit(V1, &after), Edit::Bodies(vec!["twice".into()]));
}

#[test]
fn a_module_with_top_level_statements_still_has_body_edits() {
    // The parser puts the statements after the declarations; the edit is still a body's.
    let v = "const xs: number[] = [];\nfunction add(n: number) { xs.push(n); }\n\
                 for (const n of [1, 2]) add(n);\nfunction size(): number { return xs.length; }\n\
                 console.log(size());\n";
    let after = v.replace("return xs.length;", "return xs.length + 1;");
    assert_eq!(edit(v, &after), Edit::Bodies(vec!["size".into()]));
    let after = v.replace("[1, 2]", "[1, 3]");
    assert!(matches!(edit(v, &after), Edit::Other(_)));
}

#[test]
fn everything_else_is_another_change() {
    let other = |after: String| matches!(edit(V1, &after), Edit::Other(_));
    assert!(other(V1.replace(
        "(n: number): number",
        "(n: number, k: number): number"
    )));
    assert!(other(
        V1.replace("name: string = \"a\";", "name: string = \"b\";")
    ));
    assert!(other(V1.replace("./util", "./other")));
    assert!(other(format!("{V1}\nfunction added() {{}}\n")));
    assert!(other(V1.replace("function twice", "function thrice")));
    // Code between definitions, whatever stands with it.
    let script = |s: &str| format!("{V1}\n{s}");
    for (a, b) in [
        ("let n = 1;\nn;\n", "let n = 1;\nn; // it\n"),
        ("f();\n", "f();\n\n"),
    ] {
        assert!(
            matches!(edit(&script(a), &script(b)), Edit::Other(_)),
            "{b}"
        );
    }
    // A comment that says where a file's elements come from.
    assert!(other(format!("// @jsxImportSource mine\n{V1}")));
}

#[test]
fn a_comment_between_definitions_changes_no_code() {
    for (from, to) in [
        ("class User {", "// a comment\nclass User {"),
        ("class User {", "/* one\n   two */ class User {"),
        ("function twice", "/** Doc. */\n\n\nfunction twice"),
        ("import { helper }", "\n// The top.\nimport { helper }"),
        ("helper());\n}\n", "helper());\n}\n// The end.\n"),
    ] {
        let after = V1.replace(from, to);
        assert_eq!(edit(V1, &after), Edit::Comments, "{to}");
        assert_eq!(edit(&after, V1), Edit::Comments, "{to}");
        // Beside a body: that body.
        let body = after.replace("return n * 2;", "return n * 3;");
        assert_eq!(edit(V1, &body), Edit::Bodies(vec!["twice".into()]));
    }
    // A comment gone from between two, another come: still none of the code.
    let (a, b) = (
        V1.replace("class", "// x\nclass"),
        V1.replace("function twice", "// y\nfunction twice"),
    );
    assert_eq!(edit(&a, &b), Edit::Comments);
    // What looks like one is none.
    let v = "function f() { return 1; }\n\"// no\";\nfunction g() { return 2; }\n";
    assert!(matches!(edit(v, &v.replace("no", "yes")), Edit::Other(_)));
}

/// The names an import takes: with them the bodies that name one that comes or goes.
#[test]
fn the_names_of_an_import_are_an_edit() {
    let bodies = |names: &[&str]| Edit::Bodies(names.iter().map(|s| s.to_string()).collect());
    let to = |from: &str, to: &str| {
        assert!(V1.contains(from), "{from}");
        edit(V1, &V1.replace(from, to))
    };
    let import = velt_sema::IMPORTS;
    assert_eq!(to("{ helper }", "{ helper, more }"), bodies(&[import]));
    assert_eq!(to("{ helper }", "{\n  helper,\n}"), bodies(&[import]));
    assert_eq!(
        to("{ helper }", "{ more as helper }"),
        bodies(&[import, "main"])
    );
    assert_eq!(
        to("{ helper }", "{ helper, log }"),
        bodies(&[import, "main"])
    );
    for (from, now) in [
        // Named outside a body: a type, a parameter.
        ("{ helper }", "{ helper, string }"),
        ("{ helper }", "{ helper, n }"),
        ("{ helper }", "{ }"),
        ("{ helper }", "all, { helper }"),
        ("import { helper }", "import type { helper }"),
        ("import { helper }", "export { helper }"),
    ] {
        assert!(matches!(to(from, now), Edit::Other(_)), "{now}");
    }
    // A list of exports, and the root's statements.
    for rest in ["export { helper };\n", "helper();\n"] {
        let v = format!("{V1}{rest}");
        let out = edit(&v, &v.replace("{ helper } from", "{ more as helper } from"));
        assert!(matches!(out, Edit::Other(_)), "{rest}");
    }
}

#[test]
fn a_file_added_or_removed_is_another_change() {
    let p = Path::new("main.velt");
    let q = Path::new("util.velt");
    let one = Snapshot::of([(p, V1)]);
    let two = Snapshot::of([(p, V1), (q, "export function helper() { return 1; }")]);
    assert!(matches!(classify(&one, &two), Edit::Other(_)));
}

#[test]
fn a_body_edit_keeps_interfaces_unless_the_summaries_differ() {
    let edit = Edit::Bodies(vec!["twice".into(), "User.greet".into()]);
    let f = |n: &str| Change::Fn(n.to_string());
    let same = cutoff(
        &edit,
        &[f("twice::{closure#0}"), f("app::User.greet::{closure#2}")],
    );
    assert!(same.unwrap().starts_with("the same interfaces"));
    let changed = cutoff(&edit, &[f("twice"), f("thrice::{closure#0}")]).unwrap();
    assert_eq!(changed, "interfaces changed: twice, thrice::{closure#0}");
    let fact = cutoff(&edit, &[Change::Fact("declarations")]).unwrap();
    assert_eq!(fact, "interfaces changed: the program's declarations");
    let many: Vec<Change> = (0..8).map(|i| f(&format!("g{i}"))).collect();
    assert!(cutoff(&edit, &many).unwrap().ends_with("and 2 more"));
    assert_eq!(cutoff(&Edit::None, &[]), None);
    assert_eq!(cutoff(&Edit::Other("x".into()), &[]), None);
}

#[test]
fn a_bare_root_file_name_is_in_the_working_directory() {
    let cwd = std::fs::canonicalize(".").expect("cwd");
    assert_eq!(own_dir(Path::new("main.velt")), cwd);
    assert_eq!(own_dir(Path::new("./main.velt")), cwd);
    assert!(!own_dir(Path::new("main.velt")).as_os_str().is_empty());
}

/// A snapshot reads no std stub's text (`all_std::add_stubs`, read on its first use), also
/// one the build doesn't list as std's: it is no file of the program's or a package's.
#[test]
fn a_snapshot_reads_no_stub_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("main.velt");
    // On disk, as a build's files are: the program's own are told by their canonical path
    // (`own_dir`), which on Windows is not the path as given.
    std::fs::write(&root, "function main() {}\n").unwrap();
    let mut sess = crate::driver::Session::new();
    sess.sm.add(&root, "function main() {}\n");
    sess.sm.add("/opt/pkg/lib.velt", "export const x = 1;\n");
    let stub = (sess.sm).add_deferred("/opt/velt/std/x.velt", Box::new(|| Ok("x".into())));
    let snapshot = Snapshot::of_build(&sess, &root);
    assert!(sess.sm.get(stub).is_unread(), "the stub's text was read");
    let others: Vec<&Path> = snapshot.others.iter().map(|(p, _)| p.as_path()).collect();
    assert_eq!(others, [Path::new("/opt/pkg/lib.velt")]);
}

/// A snapshot after another holds that one's files where the text is the same, a comparison
/// passes over those, and it finds what a snapshot taken on its own does.
#[test]
fn a_later_snapshot_shares_the_files_that_are_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let of = |a: &str, prev: Option<&Snapshot>| {
        let mut sess = crate::driver::Session::new();
        for (name, text) in [("main.velt", "function main() {}\n"), ("a.velt", a)] {
            std::fs::write(path(name), text).unwrap();
            sess.sm.add(path(name), text);
        }
        sess.sm.add("/opt/pkg/lib.velt", "export const x = 1;\n");
        Snapshot::of_build_after(&sess, &path("main.velt"), prev)
    };
    let first = of("function a() { return 1; }\n", None);
    let now = of("function a() { return 2; }\n", Some(&first));
    assert!(first.shares(&path("main.velt"), &now.files[&path("main.velt")]));
    assert!(!first.shares(&path("a.velt"), &now.files[&path("a.velt")]));
    assert_eq!(now, of("function a() { return 2; }\n", None));
    let edited = [(path("a.velt"), "a".to_string())];
    assert_eq!(located(&first, &now).unwrap(), edited);
    assert_eq!(functions(&first, &now, &path("main.velt")), ["a::a"]);
    // Undone, it is the first one's text again, in a file of its own.
    let back = of("function a() { return 1; }\n", Some(&now));
    assert_eq!(located(&first, &back).unwrap(), []);
    assert_eq!(located(&now, &back).unwrap(), edited);
}

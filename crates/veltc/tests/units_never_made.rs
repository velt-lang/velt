//! Interfaces the program never makes a value of (velt_sema `never_made`, #379) in a check by
//! units (`VELT_UNITS=2`): the cast and the `in` in different modules, the answer the same as a
//! whole-program check's, with the same diagnostics and the program's functions the same VIR,
//! and the round that marks an interface made only where one is made.

mod no_window;
mod test_dir;

/// The interfaces, and a cast of a parent's value to the one extending it.
const SHAPES: &str = "export interface Shape {\n  name: string;\n  area(): number;\n}\n\nexport interface Labelled extends Shape {\n  label: string;\n}\n\nexport function labelOf(s: Shape): string {\n  return (s as Labelled).label;\n}\n";

/// `k in s` on a `Shape`, which the program never makes as a `Labelled`.
const MAIN: &str = "import { Labelled, Shape, labelOf } from \"./shapes\";\n\nclass Circle implements Labelled {\n  name = \"circle\";\n  label = \"round\";\n  area(): number {\n    return 3;\n  }\n}\n\nfunction has(s: Shape, k: string): boolean {\n  return k in s;\n}\n\nconst c = new Circle();\nconsole.log(has(c, \"label\"), has(c, \"nope\"), labelOf(c));\n";

/// `velt <args>` of `files` (name, source), by units or not, with the checker's pass timings on
/// stderr: whether it passed, its stdout, and its stderr with `/` for path separators.
fn velt(files: &[(&str, &str)], units: bool, args: &[&str]) -> (bool, String, String) {
    let dir = test_dir::TestDir::new();
    for (name, src) in files {
        std::fs::write(dir.path().join(name), src).unwrap();
    }
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    match units {
        true => cmd.env("VELT_UNITS", "2"),
        false => cmd.env_remove("VELT_UNITS"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
    assert!(!said.contains("panicked"), "units={units}:\n{said}");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), stdout, said)
}

/// The error lines of a check's stderr.
fn errors(said: &str) -> Vec<&str> {
    said.lines().filter(|l| l.contains("error")).collect()
}

/// The rounds that marked interfaces made (`round: made interfaces`, one line per round).
fn made_rounds(said: &str) -> usize {
    // Each round's line, not the summary's (which ends in `x<count>`).
    let summary = |l: &str| (l.trim_end().rsplit(' ').next()).is_some_and(|w| w.starts_with('x'));
    (said.lines())
        .filter(|l| l.contains("round: made interfaces") && !summary(l))
        .count()
}

/// The VIR of the program's own functions (not std's, not generated glue), with the numbers of
/// definitions and statics left out: a check by units numbers std's statics in another order.
fn program_vir(vir: &str) -> String {
    let mut out = String::new();
    let mut keep = false;
    for l in vir.lines() {
        if l.starts_with("fn#") {
            let sym = l
                .split('(')
                .next()
                .unwrap_or(l)
                .rsplit(' ')
                .next()
                .unwrap_or("");
            keep = sym.starts_with("_V") && !sym.starts_with("_V3std");
        }
        if keep {
            let mut prev = ' ';
            let line: String = l
                .chars()
                .filter(|&c| {
                    let skip = c.is_ascii_digit() && (prev == '#' || prev == '?');
                    prev = if skip { '?' } else { c };
                    !skip
                })
                .collect();
            out.push_str(&line);
            out.push('\n');
        }
        if l == "}" {
            keep = false;
        }
    }
    out
}

#[test]
fn an_interface_only_cast_to_in_another_module_answers_in_alike_by_units() {
    let files = [("shapes.velt", SHAPES), ("main.velt", MAIN)];
    let check = ["check", "main.velt"];
    let (whole_ok, _, whole) = velt(&files, false, &check);
    let (units_ok, _, units) = velt(&files, true, &check);
    assert!(whole_ok, "{whole}");
    assert!(units_ok, "{units}");
    assert_eq!(errors(&whole), errors(&units));
    assert_eq!(
        (made_rounds(&whole), made_rounds(&units)),
        (0, 0),
        "{units}"
    );
    let emit = ["build", "main.velt", "--emit", "vir"];
    let (_, whole_vir, whole) = velt(&files, false, &emit);
    let (_, units_vir, units) = velt(&files, true, &emit);
    let whole_vir = program_vir(&whole_vir);
    assert!(whole_vir.contains("_V3has("), "{whole}\n{whole_vir}");
    assert_eq!(whole_vir, program_vir(&units_vir), "{units}");
}

#[test]
fn a_literal_made_as_the_interface_in_any_module_keeps_the_error_by_units() {
    let made =
        "\nexport const made: Shape = { name: \"x\", label: \"y\", area: () => 1 } as Labelled;\n";
    // The maker beside the cast (a module checked before `main`), and after the `in` in `main`.
    let in_shapes = format!("{SHAPES}{made}");
    let in_main = format!("{MAIN}{made}");
    for files in [
        [("shapes.velt", in_shapes.as_str()), ("main.velt", MAIN)],
        [("shapes.velt", SHAPES), ("main.velt", in_main.as_str())],
    ] {
        let check = ["check", "main.velt"];
        let (whole_ok, _, whole) = velt(&files, false, &check);
        let (units_ok, _, units) = velt(&files, true, &check);
        assert!(!whole_ok && !units_ok, "{whole}\n{units}");
        assert!(
            whole.contains("main.velt:12:10: error: `in` with a key known only at run time"),
            "{whole}"
        );
        assert_eq!(errors(&whole), errors(&units));
        // One more round, which marks `Labelled` made, whichever is checked first.
        assert_eq!(
            (made_rounds(&whole), made_rounds(&units)),
            (1, 1),
            "{units}"
        );
    }
}

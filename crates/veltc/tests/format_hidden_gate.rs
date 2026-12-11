//! `%o`'s branches in the format glue only in a program with `%o` (#4584): `console.log("%o", x)`
//! inspects as Node's `showHidden: true, depth: 4`, which the glue reads from a mark bit of its
//! depth (velt_vir `glue/format.rs` `HIDDEN`). Sema's `Construct::FormatHidden`, present for a
//! literal `%o` or a format string known only when the program runs, gates those branches and
//! the `compact` check of the line breaking, so a program without `%o` has the glue it had before.

mod no_window;
mod test_dir;

/// The (debug) VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The functions of `vir` that are not std's: the program's own and its format glue.
fn glue(vir: &str) -> String {
    let mut keep = false;
    let mut out = String::new();
    for line in vir.lines() {
        if line.starts_with("fn#") {
            keep = !line.contains("_V3std");
        }
        if keep {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Does `line` test or clear `%o`'s mark (`HIDDEN`, 0x4000_0000) of a depth? (Drop glue compares
/// a count with the same number, which is no `bitand` or `bitxor`.)
fn reads_mark(line: &str) -> bool {
    (line.contains("bitand") || line.contains("bitxor")) && line.contains("1073741824_u32")
}

/// The lines of `glue` that read `%o`'s mark or make the calls only `%o` makes.
fn hidden_parts(glue: &str) -> usize {
    glue.lines()
        .filter(|l| {
            reads_mark(l) || l.contains("inspectLength(") || l.contains("inspectLayoutHidden(")
        })
        .count()
}

/// Classes with fields, arrays (empty ones too), a tuple, a map, an accessor and a regex.
const VALUES: &str = "class A {
  get g(): number {
    return 1;
  }
  xs: number[] = [1, 2];
  e: number[] = [];
  t: [number, string] = [1, \"a\"];
  m = new Map<string, number[]>();
}

class B {
  get only(): number {
    return 2;
  }
}

function show(a: A, b: B) {
  console.log(a, [a], { a: [[[[1]]]] }, b, /x/g);
  console.log(\"%O\", a);
}
";

#[test]
fn a_program_without_percent_o_has_none_of_its_glue() {
    let vir = vir_of(&format!("{VALUES}show(new A(), new B());\n"));
    let glue = glue(&vir);
    assert_eq!(hidden_parts(&glue), 0, "{glue}");
}

#[test]
fn a_literal_percent_o_brings_its_glue() {
    let src = format!("{VALUES}show(new A(), new B());\nconsole.log(\"%o\", new A());\n");
    let glue = glue(&vir_of(&src));
    assert!(glue.lines().any(reads_mark), "{glue}");
    assert!(glue.contains("inspectLength("), "{glue}");
    assert!(glue.contains("inspectLayoutHidden("), "{glue}");
}

#[test]
fn a_format_string_known_at_run_time_brings_its_glue() {
    // The format string reaches `console.log` through a parameter: std formats it when the
    // program runs, and its `%o` inspects the arguments at `%o`'s depth.
    let src = format!(
        "{VALUES}show(new A(), new B());\nfunction line(f: string) {{\n  console.log(f, new A());\n}}\nline(\"%o\");\n"
    );
    let glue = glue(&vir_of(&src));
    assert!(glue.lines().any(reads_mark), "{glue}");
}

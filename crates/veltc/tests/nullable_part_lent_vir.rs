//! A field's object that may be `null` is lent to a call without a count where nothing the call does
//! gives the field another value (velt_vir `lower/stabilize.rs`, `lower/lent_read.rs`), as one that may
//! not be: `walk(n.next)` of a list or a tree. The golden `lang/nullable_part_taken` checks that one
//! which is taken away during the call stays readable; this checks that the count is gone.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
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

/// The body of the function of `vir` whose name has `name` in it.
fn body_of<'a>(vir: &'a str, name: &str) -> &'a str {
    let start = (vir.lines())
        .find(|l| l.starts_with("fn#") && l.contains(name))
        .and_then(|l| vir.find(l))
        .unwrap_or_else(|| panic!("no {name} in {vir}"));
    let body = &vir[start..];
    &body[..body.find("\n}").unwrap_or(body.len())]
}

/// The releases in `body`, each of a count it took.
fn releases(body: &str) -> usize {
    body.matches("_Gdrop").count()
}

/// A list whose links are assigned, in a program that holds its nodes more than once.
const LIST: &str = "
type Row = { v: number; next: Row | null; top: Row | null };

function list(n: number): Row {
  const first: Row = { v: 0, next: null, top: null };
  let cur = first;
  for (let i = 1; i < n; i++) {
    const x: Row = { v: i, next: null, top: first };
    cur.next = x;
    cur = x;
  }
  return first;
}
";

fn program(rest: &str) -> String {
    vir_of(&format!("{LIST}{rest}"))
}

#[test]
fn a_child_that_may_be_null_is_lent_to_a_walk() {
    let vir = program(
        "function sum(r: Row | null): number { return r === null ? 0 : below(r); }
         function below(r: Row): number { return r.v + sum(r.next); }
         function same(a: Row | null, b: Row | null): boolean {
           return a === null || b === null ? a === b : alike(a, b);
         }
         function alike(a: Row, b: Row): boolean { return Object.is(a.v, b.v) && same(a.next, b.next); }
         function main() { console.log(sum(list(4)), same(list(3), list(3))); }
         main();",
    );
    for name in ["below(", "alike("] {
        let body = body_of(&vir, name);
        assert_eq!(releases(body), 0, "{body}");
    }
}

#[test]
fn a_child_the_walk_takes_away_keeps_its_count() {
    let vir = program(
        "const rows: Row[] = [];
         function cut(r: Row | null): number { rows[0].next = null; return r === null ? 0 : r.v; }
         function below(r: Row): number { return cut(r.next); }
         function main() { const r = list(4); rows.push(r); console.log(below(r)); }
         main();",
    );
    let body = body_of(&vir, "below(");
    assert!(releases(body) > 0, "{body}");
}

#[test]
fn a_deep_comparison_is_lent_what_it_compares() {
    let vir = program(
        "function main() { console.log(deepEqual(list(4), list(4))); }
         main();",
    );
    let body = body_of(&vir, "r1__0__equalByContent(");
    assert_eq!(releases(body), 0, "{body}");
}

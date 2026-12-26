//! An assignment into an object literal stored in another (`this.stats.sent = f()`) in a program
//! too large for the search for what `f` may replace (velt_sema `replaced_holders`): the line is no
//! error there, and writes into the object it named, as in Node (#6935).

use std::fmt::Write;

mod no_window;
mod test_dir;

/// `n` types, and `n` generic functions that call one another with each: `n * n` instances, more
/// than the search visits at 160.
fn calls(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        writeln!(s, "class T{i} {{ n = {i}; }}").unwrap();
        let next = match i + 1 < n {
            true => format!("f{}<T>(x)", i + 1),
            false => "1".to_string(),
        };
        writeln!(s, "function f{i}<T>(x: T): number {{ return {next}; }}").unwrap();
    }
    s.push_str("function all(): number {\n  let s = 0;\n");
    for i in 0..n {
        writeln!(s, "  s += f0(new T{i}());").unwrap();
    }
    s.push_str("  return s;\n}\n");
    s
}

/// What `src` prints, or what `velt run` says of it.
fn run(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .env("VELT_DEBUG_ALLOC", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    match out.status.success() {
        true => String::from_utf8_lossy(&out.stdout).into_owned(),
        false => String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// A field nothing replaces: accepted whatever the size.
#[test]
fn a_line_is_valid_whatever_the_size_of_the_program() {
    let program = |n: usize| {
        format!(
            "{}class R {{
  readonly stats = {{ sent: 0, more: 0 }};
  other = {{ sent: 0 }};
  reset(): void {{ this.other = {{ sent: 0 }}; }}
  draw(sent: number): void {{
    this.stats.sent = all() + sent;
    this.other.sent = all() - sent;
  }}
}}
const r = new R();
r.reset();
r.draw(2);
console.log(r.stats.sent, r.other.sent);
",
            calls(n)
        )
    };
    assert_eq!(run(&program(8)), "10 6\n");
    assert_eq!(run(&program(160)), "162 158\n");
}

/// A right-hand side that does replace the object, where the search ends before it is seen: the
/// value goes into the object of before, not into the new one.
#[test]
fn a_replacement_the_search_misses_leaves_the_new_object_alone() {
    let src = format!(
        "{}class R {{
  stats = {{ sent: 1, more: 0 }};
  reset(): number {{ this.stats = {{ sent: 50, more: 1 }}; return 1; }}
  draw(): void {{ this.stats.sent = this.reset() + all(); }}
}}
const r = new R();
r.draw();
console.log(r.stats.sent, r.stats.more);
",
        calls(160)
    );
    assert_eq!(run(&src), "50 1\n");
}

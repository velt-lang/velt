//! The size of a function whose n values may each throw (#6744). Each error's exit wrote out the
//! drops of every value made before it, so a literal of n such fields, and `{ ...a, ...b }` of a
//! type with n optional fields in a program with a proxy, had n * n / 2 of them: the spread of 80
//! fields was 86,000 lines of VIR. The exits share their clean-up now, and the fields a later
//! spread sets on the object just made are plain writes. The check: twice the fields give about
//! twice the lines, and a field costs few. A spread of many optional fields copies them by a function
//! of the type (velt_vir spread_run.rs), so a second spread of the type adds little.

mod no_window;
mod test_dir;

/// The lines of the function `probe` in the VIR of `src`.
fn probe_lines(src: &str) -> usize {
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
    let vir = String::from_utf8_lossy(&out.stdout);
    let lines = vir
        .lines()
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(" _V5probe(")))
        .take_while(|l| *l != "}")
        .count();
    assert!(lines > 0, "no function `probe` in the VIR");
    lines
}

/// Asserts that `program(2n)` has at most 2.3 times the lines of `program(n)`, and at most
/// `each` lines per field.
fn linear(program: impl Fn(usize) -> String, n: usize, each: usize) {
    let (one, two) = (probe_lines(&program(n)), probe_lines(&program(2 * n)));
    assert!(
        two * 10 <= one * 23,
        "{one} lines for {n} fields, {two} for {}",
        2 * n
    );
    assert!(
        two <= each * 2 * n,
        "{two} lines for {} fields, over {each} each",
        2 * n
    );
}

fn fields(n: usize, field: impl Fn(usize) -> String) -> String {
    (0..n).map(field).collect::<Vec<_>>().join(", ")
}

/// `return { f0: text(0), f1: text(1), … }` with `text` throwing, in a `try` or not.
fn literal(n: usize, caught: bool) -> String {
    let ty = fields(n, |i| format!("f{i}: string"));
    let lit = fields(n, |i| format!("f{i}: text({i})"));
    let body = match caught {
        true => format!("try {{ return {{ {lit} }}; }} catch (e) {{ return null; }}"),
        false => format!("return {{ {lit} }};"),
    };
    format!(
        "function text(i: number): string {{
  if (i > 1000) throw new RangeError(\"big\");
  return \"t\" + i;
}}
type Wide = {{ {ty} }};
function probe(): Wide | null {{ {body} }}
console.log(probe()?.f0);
"
    )
}

/// `{ ...a, ...b }` of `n` optional fields, in a program whose proxies' traps may throw.
fn spread(n: usize) -> String {
    let ty = fields(n, |i| format!("f{i}?: string"));
    format!(
        "type Wide = {{ {ty} }};
function probe(a: Wide, b: Wide): Wide {{ return {{ ...a, ...b }}; }}
const p: Wide = new Proxy<Wide>({{ f0: \"a\" }}, {{
  get(t, k, r) {{
    if (k === \"no\") throw new RangeError(\"no\");
    return Reflect.get(t, k, r);
  }},
}});
console.log(probe(p, {{ f1: \"b\" }}).f0);
"
    )
}

/// `count` spreads `{ ...a, ...b }` of 40 optional fields in one function; `traps`: in a program
/// whose proxies' traps may throw.
fn spreads(count: usize, traps: bool) -> String {
    let ty = fields(40, |i| format!("f{i}?: string"));
    let each = fields(count, |_| "{ ...a, ...b }".into());
    let p = match traps {
        true => {
            "new Proxy<Wide>({ f0: \"a\" }, {
  get(t, k, r) {
    if (k === \"no\") throw new RangeError(\"no\");
    return Reflect.get(t, k, r);
  },
})"
        }
        false => "{ f0: \"a\" }",
    };
    format!(
        "type Wide = {{ {ty} }};
function probe(a: Wide, b: Wide): Wide[] {{ return [{each}]; }}
const p: Wide = {p};
console.log(probe(p, {{ f1: \"b\" }}).length);
"
    )
}

/// One spread of `count` sources of 40 optional fields each, in a program whose proxies' traps may throw.
fn sources(count: usize) -> String {
    let ty = fields(40, |i| format!("f{i}?: string"));
    let list = |of: fn(usize) -> String| (0..count).map(of).collect::<Vec<_>>().join(", ");
    let (params, spread) = (
        list(|i| format!("s{i}: Wide")),
        list(|i| format!("...s{i}")),
    );
    format!(
        "type Wide = {{ {ty} }};
function probe({params}): Wide {{ return {{ {spread} }}; }}
const p: Wide = new Proxy<Wide>({{ f0: \"a\" }}, {{
  get(t, k, r) {{
    if (k === \"no\") throw new RangeError(\"no\");
    return Reflect.get(t, k, r);
  }},
}});
console.log(probe({}).f0);
",
        list(|_| "p".into())
    )
}

/// The lines each spread after the first adds to its function, a field.
fn added(traps: bool) -> usize {
    (probe_lines(&spreads(3, traps)) - probe_lines(&spreads(1, traps))) / 2 / 40
}

#[test]
fn a_literal_whose_fields_throw_is_linear() {
    linear(|n| literal(n, false), 20, 45);
}

#[test]
fn a_literal_whose_fields_throw_to_a_catch_is_linear() {
    linear(|n| literal(n, true), 20, 45);
}

#[test]
fn a_spread_over_a_spread_is_linear() {
    linear(spread, 20, 100);
}

/// Its optional fields are copied by a function of the type: a field was 49 lines in each spread
/// without a proxy, 91 with one.
#[test]
fn a_spread_calls_a_function_of_its_type() {
    let (plain, traps) = (added(false), added(true));
    assert!(plain <= 15 && traps <= 32, "{plain} and {traps}");
}

/// However many sources one spread has: from the third on a field was 30 lines more for each, and the time to
/// find out grew with the square of them all.
#[test]
fn a_spread_of_many_sources_calls_it_for_each() {
    let each = (probe_lines(&sources(6)) - probe_lines(&sources(2))) / 4 / 40;
    assert!(each <= 12, "{each} lines a field");
}

//! A borrowed param is neither `readonly` nor `frozen` in a function that may run a hook of the
//! program on it (velt_vir param_attrs.rs, #4475): `${q}` of a `q: T` runs the class's
//! `toString`, which may write `this`, while sema infers `q` unchanged. The goldens
//! `lang/hook_writes_borrowed_param*.velt` check that such programs print what Node prints, but
//! whether a release build shows the stale read depends on what LLVM inlines; this checks the
//! attributes themselves, and that a program whose classes have no hook keeps them.

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The VIR (before `velt_opt`) of the program `src`, written to a fresh file.
fn vir(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("velt-hook-param-attrs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join(format!("{name}.velt"));
    std::fs::write(&input, src).unwrap();
    let opts = BuildOptions {
        input,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// The printed params of the first function whose header contains `func` and `inst` (an
/// instance's type argument, or "" for any).
fn params<'v>(vir: &'v str, func: &str, inst: &str) -> Vec<&'v str> {
    let mut lines = vir.lines();
    lines
        .find(|l| l.starts_with("fn#") && l.contains(func) && l.contains(inst))
        .unwrap_or_else(|| panic!("no function {func} ({inst}) in\n{vir}"));
    lines
        .take_while(|l| l.trim_start().starts_with("param "))
        .collect()
}

fn attrs_free(ps: &[&str]) -> bool {
    ps.iter()
        .all(|p| !p.contains("readonly") && !p.contains("frozen"))
}

/// After `prelude`, a class `C` whose method `hook` writes `this.c` and returns `value`, a
/// converter `conv` of a `T`, and a caller that keeps `w.c` across the conversion of `q`.
fn program(prelude: &str, hook: &str, value: &str, conv: &str) -> String {
    format!(
        "
{prelude}
class Inner {{ s: string = \"a\"; }}
class C {{
  c: Inner = new Inner();
  xs: Inner[] = [new Inner(), new Inner()];
  {hook} {{ this.c = this.xs[0]; return {value}; }}
}}
function conv<T>(q: T): number {{ {conv} }}
function keeps(w: C, q: C): number {{ const x = w.c; conv(q); return x.s.length; }}
function main() {{
  const a = new C();
  const b = new C();
  console.log(keeps(a, b), a.c === a.xs[0]);
}}
"
    )
}

/// Node's `util.inspect.custom`, the key of the inspect hook `console.log` calls.
const CUSTOM: &str = "const custom = Symbol.for(\"nodejs.util.inspect.custom\");";

#[test]
fn params_a_hook_may_write_are_not_readonly() {
    let mut wrong = vec![];
    for (name, prelude, hook, value, conv) in [
        (
            "template",
            "",
            "toString(): string",
            "\"t\"",
            "return `${q}`.length;",
        ),
        (
            "string_call",
            "",
            "toString(): string",
            "\"s\"",
            "return String(q).length;",
        ),
        (
            "concat",
            "",
            "toString(): string",
            "\"c\"",
            "return (\"\" + q).length;",
        ),
        (
            "number_call",
            "",
            "valueOf(): number",
            "5",
            "return Number(q);",
        ),
        (
            "loose_eq",
            "",
            "valueOf(): number",
            "5",
            "return q == (5 as unknown) ? 1 : 0;",
        ),
        (
            "json",
            "",
            "toJSON(): string",
            "\"j\"",
            "return JSON.stringify(q).length;",
        ),
        (
            "inspect",
            CUSTOM,
            "[custom](): string",
            "\"i\"",
            "console.log(q); return 1;",
        ),
    ] {
        let src = program(prelude, hook, value, conv);
        let v = vir(name, &src);
        let conv = params(&v, "conv", "C");
        if !attrs_free(&conv) {
            wrong.push(format!("{name}: conv's params {conv:?}"));
        }
        // `keeps(w, q)`: `q` is written through the hook, and `w` may be the same object unless
        // sema infers `q` modified (`noalias`: the exclusivity check keeps `w` apart then).
        let keeps = params(&v, "keeps", "");
        let apart = keeps.get(1).is_some_and(|q| q.contains("noalias"));
        let checked = if apart { &keeps[1..] } else { &keeps[..] };
        if !attrs_free(checked) {
            wrong.push(format!("{name}: keeps' params {keeps:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn params_of_classes_without_hooks_stay_readonly() {
    // The same conversions of a class without a hook: nothing the program declares can run.
    let src = program("", "name(): string", "\"n\"", "return `${q}`.length;");
    let v = vir("no_hook", &src);
    let keeps = params(&v, "keeps", "");
    assert!(keeps.iter().all(|p| p.contains("readonly")), "{keeps:?}");
}

#[test]
fn params_of_classes_whose_hook_writes_nothing_stay_readonly() {
    // A `toString` that only reads `this` (as std's `RegExp.toString` does): no write to fear.
    let src = program("", "toString(): string", "\"r\"", "return `${q}`.length;")
        .replace("this.c = this.xs[0]; ", "");
    let v = vir("hook_reads", &src);
    let keeps = params(&v, "keeps", "");
    assert!(keeps.iter().all(|p| p.contains("readonly")), "{keeps:?}");
}

#[test]
fn params_of_functions_running_no_code_stay_readonly() {
    // A class with a hook, but a function that only reads it: it calls nothing unknown.
    let src = "
class Inner { s: string = \"a\"; }
class C {
  c: Inner = new Inner();
  xs: Inner[] = [new Inner(), new Inner()];
  toString(): string { this.c = this.xs[0]; return \"t\"; }
}
function reads(w: C, q: C): number { return w.c.s.length + q.c.s.length; }
function main() {
  const a = new C();
  const b = new C();
  console.log(reads(a, b), `${a}`);
}
";
    let v = vir("runs_no_code", src);
    let reads = params(&v, "reads", "");
    assert!(reads.iter().all(|p| p.contains("readonly")), "{reads:?}");
}

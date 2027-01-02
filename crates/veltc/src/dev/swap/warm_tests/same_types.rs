//! The types a reload comes to against those of the check it starts from: lowering keeps what it
//! has only when each type keeps its number (`velt_vir` `lower/kept.rs`). A tool for programs
//! outside this repository, too.

use super::*;

/// Checks each of the program's own functions and constants again, unedited, one at a time (at most
/// `VELT_WARM_EDITS`, spread over the program; 40), and prints what is first another in each body than
/// in the check's own, or the first type of the program that is: `VELT_WARM_PROGRAM=<main.velt>`
/// (or several, as in `PATH`) `cargo test -p veltc --lib unedited_bodies_of_a_program -- --ignored
/// --nocapture`.
#[test]
#[ignore = "a tool: needs VELT_WARM_PROGRAM"]
fn unedited_bodies_of_a_program_come_to_the_same_types() {
    let input = std::env::var_os("VELT_WARM_PROGRAM").expect("VELT_WARM_PROGRAM");
    let most: usize = (std::env::var("VELT_WARM_EDITS").ok())
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    let mut all = vec![];
    for input in std::env::split_paths(&input) {
        // (One that is no program says so.)
        let found = std::panic::catch_unwind(|| differences(&input, most)).unwrap_or_default();
        all.extend(
            found
                .into_iter()
                .map(|d| format!("{}: {d}", input.display())),
        );
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
}

/// Programs a function of which came to other types when checked again: its entries went to the
/// ends of the lists the passes walk, its conversions got new numbers, or asking what it throws
/// made an error union before the passes'. In the last two what the JSX runtime
/// takes was tested once for the program, in the function checked first, which kept the test's
/// variables: no value of it was free to change at its first save.
#[test]
fn unedited_bodies_of_goldens_come_to_the_same_types() {
    for name in [
        "std/map_set_iterator_helpers.velt",
        "lang/pattern_names_loop.velt",
        "lang/closure_nested_assigns_capture.velt",
        "std/child_exec_sync_options.velt",
        "lang/iface_accessor_throws_converted.velt",
        "lang/record_shaped_closures.velt",
        "lang/union_generic_typeof_view.velt",
        "lang/jsx_intrinsic_attributes_order.velt",
        "lang/jsx_intrinsic_attributes_spread.velt",
    ] {
        let input = format!("{}/../../tests/golden/{name}", env!("CARGO_MANIFEST_DIR"));
        let different = differences(Path::new(&input), 3);
        assert!(different.is_empty(), "{name}: {}", different.join("\n"));
    }
}

/// What each reload of an unedited function of `input` has other than the cold check.
fn differences(input: &Path, most: usize) -> Vec<String> {
    let args = crate::cli::BuildArgs {
        input: Some(input.to_path_buf()),
        ..Default::default()
    };
    let opts = crate::commands::build_options(&args).unwrap_or_else(|e| panic!("{e}"));
    let cold_build = || {
        let mut sess = Session::new();
        sess.keep_check = true;
        sess.keep_lowering = true;
        sess.counted_seed = Some(velt_vir::CountedSeed::default());
        if let Err(e) = driver::compile_for_jit(&mut sess, &opts) {
            panic!("{e:?}\n{}", sess.render_diagnostics());
        }
        sess
    };
    let mut sess = cold_build();
    if sess.kept.is_none() {
        // A generator ran: the next build uses its code from the cache.
        sess = cold_build();
    }
    let kept = sess.kept.take().expect("the check is kept");
    let lowering = sess.kept_lowering.take().expect("the lowering is kept");
    let cold = lowering.hir();
    let names = kept.own_code();
    // As a warm reload asks for it (`driver/warm.rs`).
    let warm_opts = velt_sema::CheckOptions {
        require_main: true,
        jit: true,
        supervised: true,
        ..Default::default()
    };
    let step = (names.len() / most.max(1)).max(1);
    let (mut out, mut same, mut refused) = (vec![], 0, 0);
    for name in names.iter().step_by(step) {
        match kept.reload_unchanged(std::slice::from_ref(name), warm_opts) {
            Err(why) => {
                refused += 1;
                eprintln!("{name}: refused: {why}");
            }
            Ok((warm, body)) => match body.or_else(|| velt_vir::other_types(cold, &warm)) {
                Some(why) => out.push(format!("{name}: {why}")),
                None => same += 1,
            },
        }
    }
    eprintln!(
        "{}: {} bodies, {same} the same, {refused} refused, {} with other types",
        input.display(),
        names.len(),
        out.len()
    );
    out
}

/// How the first edit of `src` came out: whether it was spliced into the running version's lowering,
/// and why not. `Differential` compares its program with a cold build's.
fn spliced(src: &str, from: &str, to: &str) -> Result<(), String> {
    assert!(src.contains(from), "{from}");
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    match d.reload(&[("main.velt", &src.replacen(from, to, 1))]) {
        Reload::Warm => d.whole.map_or(Ok(()), Err),
        Reload::Refused(why) => Err(format!("refused: {why}")),
    }
}

/// An object literal used as an interface has a class, methods and an implementation of its own:
/// the body checked again gives it the same ones, whatever the interface's members are.
#[test]
fn literals_that_implement_an_interface_keep_their_types() {
    let head = "interface Topic<T> {
  readonly size: number;
  name: string;
  note?: string;
  publish(x: T): string;
  later(x: T): Promise<T>;
}
function use(t: Topic<string>): string {
  t.name = t.name + \"!\";
  return t.publish(\"x\") + t.size + t.name + (t.note ?? \"-\");
}
";
    let literals = [
        "{ size: 1, name: \"n\", publish: (x) => \"was\" + x, later: async (x) => x }",
        "{ get size() { return n; }, name: \"n\", publish(x) { return \"was\" + x; }, later: async (x) => { if (x === \"\") throw new Error(\"no\"); return x; } }",
        "{ size: 2, name: \"n\", publish(x) { return \"was\" + this.name + x; }, later: async (x) => x, note: \"y\" }",
    ];
    for lit in literals {
        // Two of them, and generic code, whose definitions the passes make later than the bodies'.
        let src = format!(
            "{head}async function main() {{
  const t = made(1);
  const a: any = t;
  console.log(use(t), use(made(0)), await t.later(\"z\"), a.size);
}}
function made(n: number): Topic<string> {{
  const t: Topic<string> = {lit};
  const u: Topic<string> = {lit};
  return n > 0 ? t : u;
}}
"
        );
        for to in ["\"now\"", "\"is now\""] {
            assert_eq!(spliced(&src, "\"was\"", to), Ok(()), "{to} in {lit}");
        }
    }
}

/// The adapter that gives an interface value as the same interface with other arguments is one for
/// the program, made with the first use: it stays whole for the others, where that use is moved,
/// and an edit that takes it away refuses.
#[test]
fn an_adapter_stays_whole_for_its_other_uses() {
    let src = "interface Box<T> { get(): T; put(x: string): void }
class S implements Box<string> {
  v = \"s\";
  get(): string { return this.v; }
  put(x: string): void { this.v = x; }
}
function show(b: Box<string | number>): string { return `${b.get()}`; }
function other(s: Box<string>): string { return \"other \" + show(s); }
function main() { const s: Box<string> = new S(); console.log(first(s), other(s)); }
function first(s: Box<string>): string { return \"first \" + show(s); }
";
    for (from, to) in [
        ("\"other \" + show(s)", "\"o\" + show(s) + 1"),
        ("\"first \"", "\"at first \""),
        ("\"first \" + show(s)", "\"first \" + s.get()"),
    ] {
        let out = edit(src, from, to);
        assert!(matches!(out[0], Reload::Warm), "{to}: {out:?}");
    }
    let out = edit(src, "\"other \" + show(s)", "\"other \" + s.get()");
    refused(&out, "an interface is first used");
    // And one that gives it an earlier first use (the edit undone).
    refused(&out[1..], "an interface is first used");
}

/// A literal with accessors and no expected type has an interface of its own, and a conversion in
/// generic code a requirement of its own: both are the ones they were.
#[test]
fn a_literals_own_interface_and_a_generic_conversion_keep_their_types() {
    let head = "function use(x: any): string { return JSON.stringify(x); }
interface Topic { publish(x: string): string }
function of(n: number): Topic { return { publish: (x) => x + n }; }
";
    let bodies = [
        "function made(n: number): string {
  const o = { get value() { return n + 1; }, set value(v: number) { n = v; }, text: \"was\" };
  o.value = 4;
  const p = { count: 0, add() { this.count += n; return this; } };
  return o.text + o.value + p.add().add().count + use(o);
}
",
        "function merged<T extends { a: number }>(x: T): T & { b: string } {
  const u: unknown = x;
  return { ...x, b: \"was\" + (u === null) };
}
function made(n: number): string { const m = merged({ a: n, c: true }); return m.b + m.a + m.c; }
",
    ];
    for body in bodies {
        let src = format!(
            "{head}function main() {{ console.log(made(1), of(2).publish(\"q\")); }}\n{body}"
        );
        assert_eq!(spliced(&src, "\"was\"", "\"now\""), Ok(()), "{body}");
    }
}

/// An edit that gives a member of such a literal another type is no warm one: what was found out
/// of the interface is kept by its number.
#[test]
fn a_literals_own_interface_of_another_type_refuses() {
    let src = "function main() {
  const o = { get value() { return 1; }, name: \"n\" };
  console.log(o.value, o.name);
}
";
    let out = edit(src, "return 1;", "return \"1\";");
    refused(&out, "an object literal with accessors");
}

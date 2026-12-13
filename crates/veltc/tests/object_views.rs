//! Views of objects (#4709, velt_sema `view_refusal.rs`): only the casts the program writes
//! make them. A program that does what a view can't take makes none and is the program it is
//! without them, down to its VIR.

mod no_window;
mod test_dir;

/// Conversions to the type of the cast that makes a view, which copy their objects.
const OTHERS: &str = "interface Helper { isServer: boolean; ctx?: { url: string } }
interface P { h: Helper }
const make = () => ({ h: { isServer: true, ctx: { url: \"/\" } }, z: 1 });
const o = make();
const u: unknown = o;
const c = u as P;
c.h.isServer = false;
console.log(\"cast\", o.h.isServer);
function set(name: string, q: ReturnType<typeof make>, p: P): void {
  p.h.isServer = false;
  console.log(name, q.h.isServer);
}
const a = make();
const list: unknown = [a];
set(\"element\", a, (list as P[])[0]);
const b = make();
const record: unknown = { b };
set(\"value\", b, (record as Record<string, P>)[\"b\"]);
const d = make();
const f: any = (p: P) => set(\"parameter\", d, p);
f(d);
const e = make();
const any: any = e;
const p: P = any;
set(\"assigned\", e, p);
";

/// What the program `src` prints, with or without views.
fn output_of(src: &str, views: bool) -> String {
    let dir = test_dir::TestDir::new();
    // A cached build would be the other run's: each has a source of its own.
    std::fs::write(dir.path().join("main.velt"), format!("{src}// {views}\n")).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"]).current_dir(dir.path());
    match views {
        true => cmd.env_remove("VELT_NO_OBJECT_VIEWS"),
        false => cmd.env("VELT_NO_OBJECT_VIEWS", "1"),
    };
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

#[test]
fn only_the_cast_makes_a_view_of_its_type() {
    let (with, without) = (output_of(OTHERS, true), output_of(OTHERS, false));
    let others = "element true\nvalue true\nparameter true\nassigned true\n";
    assert_eq!(with, format!("cast false\n{others}"));
    assert_eq!(without, format!("cast true\n{others}"));
}

/// The VIR of the golden `lang/<name>`, with or without views.
fn vir_of(name: &str, views: bool) -> String {
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang")
        .join(format!("{name}.velt"));
    vir_of_source(name, &std::fs::read_to_string(golden).unwrap(), views)
}

/// The VIR of the program `src` (`name` in messages), with or without views.
fn vir_of_source(name: &str, src: &str, views: bool) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path());
    match views {
        true => cmd.env_remove("VELT_NO_OBJECT_VIEWS"),
        false => cmd.env("VELT_NO_OBJECT_VIEWS", "1"),
    };
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_refused_program_is_the_program_without_views() {
    for name in [
        "object_view_refused_absent_delete",
        "object_view_refused_any",
        "object_view_refused_any_delete",
        "object_view_refused_any_held",
        "object_view_refused_class_delete",
        "object_view_refused_class_enum",
        "object_view_refused_class_literal",
        "object_view_refused_class_throws",
        "object_view_refused_delete",
        "object_view_refused_fn",
        "object_view_refused_frozen",
        "object_view_refused_frozen_part",
        "object_view_refused_getter",
        "object_view_refused_key",
        "object_view_refused_param",
        "object_view_refused_readonly",
        "object_view_refused_record",
        "object_view_refused_record_delete",
        "object_view_refused_set",
        "object_view_refused_throws",
        "object_view_refused_wider",
    ] {
        let (with, without) = (vir_of(name, true), vir_of(name, false));
        assert!(with == without, "{name} differs from itself without views");
        assert!(!with.contains("proxyView"), "{name} makes views");
    }
}

/// The glue converting an `any` to the type `R` of the other conversions, in a program that
/// makes a view elsewhere.
#[test]
fn other_conversions_are_those_of_a_program_without_views() {
    let glue = |vir: &str| -> Vec<String> {
        vir.split("\nfn#")
            .filter(|f| {
                let head = f.lines().next().unwrap_or("");
                head.contains("_Ganyunbox_") && head.contains("x_3f") && !head.contains("isServer")
            })
            .map(|f| {
                let mut body = f.lines().skip(1).map(number_free).collect::<Vec<_>>();
                body.retain(|l| !l.is_empty());
                body.join("\n")
            })
            .collect()
    };
    let (with, without) = (
        vir_of("object_view_sites", true),
        vir_of("object_view_sites", false),
    );
    assert!(with.contains("proxyView") && !without.contains("proxyView"));
    let (with, without) = (glue(&with), glue(&without));
    assert!(!with.is_empty(), "no conversion to `R`");
    assert!(with == without, "a conversion to `R` differs beside a view");
}

/// Plain objects written as text beside a view (#4795): only a view goes through `any`, after a
/// test of a bit, so a function writing objects of a type no view is made at writes them as a
/// program without views does.
const PLAIN_TEXT: &str = "class A {
  y = 1;
  toString(): string {
    return \"a\" + this.y;
  }
}
const v = new A() as unknown as { y: number };
console.log(`${v}`, v + \"\");
function show(p: { x: number }): string {
  return `${p}` + String(p) + (p + \"\");
}
console.log(show({ x: 1 }));
";

#[test]
fn plain_objects_beside_a_view_are_written_without_any() {
    let with = vir_of_source("plain text", PLAIN_TEXT, true);
    assert!(with.contains("proxyView"), "the program makes no view");
    // `fn#<n> <linkage> <name>(...` heads; calls name the number.
    let funcs: Vec<&str> = with.split("\nfn#").skip(1).collect();
    let name_of = |n: &str| -> String {
        let head = funcs.iter().map(|f| f.lines().next().unwrap_or(""));
        let found = head.into_iter().find(|h| h.split(' ').next() == Some(n));
        found.unwrap_or("").to_string()
    };
    let body = funcs
        .iter()
        .find(|f| f.lines().next().is_some_and(|h| h.contains("4show")))
        .expect("no `show` in the VIR");
    let called: Vec<String> = body
        .split("fn#")
        .skip(1)
        .map(|c| {
            c.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .map(|n| name_of(&n))
        .collect();
    for hook in ["anyString", "anyConcatText"] {
        let through = called.iter().any(|c| c.contains(hook));
        assert!(!through, "`show` writes through `{hook}`: {called:?}");
    }
    assert!(
        called.iter().any(|c| c.contains("strPushText")),
        "{called:?}"
    );
}

/// `line` without the numbers of functions, which differ between programs.
fn number_free(line: &str) -> String {
    line.chars().filter(|c| !c.is_ascii_digit()).collect()
}

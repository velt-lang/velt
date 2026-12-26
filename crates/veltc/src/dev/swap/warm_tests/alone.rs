//! Reloads that check the edited functions alone, over the kept check's finished program
//! (`velt_sema` `kept_unit`): each version is the cold build's, and none goes through the whole
//! program.

use super::{Differential, Reload};

/// `src` with each of `edits` made after the one before, and every one checked alone.
fn alone(src: &str, edits: &[(&str, &str)]) {
    let mut d =
        Differential::start_with(&[("main.velt", src)], "main.velt", true).expect("it builds");
    let mut now = src.to_string();
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.alone, Some(Ok(())), "{to}");
    }
}

/// How a call passes an argument is found after all bodies are checked: a body checked again reads
/// its callees as they are written, as it did the first time (it once moved `w`, which `new` takes,
/// and the version had a copy the cold one has not).
#[test]
fn an_edited_body_reads_its_callees_as_written() {
    alone(
        "function main() {
  const w = new Uint8Array(4);
  w[0] = 5;
  const copy = (x: number): number => {
    const v = new Uint8Array(w);
    v[0] = v[0] + x;
    return v[0];
  };
  console.log(copy(1), copy(1));
}
",
        &[("v[0] + x", "v[0] - x"), ("v[0] - x", "v[0] - x * 2 + x")],
    );
}

/// An object type that an extension of it is read through has room for the extension's fields in the
/// finished program: the edited code finds the fields where they are there.
#[test]
fn an_edit_in_a_program_with_widened_layouts_is_checked_alone() {
    alone(
        "interface Vnode { type: string; text: string }
interface RouteNode extends Vnode { dom?: number; ns?: boolean }
function tag(n: Vnode): string {
  const r = n as RouteNode;
  r.dom = 3;
  return `${r.type} ${r.dom} ${r.ns}`;
}
function make(t: string): Vnode { return { type: t, text: t + \"!\" }; }
function text(n: Vnode): string { const { text, type } = n; return text + type; }
const first = (): Vnode => ({ type: \"f\", text: \"g\" + \"h\" });
function main() {
  const n = make(\"a\");
  console.log(tag(n), n.text, make(\"b\").type, text(n), first().text);
}
",
        &[
            ("t + \"!\"", "t + \"?\" + t.length"),
            ("return text + type", "return type + text + type"),
            ("r.dom = 3;", "r.dom = 3 + n.text.length; r.ns = true;"),
            ("\"g\" + \"h\"", "\"g\" + \"h\" + (1 + 2)"),
        ],
    );
}

/// The slots of imported modules' top-level statements are made after the bodies are checked: a unit
/// finds the program's (it once made them again).
#[test]
fn an_edit_in_a_program_with_top_level_statements_elsewhere_is_checked_alone() {
    let lib = "let started = 0;
started += 1;
export function count(n: number): number { return started + n; }
";
    let main = "import { count } from \"./lib\";
function main() { console.log(count(1)); }
";
    let files = [("main.velt", main), ("lib.velt", lib)];
    let mut d = Differential::start_with(&files, "main.velt", true).expect("it builds");
    for (file, text) in [
        ("lib.velt", lib.replace("started + n", "started + n * 2")),
        ("main.velt", main.replace("count(1)", "count(1) + 1")),
    ] {
        let out = d.reload(&[(file, &text)]);
        assert!(matches!(out, Reload::Warm), "{file}: {out:?}");
        assert_eq!(d.alone, Some(Ok(())), "{file}");
    }
}

/// A type that depends on a type parameter is reduced for each call's type arguments: the edited code
/// may use those the program has. (A new one changes the type tables, which is checked cold.)
#[test]
fn an_edit_that_uses_a_reduced_type_is_checked_alone() {
    alone(
        "type Elem<T> = T extends readonly (infer U)[] ? U : T;
function pick<T>(xs: T, e: Elem<T>): Elem<T> { return e; }
function shown(): string { return `${pick([1], 2)}`; }
function main() { console.log(shown(), pick(\"a\", \"b\"), pick([1] as readonly number[], 3)); }
",
        &[
            ("pick([1], 2)", "pick([1], 2 + 3)"),
            ("pick([1], 2 + 3)", "pick(\"x\", \"y\" + pick([1], 2))"),
        ],
    );
}

/// The functions that give the defaults of the program's arrows to a call through an `any` are the
/// finished program's (the unit once made those of every arrow again).
#[test]
fn an_edit_beside_an_arrow_with_a_default_is_checked_alone() {
    alone(
        "function by(): any { return (x: number, by = 2) => x * by; }
function shown(n: number): string { return `${n}`; }
function main() { console.log(shown(1), by()(3), by()(3, 4)); }
",
        &[
            ("return `${n}`", "return `${n + 1}` + n"),
            ("`${n + 1}` + n", "`${n + 1}` + (n - 1)"),
        ],
    );
}

/// An edit that concerns more than its function goes through the whole program, and says so.
#[test]
fn an_edit_that_changes_what_others_see_is_checked_in_the_whole_program() {
    let src = "class Box { items: string[] = [\"a\"]; }
function touch(b: Box): number { return b.items.length; }
function main() { const b = new Box(); console.log(touch(b), b.items.length); }
";
    let mut d =
        Differential::start_with(&[("main.velt", src)], "main.velt", true).expect("it builds");
    let writes = src.replace("return b", "b.items.push(\"b\"); return b");
    // Only the lowering is asked: the summary says the interface of `touch` changed.
    d.interfaces = None;
    let out = d.reload(&[("main.velt", &writes)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let why = d.alone.clone().and_then(Result::err).unwrap_or_default();
    assert!(why.contains("`touch`"), "{:?}", d.alone);
}

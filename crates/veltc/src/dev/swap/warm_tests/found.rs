//! What the random edits of the goldens found: warm versions that were not the cold program, each
//! reduced to an edit.

use super::differential::{edit, refused, reloads, Differential, Reload};
use super::{golden, random_edits};

/// Which array literals an `any` writes later is told from the module's text, by where they are
/// in it: found again when an edit moves them, and an edit that changes it for a literal
/// elsewhere refuses, as the body with that literal was checked before.
#[test]
fn arrays_written_through_any_are_found_again() {
    let moved = "function main() { console.log(\"a\"); const d: any = [1]; d.push(\"x\"); console.log(d); }\n";
    let out = edit(moved, "\"a\"", "\"abc\"");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let elsewhere = "function make(): any { const d: any = [1]; return d; }
const first: any = [make()];
function main() { const d: any = make(); first.push(1); console.log(d.length); }
";
    refused(
        &edit(
            elsewhere,
            "console.log(d.length)",
            "d.push(\"x\"); console.log(d)",
        ),
        "array literals",
    );
}

/// A function, class or enum declared in a function is a definition of its own, which the check of
/// the edited body uses as it is: an edit that changes one refuses (it once swapped nothing, and the old code
/// went on), and one after a type, or before it, reloads.
#[test]
fn an_edit_of_a_declaration_in_a_function_refuses() {
    for (types, from, to) in [
        (
            "function f(): number { return 1; } const n = f();",
            "return 1",
            "return 2",
        ),
        ("class W { i = 1; } const n = new W().i;", "i = 1", "i = 2"),
        (
            "const W = class { i = 1; }; const n = new W().i;",
            "i = 1",
            "i = 2",
        ),
        (
            "enum E { A = 1, B } const n = E.B as number;",
            "A = 1",
            "A = 4",
        ),
    ] {
        let src = format!("function main() {{ {types} console.log(n, \"end\"); }}\n");
        refused(&edit(&src, from, to), "a declaration in the body");
        // (Checked again with `main`, `f` has another interface: refused too.)
        if !types.starts_with("function") {
            let out = edit(&src, "\"end\"", "\"END\"");
            assert!(matches!(out[0], Reload::Warm), "{src}: {out:?}");
        }
    }
    let src =
        "function main() { console.log(\"a\"); class W { i = 1; } console.log(new W().i); }\n";
    let out = edit(src, "\"a\"", "\"ab\"");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// Where a closure was made is known only once it is made: the splice forgets it for the edited
/// functions, whose closures are asked about before that (keep_pretest.rs).
#[test]
fn a_closure_stored_in_a_read_callback_is_kept_as_in_a_cold_build() {
    let src = golden("rwlock_read_borrowed_closure_stores_closure");
    let out = edit(&src, "round < 3;", "round < 4;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// A call of an iterator's helper (`it.take(n)`), whose std module the first check loaded: checked
/// again without a loader it must take the same way (it once left the call's type open).
#[test]
fn a_body_that_calls_an_iterator_helper_reloads_warm() {
    for call in [
        "[...xs.values().take(2)]",
        "xs.values().drop(1).toArray()",
        "[...gen().take(2)]",
        "gen().toArray()",
    ] {
        let src = format!(
            "function* gen(): Generator<number> {{ yield 1; yield 2; }}
function main() {{
  const xs = new Set([1, 2, 3]);
  console.log(xs.size, {call}.length);
}}
"
        );
        let out = edit(&src, "2, 3]", "2, 4]");
        assert!(matches!(out[0], Reload::Warm), "{call}: {out:?}");
    }
}

/// A static method is one more definition in each class that inherits it, with the subclass as its
/// `this`: all of them get the edited text.
#[test]
fn an_edited_static_method_reloads_in_the_classes_that_inherit_it() {
    let src = "class A {
  static kind(): string { return \"A\"; }
  static hello(): string { return \"hello \" + this.kind(); }
}
class B extends A {
  static kind(): string { return \"B\"; }
}
function main() { console.log(A.hello(), B.hello()); }
";
    let out = edit(src, "\"hello \"", "\"HELLO \"");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// A round of the check before the last may read a file of std's that the last has no use for: it is
/// no file of the program, which would have been added since.
#[test]
fn a_file_of_std_the_last_round_does_not_use_is_none_of_the_programs() {
    let src = "function main() { console.log(text()); }
function text(): string { return \"was\"; }
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    // As such a round leaves it: read, marked as std's, and in no module.
    let std = velt_loader::std_root()
        .expect("std")
        .join("fmt/no_module.velt");
    let file = d.cold_files.add(std, "export const N = 1;\n");
    d.kept.as_mut().expect("a kept check").std_files.push(file);
    let out = d.reload(&[("main.velt", &src.replace("was", "now"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
}

/// What a check asks once its bodies are checked (`rounds::unfinished`): an edit after which a cold
/// check would start another round refuses.
#[test]
fn an_edit_that_needs_another_round_refuses() {
    for (from, to, why) in [
        (
            "console.log(o.a);",
            "const p = o as { a: number; b?: string }; p.a = 2; console.log(o.a);",
            "other views of objects",
        ),
        (
            "console.log(xs.length);",
            "const f = Object.freeze(xs[0]); console.log(f.a, Object.isFrozen(f));",
            "freezable types",
        ),
    ] {
        // (It names `freeze` already: the first use loads std's part for frozen records.)
        let src = "function main() {
  const z = Object.freeze({ z: 1 });
  const o: any = { a: 1 };
  const xs = [{ a: 1 }];
  console.log(o.a);
  console.log(xs.length);
}
";
        // (Not undone: the check kept then allows for a freeze or a view the program no longer has.)
        refused(&reloads(src, &[src.replacen(from, to, 1)]), why);
    }
}

/// A function made once for all the bodies that list the keys of a type is the edited body's, the
/// first that did: the others' call would reach none.
#[test]
fn the_first_body_that_lists_a_type_is_checked_with_the_others() {
    let src = "type Wide = { a?: string; b?: number };
function first(w: Wide): number { return Object.entries(w).length + 1; }
function second(w: Wide): string { return Object.entries(w).map(([k, v]) => k + String(v)).join(); }
function main() { const w: Wide = { a: \"x\" }; (w as any).c = 1; console.log(first(w), second(w)); }
";
    refused(
        &edit(src, "length + 1", "length * 2 + 1"),
        "the first to need",
    );
}

/// Of a type whose objects have its keys alone that function isn't written: the first body that lists
/// one makes it again as it was, at its place now. An edit that lists one in an earlier body gives it
/// another place, and one in a later body doesn't.
#[test]
fn a_type_first_listed_in_an_earlier_body() {
    let src = "type Wide = { a?: string; b?: number };
function early(w: Wide): number { return (w.a ?? \"\").length; }
function first(w: Wide): number { const n = 1; return Object.entries(w).length + n; }
function late(w: Wide): number { return (w.a ?? \"none\").length; }
function main() { const w: Wide = { a: \"x\" }; console.log(early(w), first(w), late(w)); }
";
    let out = edit(src, "const n = 1;", "const n = 1 + w.a!.length;");
    assert!(out.iter().all(|r| matches!(r, Reload::Warm)), "{out:?}");
    let out = edit(src, "(w.a ?? \"none\")", "Object.entries(w)");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    refused(
        &edit(src, "(w.a ?? \"\")", "Object.entries(w)"),
        "first listed",
    );
}

/// The same where each function throws an error of its own.
#[test]
fn a_type_first_listed_where_an_error_is_thrown() {
    let src = "type Wide = { a?: string; b?: number };
function known(w: Wide): void { if (w.b === 9) throw new Error(\"b\"); }
function early(w: Wide): number { known(w); return (w.a ?? \"\").length; }
function first(w: Wide): number { const n = 1; return Object.entries(w).length + n; }
function late(w: Wide): number { known(w); return (w.a ?? \"none\").length; }
function main() { const w: Wide = { a: \"x\" }; console.log(early(w), first(w), late(w)); }
";
    let out = edit(src, "const n = 1;", "const n = 1 + w.a!.length;");
    assert!(out.iter().all(|r| matches!(r, Reload::Warm)), "{out:?}");
    let out = edit(src, "(w.a ?? \"none\")", "Object.entries(w)");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    refused(
        &edit(src, "(w.a ?? \"\")", "Object.entries(w)"),
        "first listed",
    );
}

/// The function that makes a function type of an `any` has the place of the first conversion to it: an
/// edit that writes one in an earlier body gives it another place, and one in a later body doesn't.
#[test]
fn a_function_type_first_converted_to_in_an_earlier_body() {
    let src = "interface Module { default: () => string; [key: string]: any }
function early(m: any): string { let s = \"e\"; try { s += \"x\"; } catch { s += \"c\"; } return s; }
function middle(m: any): string { let s = \"m\"; try { s += (m as Module).default(); } catch { s += \"c\"; } return s; }
function late(m: any): string { let s = \"l\"; try { s += \"y\"; } catch { s += \"c\"; } return s; }
function main() { const m: any = { default: () => \"d\", x: 1 }; console.log(early(m), middle(m), late(m)); }
";
    // (The `try` keeps what the function throws as it was, which another edit is refused for.)
    refused(
        &edit(src, "s += \"x\";", "s += (m as Module).default();"),
        "first converted to",
    );
    let later = edit(src, "s += \"y\";", "s += (m as Module).default();");
    assert!(matches!(later[0], Reload::Warm), "{later:?}");
    // The same of a body that an earlier save changed, and of two bodies changed in one save (each
    // warm version is compared with the cold one).
    let other = src.replace("s += \"x\";", "s += \"xx\";");
    let first = src.replace("s += \"x\";", "s += (m as Module).default();");
    let out = reloads(src, &[other, first.clone()]);
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    refused(&out[1..], "first converted to");
    let both = first.replace("let s = \"m\";", "let s = \"mm\";");
    reloads(src, &[both, src.to_string()]);
}

/// The parser's warnings (a line that goes on with the one before) are the edited file's as it is
/// now, and are said again after each save.
#[test]
fn a_warm_reload_says_the_parser_s_warnings_again() {
    let src = "function other(): number {
  const c = 5
  + 1
  return c
}
function main() {
  const f = other
  const a = f
  ()
  console.log(a, \"x\")
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    // Each reload compares the diagnostics with a cold build's; the last edit ends the warning.
    for (from, to) in [("\"x\"", "\"y\""), ("f\n  ()", "f()\n  ")] {
        let now = src.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
    }
}

/// A shader's text is made of every function it calls: a save of a helper in another file than
/// `gpuCode`'s caller gives the caller the new text, on the first save as on later ones.
#[test]
fn an_edited_shader_helper_in_another_file_changes_the_shader() {
    let main = "import { gpu, gpuCode } from \"velt/gpu\";
import { half } from \"./lib\";
@gpu
function shade(x: f32): f32 {
  return half(x) + 1;
}
function main() {
  console.log(gpuCode(shade).text);
}
";
    let lib = "export function half(x: f32): f32 {
  return x * 0.5;
}
";
    let files = |lib: &str| {
        [
            ("main.velt", main.to_string()),
            ("lib.velt", lib.to_string()),
        ]
    };
    let first = files(lib);
    let first: Vec<_> = first.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let mut d = Differential::start(&first).expect("the program builds");
    for factor in ["0.25", "0.75"] {
        let out = d.reload(&[("lib.velt", &lib.replace("0.5", factor))]);
        assert!(matches!(out, Reload::Warm), "{factor}: {out:?}");
        assert_eq!(
            d.whole, None,
            "{factor}: only what changed is lowered again"
        );
    }
}

/// Random edits that once gave another program than a cold build: by a kept check that made fewer
/// steps than another, or a std class that was a case of a dispatch or not by which body was
/// checked first, or by what an earlier round had decided of an expression the edit changes, or a
/// cold build that loads the program twice and left no room for edits the second time.
#[test]
fn random_edits_that_once_gave_another_program_give_the_cold_one() {
    let mut warm = 0;
    for (name, seed, edits) in [
        ("any_cast_failed_caught_members", 130, 6),
        ("any_function_properties_lock_sites", 191, 6),
        ("any_text_lists", 605, 10),
        ("any_union_cast_own_code", 576, 6),
        ("class_ctor_name_compare", 1154, 6),
        ("index_signature_named_any", 2653, 6),
        ("spread_in_written_type_passed", 4845, 10),
    ] {
        let ((w, _), ..) = random_edits(name, seed, edits, false).expect("it keeps its check");
        warm += w;
    }
    assert!(warm > 0, "every edit was refused");
}

/// What a reload leaves for after its answer (`driver::between_saves`) copies and drops programs on
/// a thread with the compiler's stack: an expression nested deeper than the stack of the thread that asks for it takes.
#[test]
fn a_deeply_nested_expression_is_copied_between_saves() {
    let sum = " + k".repeat(3000);
    let src = format!(
        "function deep(k: number): number {{ return k{sum}; }}
function small(): number {{ return 1; }}
function main() {{ console.log(deep(1), small()); }}
"
    );
    let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
    for body in ["return 2 + 1;", "return 3;"] {
        let out = d.reload(&[("main.velt", &src.replace("return 1;", body))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
    }
}

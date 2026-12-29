//! What a function throws, asked by the check of another body (`Ctx::note_errors_asked`): an edit that
//! has it throw what it didn't before, or no more, for each way there is to ask. The reload may refuse
//! it; a version it takes is compared with the cold one ([`super::differential`]).

use super::differential::Differential;

/// `f` in it throws nothing until the edit.
const F: &str = "function f(n: number): number { return n; }\n";
/// Throws another error than `f` will, so that the program has errors before.
const OTHER: &str =
    "function other(n: number): number { if (n > 8) throw new TypeError(\"other\"); return n; }\n";

const WAYS: &[(&str, &str)] = &[
    (
        "a catch",
        "function main() { try { console.log(f(5)); } catch (e) { console.log(e.name, e.message); } }",
    ),
    (
        "a catch of two",
        "function main() { try { console.log(f(5), other(9)); } catch (e) { console.log(e instanceof RangeError, e.message); } }",
    ),
    (
        "a clause that throws never",
        "function g(): number throws never { return f(5); }
function main() { console.log(g()); }",
    ),
    (
        "a clause of another error",
        "function g(): number throws TypeError { return f(5) + other(1); }
function main() { try { console.log(g()); } catch (e) { console.log(e.name); } }",
    ),
    (
        "through a function between",
        "function g(): number { return f(5) + 1; }
function main() { try { console.log(g()); } catch (e) { console.log(e.name); } }",
    ),
    (
        "an override",
        "class A { m(): number { return other(1); } }
class B extends A { override m(): number { return f(5); } }
function main() { const a: A = new B(); try { console.log(a.m()); } catch (e) { console.log(e.name); } }",
    ),
    (
        "an interface",
        "interface I { m(): number }
class B implements I { m(): number { return f(5); } }
function run(i: I): number { try { return i.m(); } catch (e) { console.log(e.message); return 0; } }
function main() { console.log(run(new B())); }",
    ),
    (
        "a function value",
        "function run(h: (n: number) => number): number { try { return h(5); } catch (e) { console.log(e.message); return 0; } }
function main() { const h = f; console.log(run(f), run(h), run((n) => f(n) + 1)); }",
    ),
    (
        "a function value of a written type",
        "const held: { h: (n: number) => number } = { h: f };
function main() { try { console.log(held.h(5)); } catch (e) { console.log(e.message); } }",
    ),
    (
        "an async result",
        "async function g(): Promise<number> { return f(5); }
async function main(): Promise<void> {
  try { console.log(await g()); } catch (e) { console.log(e.name); }
  await g().then((n) => console.log(n), (e) => console.log(e.message));
}",
    ),
    (
        "a generator",
        "function* g(): Generator<number> { yield f(1); yield f(5); }
function main() { try { for (const n of g()) console.log(n); } catch (e) { console.log(e.name); } }",
    ),
    (
        "a constructor and a getter",
        "class C { v: number; constructor(n: number) { this.v = f(n); } get w(): number { return f(this.v + 1); } }
function main() { try { const c = new C(3); console.log(c.v, c.w); } catch (e) { console.log(e.name); } }",
    ),
    (
        "a field and a parameter's default",
        "class C { v = f(5); }
function g(n: number = f(5)): number { return n; }
function main() { try { console.log(new C().v); } catch (e) { console.log(e.name); }
  try { console.log(g()); } catch (e) { console.log(e.message); } }",
    ),
    (
        "a constant",
        "const K = f(2);
function main() { console.log(K, K + 1); }",
    ),
    (
        "an any",
        "function main() { const a: any = { f }; try { console.log(a.f(5)); } catch (e) { console.log(e.message); } }",
    ),
];

/// `F` throwing an error of `class`. (One that starts to throw, or throws no more, is refused by the
/// lowering too; what else it throws is told by the types of the bodies that asked.)
fn throwing(class: &str) -> String {
    let body = format!("if (n > 3) throw new {class}(\"big\"); return n;");
    F.replacen("return n;", &body, 1)
}

/// What the versions throw may be of this class, which has a field more than the others.
const BIG: &str = "class Big extends Error { size = 3; more = [1]; }\n";

#[test]
fn an_edit_that_changes_what_a_function_throws_reaches_whoever_asked() {
    for (way, rest) in WAYS {
        // (`f` is last: the edit moves nothing.)
        let program = |f: &str| format!("{BIG}{OTHER}{rest}\n{f}");
        let start = |f: &str| Differential::start(&[("main.velt", &program(f))]);
        let (range, big) = (throwing("RangeError"), throwing("Big"));
        // One that throws, where that is a program.
        let mut d = (start(&range).or_else(|| start(F)))
            .unwrap_or_else(|| panic!("{way}: the program builds"));
        for f in [&big, F, &range] {
            // (Refused, a version that no cold build takes leaves the one before in place.)
            let _ = d.reload(&[("main.velt", &program(f))]);
        }
    }
}

#[test]
fn an_edit_that_changes_what_another_module_throws_reaches_its_caller() {
    let main = "import { f } from \"./lib\";
function g(): number { return f(5); }
function main() { try { console.log(g(), f(1)); } catch (e) { console.log(e.name, e.message); } }
";
    let lib = |f: &str| format!("{BIG}export {f}");
    let range = throwing("RangeError");
    let mut d = Differential::start(&[("main.velt", main), ("lib.velt", &lib(&range))])
        .expect("the program builds");
    for f in [&throwing("Big"), F, &range] {
        let _ = d.reload(&[("lib.velt", &lib(f))]);
    }
}

/// What sema says a function may throw is more than what the lowering finds: what lists the keys of an
/// object counts, and throws nothing for this one. A `catch` around a call of a function that throws
/// nothing at all is left out by the body's check, which only sema's answer tells.
#[test]
fn a_catch_that_caught_nothing_is_checked_again_once_the_call_may_throw() {
    refused_for_the_catch("");
}

/// The same of a body that throws an error of its own beside it, whose interface stays what it was.
#[test]
fn a_catch_in_a_body_that_throws_anyway_is_checked_again_too() {
    refused_for_the_catch("if (w.b === 9) throw new Error(\"b\"); ");
}

/// `own`: what the body with the `catch` does before it.
fn refused_for_the_catch(own: &str) {
    let src = format!(
        "type Wide = {{ a?: string; b?: number }};
function first(w: Wide): number {{ return Object.entries(w).length; }}
function caught(w: Wide): number {{ {own}try {{ return late(w); }} catch (e) {{ console.log(e.message); return 0; }} }}
function main() {{ const w: Wide = {{ a: \"x\" }}; console.log(first(w), caught(w), late(w)); }}
function late(w: Wide): number {{ return (w.a ?? \"none\").length; }}
"
    );
    let edited = src.replacen("(w.a ?? \"none\")", "Object.entries(w)", 1);
    assert_ne!(src, edited);
    // (A version the reload takes is compared with the cold one.)
    let out = super::reloads(&src, &[edited, src.clone()]);
    super::refused(&out, "sees of");
}

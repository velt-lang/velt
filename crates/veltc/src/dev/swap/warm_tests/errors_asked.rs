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

/// The versions of `F`: as it was, throwing, and as it was.
fn versions() -> [String; 2] {
    let body = "if (n > 3) throw new RangeError(\"big\"); return n;";
    [F.replacen("return n;", body, 1), F.to_string()]
}

#[test]
fn an_edit_that_changes_what_a_function_throws_reaches_whoever_asked() {
    for (way, rest) in WAYS {
        // (`f` is last: the edit moves nothing.)
        let program = |f: &str| format!("{OTHER}{rest}\n{f}");
        let start = |f: &str| Differential::start(&[("main.velt", &program(f))]);
        let mut d = start(F).unwrap_or_else(|| panic!("{way}: the program builds"));
        let [throws, not] = versions();
        // (Refused, a version that no cold build takes leaves the one before in place.)
        let _ = d.reload(&[("main.velt", &program(&throws))]);
        let _ = d.reload(&[("main.velt", &program(&not))]);
        // And from one that throws, where that is a program.
        if let Some(mut d) = start(&throws) {
            let _ = d.reload(&[("main.velt", &program(&not))]);
            let _ = d.reload(&[("main.velt", &program(&throws))]);
        }
    }
}

#[test]
fn an_edit_that_changes_what_another_module_throws_reaches_its_caller() {
    let main = "import { f } from \"./lib\";
function g(): number { return f(5); }
function main() { try { console.log(g(), f(1)); } catch (e) { console.log(e.name, e.message); } }
";
    let lib = |f: &str| format!("export {f}");
    let mut d = Differential::start(&[("main.velt", main), ("lib.velt", &lib(F))])
        .expect("the program builds");
    for f in versions() {
        let _ = d.reload(&[("lib.velt", &lib(&f))]);
    }
}

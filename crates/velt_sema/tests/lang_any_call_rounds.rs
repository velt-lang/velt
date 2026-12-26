//! A program whose calls through `any` throw (`throws::any_calls`, #1938) is checked in one round
//! when it converts the throwing function to `any` before a type counts those calls (#3980):
//! the check finds the flag while bodies are checked, and its inference runs again with it.
//! Where a type counted them as nothing first (a `catch` checked before the conversion), the
//! program is checked again with the flag, as before. A program whose own code calls nothing
//! through `any` is never flagged, even when a type counted the calls early.
//! Each program is checked on its own, so the process-wide round counter
//! (`velt_sema::check_rounds`) counts its rounds: this file has one test.

mod common;

use common::hir_walk::{calls, func};
use common::programs::ok_src;
use velt_sema::hir::{self, Callee};

const THROWER: &str = "class Neg extends Error {}\nfunction check(x: number): number {\n  if (x < 0) {\n    throw new Neg(\"neg\");\n  }\n  return x;\n}\n";

/// Checking `src` (after [`THROWER`]), which must check: how many rounds it takes, and the
/// program.
fn checked(src: &str) -> (usize, hir::Program) {
    let before = velt_sema::check_rounds();
    let p = ok_src(&format!("{THROWER}{src}"));
    (velt_sema::check_rounds() - before, p)
}

/// How many rounds checking `src` takes, and whether its calls through `any` throw.
fn rounds(src: &str) -> (usize, bool) {
    let (n, p) = checked(src);
    (n, p.any_calls_throw)
}

/// Can an `any` of the program hold an object of its class `name`?
fn holds(p: &hir::Program, name: &str) -> bool {
    let of = |t: &hir::TyId| match p.types.kind(*t) {
        hir::TyKind::Adt(d, _) => {
            matches!(&p.defs[d.0 as usize], hir::Def::Adt(a) if a.name.ends_with(name))
        }
        _ => false,
    };
    p.any_held.as_ref().is_none_or(|held| held.iter().any(of))
}

/// The names of the functions `main` calls directly whose names end with `Dynamic`: the sorts
/// of comparators that may throw (`body/expr/in_place_chain.rs`).
fn dynamic_sorts(p: &hir::Program) -> Vec<String> {
    let names = calls(func(p, "main"))
        .into_iter()
        .filter_map(|(c, _)| match c {
            Callee::Def(d, _) => match &p.defs[d.0 as usize] {
                hir::Def::Fn(f) => Some(f.name.clone()),
                _ => None,
            },
            _ => None,
        });
    names.filter(|n| n.ends_with("Dynamic")).collect()
}

#[test]
fn flagged_in_one_round_when_converted_first() {
    // No call through `any`: one round.
    assert_eq!(rounds("console.log(check(1));\n"), (1, true));
    // Converted, then called and caught in the same body.
    let caught = "function main(): void {\n  const f: any = check;\n  try {\n    f(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(caught), (1, true));
    // Converted into a field of an object held as `any`.
    let field = "function main(): void {\n  const o: any = { run: (x: number) => check(x) };\n  try {\n    o.run(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(field), (1, true));
    // Called through `any` with no `catch`: no type counts the calls while bodies are checked.
    let uncaught = "function main(): void {\n  const f: any = check;\n  f(1);\n}\nmain();\n";
    assert_eq!(rounds(uncaught), (1, true));
    // The `catch` is checked before the function that converts: it takes an `Error` all the same.
    let late = "function call(f: any): void {\n  try {\n    f(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nfunction main(): void {\n  call(check);\n}\nmain();\n";
    assert_eq!(rounds(late), (1, true));
    // Calls through `any`, but no throwing function converted: a call through `any` may throw.
    let plain = "function main(): void {\n  const f: any = (x: number) => x + 1;\n  try {\n    f(1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(plain), (1, true));
    // The sorts of an `any[]` whose comparators call something are the same with a throwing
    // function converted and without one.
    let sorts = "function id(x: number): number {\n  return x * 2;\n}\nfunction main(): void {\n  const f: any = check;\n  console.log(typeof f);\n  const arr: any[] = [3, 1, 2];\n  arr.sort((a, b) => id(a) - id(b));\n  const t = arr.toSorted((a, b) => id(b) - id(a));\n  console.log(arr.join(\",\"), t.join(\",\"));\n}\nmain();\n";
    let (n, p) = checked(sorts);
    assert_eq!((n, p.any_calls_throw), (1, true));
    let with = dynamic_sorts(&p);
    let unconverted = sorts.replace("const f: any = check;\n  console.log(typeof f);\n", "");
    let (n, p) = checked(&unconverted);
    assert_eq!((n, p.any_calls_throw), (1, true));
    assert_eq!(dynamic_sorts(&p), with);
    // A clause bounds what is thrown by name, not what the call through `any` may.
    let clause = "const f: any = check;\nfunction via(x: number): number throws TypeError {\n  if (x > 9) throw new TypeError(\"big\");\n  return f(x) as number;\n}\nconsole.log(via(1));\n";
    assert_eq!(rounds(clause), (1, true));
    // A generator held as an `Iterator`, which can't throw an `any`, is put in an iterator that
    // throws nothing (`throws::any_endings`), where it is given to it: no other round.
    let held = "const f: any = check;\nfunction* g(): Generator<number> {\n  yield f(1) as number;\n}\nconst it: Iterator<number> = g();\nconsole.log(it.next().value);\n";
    assert_eq!(rounds(held), (1, true));
    // A function installed on the workers is kept by std as an `unknown` that nothing is done
    // with: neither it nor its parameters are held as `any` (#5224), as they are where the program
    // converts them itself.
    let installed = "import { installOnWorkers } from \"velt/task\";\nclass Req {\n  constructor(readonly n: number) {}\n  size(): number {\n    return check(this.n);\n  }\n}\nasync function main() {\n  const inst = installOnWorkers(async (r: Req): Promise<number> => check(r.size()));\n  const f: any = (x: number) => x + 1;\n  try {\n    console.log(f(1), await inst.spawnOn(0, async (g) => {\n      try {\n        return await g(new Req(1));\n      } catch (e) {\n        return 0;\n      }\n    }));\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    let (n, p) = checked(installed);
    assert_eq!((n, holds(&p, "Req")), (1, false));
    let held = installed.replace(
        "  const f: any =",
        "  const r: any = new Req(2);\n  const f: any =",
    );
    assert_ne!(held, installed);
    let (n, p) = checked(&held);
    assert_eq!((n, holds(&p, "Req")), (1, true));
    // A callback under a lock may not throw, whatever else has its shape: the flag stays
    // (`checks::clause_violation`).
    let golden = |name: &str| {
        let p = format!(
            "{}/../../tests/golden/lang/{name}.velt",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(p).unwrap()
    };
    assert_eq!(rounds(&golden("any_call_under_lock")), (1, true));
    // What a recursion threw in a check that counted the calls too early is no `any` of the
    // program's own in the next (`infer_fns`).
    assert_eq!(rounds(&golden("any_call_rethrown_early")), (1, true));
    // An `async` closure whose promise's errors are written, stored where the function type's
    // own site has the `any`: its report is dropped, and no call through `any` is turned off.
    assert_eq!(rounds(&golden("any_call_async_handler")), (1, true));
    // A program with an error of its own is checked once: no round changes it
    // (`settled_errors`).
    let wrong = "const f: any = check;\nf(1);\nconst n: number = \"a\";\n";
    let before = velt_sema::check_rounds();
    common::programs::err_src(&format!("{THROWER}{wrong}"));
    assert_eq!(velt_sema::check_rounds() - before, 1);
    // Generic methods called through `any`, one that throws next to one that takes an `async`
    // callback: the callback types whose throws aren't known yet are one type, whose one
    // conversion settles all of them at once, not one in each round.
    let generic = [5, 20, 40].map(|n| rounds(&generic_methods(n)).0);
    assert_eq!(generic, [1; 3]);
    // What a promise rejects with goes through a chain of async functions and fields in one
    // check, not one step in each (`throws::promise_flows`).
    let load = "const api: any = { load: async (x: number) => check(x) };\n";
    let from_any = "api.load(1) as Promise<number>";
    let chains = [2, 8, 30].map(|n| rounds(&format!("{load}{}", promise_chain(n, from_any))).0);
    assert_eq!(chains, [1; 3]);
    let load = "async function load(x: number): Promise<number> {\n  return check(x);\n}\n";
    let chains = [2, 8, 30].map(|n| rounds(&format!("{load}{}", promise_chain(n, "load(1)"))).0);
    assert_eq!(chains, [1; 3]);
    // So does what goes on through a `then`, and through a closure that returns it, a `catch` that
    // rejects with what it caught, a `let` and an object (`throws::value_origins`).
    let stores = [THEN_STEP, CAUGHT_STEP];
    for step in stores {
        for first in ["load(-1)", "api.load(-1) as Promise<number>"] {
            let chains = [2, 8, 30].map(|n| rounds(&store_chain(n, step, first)).0);
            assert_eq!(chains, [1; 3], "{step}");
        }
    }
    // Also from a check whose error-set variables hand their sets to the next one: that starts
    // from what the promises of the async calls bring as well.
    let overloaded = "const n: any = 4;\nasync function pr(x: string): Promise<string>;\nasync function pr(x: number): Promise<number>;\nasync function pr(x: any): Promise<any> {\n  return x;\n}\npr(n).then((v) => console.log(v));\n";
    assert_eq!(rounds(overloaded), (1, true));
}

/// The promise `q` of a step of [`store_chain`] from the one in `c.p`.
const THEN_STEP: &str = "  const q = c.p.then((v) => v + 1);\n";
const CAUGHT_STEP: &str = "  const f: () => Promise<number> = () => c.p;\n  let q: Promise<number>;\n  try {\n    q = f();\n  } catch (e) {\n    q = Promise.reject(e);\n  }\n";

/// `n` functions, each taking an object with a promise to one with another (`step`); the first
/// holds `first`, and the last one's is awaited.
fn store_chain(n: usize, step: &str, first: &str) -> String {
    let mut out = String::from(
        "const api: any = { load: async (x: number) => check(x) };\nasync function load(x: number): Promise<number> {\n  return check(x);\n}\ninterface C0 {\n  p: Promise<number>;\n}\n",
    );
    for i in 1..=n {
        let from = i - 1;
        out += &format!(
            "interface C{i} {{\n  p: Promise<number>;\n}}\nfunction next{i}(c: C{from}): C{i} {{\n{step}  return {{ p: q }};\n}}\n"
        );
    }
    out +=
        &format!("async function main(): Promise<void> {{\n  const c0: C0 = {{ p: {first} }};\n");
    for i in 1..=n {
        out += &format!("  const c{i} = next{i}(c{});\n", i - 1);
    }
    out + &format!(
        "  try {{\n    console.log(await c{n}.p);\n  }} catch (e) {{\n    console.log(\"caught\");\n  }}\n}}\nmain();\n"
    )
}

/// `n` async functions, each awaiting the promise in one class's field and stored in the next
/// one's; the first field holds `first`.
fn promise_chain(n: usize, first: &str) -> String {
    let mut out = format!(
        "class C0 {{\n  p: Promise<number>;\n  constructor() {{\n    this.p = {first};\n  }}\n}}\n"
    );
    for i in 1..=n {
        let from = i - 1;
        out += &format!(
            "async function next{i}(c: C{from}): Promise<number> {{\n  return (await c.p) + 1;\n}}\n\
             class C{i} {{\n  p: Promise<number>;\n  constructor(c: C{from}) {{\n    this.p = next{i}(c);\n  }}\n}}\n"
        );
    }
    out += "async function main(): Promise<void> {\n  const c0 = new C0();\n";
    for i in 1..=n {
        out += &format!("  const c{i} = new C{i}(c{});\n", i - 1);
    }
    out + &format!(
        "  try {{\n    console.log(await c{n}.p);\n  }} catch (e) {{\n    console.log(\"caught\");\n  }}\n}}\nmain();\n"
    )
}

/// A class with `n` generic methods that throw and `n` that await a callback, each called
/// through `any`.
fn generic_methods(n: usize) -> String {
    let methods: String = (0..n)
        .map(|i| {
            format!(
                "  async load{i}<T>(f: () => Promise<T>): Promise<T> {{\n    return await f();\n  }}\n  \
                 fail{i}<T>(f: () => T): T {{\n    throw new Error(\"no\");\n  }}\n"
            )
        })
        .collect();
    let calls: String = (0..n)
        .map(|i| {
            format!(
                "  try {{\n    r.fail{i}(() => 1);\n  }} catch (e) {{\n    console.log(\"f\");\n  }}\n  \
                 try {{\n    await r.load{i}(async () => {{}});\n  }} catch (e) {{\n    console.log(\"l\");\n  }}\n"
            )
        })
        .collect();
    format!("class P {{\n{methods}}}\nasync function main() {{\n  const r: any = new P();\n{calls}}}\nmain();\n")
}

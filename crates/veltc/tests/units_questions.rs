//! Std's unit is checked before any program is known, so a body of std that asks something of the
//! whole program (velt_sema `units::asked`) is checked again for a program that answers otherwise.
//! A question that goes unheard is a program that does something else by the unit. Here each question
//! std's bodies ask is left unheard once (`VELT_UNITS_UNHEARD`, `units/asked/planted.rs`): a program
//! has to come out wrong then, or, where no program can tell today, the reason stands in
//! [`UNSEEN`] and the question is at least heard.
//!
//! The switch is in compilers with debug assertions only.
#![cfg(debug_assertions)]

mod no_window;
mod test_dir;

use std::collections::BTreeSet;
use std::path::Path;

/// A question, a program, what it prints and its exit status.
type Case = (&'static str, &'static str, &'static str, i32);

/// The questions whose answer a program sees.
const SEEN: &[Case] = &[
    (
        "Proxy",
        include_str!("units_questions/proxy.velt"),
        "3 2\n",
        0,
    ),
    (
        "TypedProxies",
        include_str!("../../../tests/golden/lang/proxy_descriptor_typed_traps.velt"),
        include_str!("../../../tests/golden/lang/proxy_descriptor_typed_traps.out"),
        0,
    ),
    (
        "Constructor",
        include_str!("units_questions/constructor.velt"),
        "true A\n",
        0,
    ),
    (
        "Symbols",
        include_str!("units_questions/symbols.velt"),
        "sym 1 5 3\n",
        0,
    ),
    (
        "RecordAccessors",
        include_str!("units_questions/record_accessors.velt"),
        "@location(0) @interpolate(flat) gpu_0: f32,\n",
        0,
    ),
];

/// The questions whose answer no program was found to see, each with a program that answers it
/// otherwise and why it makes no difference with std's bodies as they are now. They are asked and
/// heard all the same, which the test below checks: a body of std that comes to depend on one is
/// checked again without more being done. Who writes such a body has a program for [`SEEN`].
const UNSEEN: &[(&str, &str)] = &[
    // The bodies that come out otherwise are loops over maps std made itself, which take the way
    // through the iterator where a class overrides one. A program gives `envPairs` a map of its
    // own, but can't override `[Symbol.iterator]` of `Map`, an `extend` method: when it can, this one
    // has a program that sees it.
    (
        "Subclasses",
        "class M extends Map<string, number> {\n  override has(k: string): boolean { return true; }\n}\nclass E extends Error {}\nconst m: any = new M();\nconst e: any = new E(\"x\");\nconsole.log(m.has(\"a\"), Object.hasOwn(e, \"message\"), new Set([1]).difference(new Set([1])).size);\n",
    ),
    // They are dispatches over the program's classes, checked again in every program that has them
    // (`units::glue`).
    (
        "Classes",
        "class A {\n  toString(): string { return \"A\"; }\n}\nconst a: any = new A();\nconsole.log(String(a), \"\" + a);\n",
    ),
    // Two are such dispatches; the third asks for the key `value`, which no prototype has.
    (
        "NullPrototype",
        "const n: any = Object.create(null);\nn.a = 1;\nconst s: any = [1];\nconsole.log(n.a, String(s), \"\" + s);\n",
    ),
    // `throw()` changes a `yield` in a `try` with a `catch`, and a `yield*`: std's generators that
    // are not async have neither.
    (
        "GeneratorThrow",
        "function* g(): Generator<number> {\n  try { yield 1; } catch (e) { yield 2; }\n}\nconst i = g();\ni.next();\nconsole.log(i.throw(new Error(\"x\")).value);\nfor (const k of new Headers({ a: \"1\" }).keys()) { console.log(k); }\n",
    ),
    // Asked where std spreads its own structs, whose fields have no symbol's name.
    (
        "HiddenKeys",
        "const tag: unique symbol = Symbol(\"tag\");\ninterface T { a: number; [tag]?: string }\nconst t: T = { a: 1 };\nObject.defineProperty(t, tag, { value: \"t\", enumerable: false });\nconst m = new Map([[\"k\", 1]]);\nconst keys = m.keys();\nkeys.next();\nconsole.log(t.a, t[tag], keys);\n",
    ),
    // Which writes a `catch` takes is counted in the program's modules only
    // (`note_frozen_fault`, `shares_in_catch`), and of the types whose writes std tests one is
    // its own and the other (`Cookie`) is written before the program has the object.
    (
        "Freezes",
        "const o: any = Object.freeze({ a: 1 });\nconst m = new Map([[\"k\", 1]]);\nfor (const [k, v] of [...m]) { console.log(k, v); }\ntry { o.a = 2; } catch (e) { console.log((e as Error).name); }\nconst it = m.values();\nconsole.log(it.next().value, Reflect.set(o, \"a\", 3));\n",
    ),
    // std deletes a key of an `any` by one hook or another, by whether the program defines
    // properties: what either refuses is the same `TypeError`, thrown. Twelve more programs came out
    // the same: `Reflect.set`, `deleteProperty` and descriptors of such a property, `delete` and writes
    // through a record's view, symbol keys, an array's view cut short, `replace` by an `any`.
    (
        "AddedKeys",
        include_str!("units_questions/added_keys.velt"),
    ),
    // The same writes, for a key with only a getter.
    (
        "Facts",
        "class P { get x(): number { return 4; } }\nconst p: any = new P();\nconsole.log(Reflect.set(p, \"x\", 3), p.x);\n",
    ),
];

/// The questions no body of std's unit asks.
const NOT_ASKED: &[&str] = &[
    "Implementers",
    "InKeys",
    "Interfaces",
    "ToJson",
    "ToPrimitive",
    "ValueOf",
];

/// `velt run` of `program` with std's unit kept in `units`, and `question` unheard (`?`: none, and
/// it is said what was asked): its output, exit status and what the compiler said.
fn run(dir: &Path, program: &str, question: &str) -> (String, i32, String) {
    let file = dir.join("main.velt");
    std::fs::write(&file, program).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(&file)
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_UNHEARD", question)
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\r', "");
    let status = out.status.code().unwrap_or(-1);
    (text(&out.stdout), status, text(&out.stderr))
}

/// The names of the questions in the lines of `said` that begin with `what`.
fn questions(said: &str, what: &str) -> BTreeSet<String> {
    (said.lines().filter_map(|l| l.strip_prefix(what)))
        .filter_map(|l| l.split([':', ' ']).next())
        .map(str::to_string)
        .collect()
}

#[test]
fn a_question_unheard_is_seen_in_a_program() {
    let dir = test_dir::TestDir::new();
    let mut failed = String::new();
    for &(question, program, prints, status) in SEEN {
        let (out, code, said) = run(dir.path(), program, "?");
        // One of them prints a line that ends in a space or an empty one.
        let same = |out: &str| out.trim() == prints.replace('\r', "").trim();
        if !same(&out) || code != status {
            failed += &format!("{question}: exit {code}\n{out}{said}\n");
            continue;
        }
        let (out, code, _) = run(dir.path(), program, question);
        if same(&out) && code == status {
            failed += &format!("{question}: nobody sees it unheard\n");
        }
    }
    assert!(failed.is_empty(), "{failed}");
}

/// A question that is asked and seen by no program is heard: the body that asked is checked again.
#[test]
fn a_question_no_program_sees_is_heard() {
    let dir = test_dir::TestDir::new();
    let mut failed = String::new();
    for &(question, program) in UNSEEN {
        let (_, code, said) = run(dir.path(), program, "?");
        if code != 0 || !questions(&said, "units: answered otherwise: ").contains(question) {
            failed += &format!("{question}: exit {code}\n{said}\n");
        }
    }
    assert!(failed.is_empty(), "{failed}");
}

/// Every question std's unit asks has its case above. One it begins to ask needs a program that comes
/// out wrong without it, in [`SEEN`].
#[test]
fn each_question_std_asks_has_a_program() {
    let dir = test_dir::TestDir::new();
    let (_, _, said) = run(dir.path(), "console.log(1);\n", "?");
    let asked = questions(&said, "units: asked: ");
    let seen = SEEN.iter().map(|c| c.0);
    let with_case: BTreeSet<String> = seen
        .chain(UNSEEN.iter().map(|c| c.0))
        .map(str::to_string)
        .collect();
    assert_eq!(asked, with_case);
    assert!(NOT_ASKED.iter().all(|q| !with_case.contains(*q)));
}

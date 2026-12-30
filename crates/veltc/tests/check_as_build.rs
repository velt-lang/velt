//! `velt check` and `velt build` say the same of a function that an `any` puts into an object another
//! task gets (velt_sema `graph/any_stores.rs`). A build has std's functions for the compiler as well
//! (`anySetKeyOrThrow`, a proxy's `set`), which store what they are handed in an object they are
//! handed: a check doesn't have them, and one that isn't in `COMPILER_CALLS` there would be a store in
//! any object in a build alone.

mod no_window;
mod test_dir;

use std::path::Path;

/// `velt <command> main.velt` in `dir`: did it pass, and its errors.
fn velt(command: &str, dir: &Path) -> (bool, String) {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.arg(command).arg("main.velt").current_dir(dir);
    if command == "build" {
        velt.args(["--emit=vir"]);
    }
    let out = velt.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// A program that sends a list of `Parcel`s, whose field `work` a store in a `Kept` by a name not known
/// doesn't reach, with `also` beside it.
fn program(also: &str) -> String {
    format!(
        "import {{ channel }} from \"velt/sync\";
class Parcel {{ work: (() => void) | null = null; }}
class Kept {{ own: (() => void) | null = null; }}
function put(o: any, k: string, f: () => void): void {{ o[k] = f; }}
function main(): void {{
  let n = 0;
  const p = new Parcel();
  const k = new Kept();
  put(k, \"own\", () => {{ n += 1; }});
  const b: any = p;
  b.work = () => {{ console.log(\"x\"); }};
  {also}
  k.own!();
  console.log(channel<Parcel[]>(1).trySend([p]), n);
}}
main();
"
    )
}

#[test]
fn a_store_std_makes_for_the_compiler_is_no_other_store() {
    let key = "const m: any = { z: 1 }; const s: any = Symbol.for(\"s\"); m[s] = 2;";
    for (what, also) in [
        ("nothing", ""),
        ("a key of any type", key),
        ("the same in a `try`", "const m: any = { z: 1 }; const s: any = \"z\"; try { m[s] = 2; } catch (e) { console.log(e); }"),
        ("`Reflect.set`", "const q: any = { z: 1 }; console.log(Reflect.set(q, \"z\", 2));"),
        ("a proxy", "const q = new Proxy({ z: 1 }, {}); q.z = 3; console.log(q.z);"),
        ("a proxy as an `any`", "const q: any = new Proxy({ z: 1 }, {}); q.z = 3; console.log(q.z);"),
        ("a record of objects with functions", "const a: any = { z: () => {} }; const r = a as Record<string, () => void>; r[\"z\"]!(); const all: Record<string, { undo: () => void }> = {}; Object.assign(all, { more: { undo: () => { n += 2; } } });"),
        ("handlers beside a record that is a view", "const on: Record<string, () => void> = {}; const add = (k: string, f: () => void): void => { on[k] = f; }; add(\"work\", () => { n += 2; }); on[\"work\"]!(); const e: any = { z: 1 }; console.log(Object.keys(e as Record<string, unknown>).length);"),
        ("a record made there beside a view of its type", "const all: Record<string, any> = {}; all[\"work\"] = () => { n += 2; }; const e: any = { z: 1 }; const r = e as Record<string, any>; console.log(r[\"z\"]);"),
        ("a view", "const a: any = { z: 1 }; const v = a as { z: number }; v.z = 3; console.log(v.z);"),
    ] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), program(also)).unwrap();
        for command in ["check", "build"] {
            let (ok, said) = velt(command, dir.path());
            assert!(ok, "{command}, {what}: {said}");
        }
    }
}

#[test]
fn a_generic_literal_can_supply_a_function_field() {
    generic_literal("");
}

#[test]
fn the_same_calls_beside_an_unrelated_function_field() {
    // When the program already has a function field, the ordinary field
    // table alone doesn't tell us about the field written as T.
    generic_literal("const beside: { cb: F } = { cb: () => {} }; beside.cb();");
}

fn generic_literal(beside: &str) {
    const BOX: &str = "function box<T>(x: T): { v: T } { return { v: x }; }";
    for (name, maker, send) in [
        ("object", BOX, "channel<{v:F}>(1).trySend(box(bump));"),
        ("argument", BOX, "channel<F>(1).trySend(box(bump).v);"),
        (
            "binding",
            BOX,
            "const f = box(bump).v; channel<F>(1).trySend(f);",
        ),
        (
            "copy by spread",
            "function box<T>(x: T) { const o = { v: x }; return { ...o, w: 1 }; }",
            "channel<{v:F;w:number}>(1).trySend(box(bump));",
        ),
        (
            "nested",
            "function box<T>(x: T) { return { sub: { v: x } }; }",
            "channel<{sub:{v:F}}>(1).trySend(box(bump));",
        ),
        (
            "array",
            "function box<T>(x: T): {v:T}[] { return [{ v: x }]; }",
            "channel<{v:F}[]>(1).trySend(box(bump));",
        ),
        (
            "another call",
            "function box<T>(x: T) { return { v: x }; } function make<U>(x: U) { return box(x); }",
            "channel<{v:F}>(1).trySend(make(bump));",
        ),
        (
            "method",
            "class Maker { box<T>(x: T): { v: T } { return { v: x }; } }",
            "channel<{v:F}>(1).trySend(new Maker().box(bump));",
        ),
        (
            "constructor",
            "class Box<T> { b: { v: T }; constructor(x: T) { this.b = { v: x }; } }",
            "channel<Box<F>>(1).trySend(new Box<F>(bump));",
        ),
        (
            "signature",
            "function box<T>(x: (s: T) => void) { return { v: x }; }",
            "channel<{v:(s:string)=>void}>(1).trySend(box<string>((s) => { n += 1; }));",
        ),
    ] {
        let dir = test_dir::TestDir::new();
        let program = format!(
            r#"import {{ channel }} from "velt/sync";
type F = () => void;
{maker}
async function main() {{
    let n = 0;
    const bump: F = () => {{ n += 1; }};
    bump();
    {beside}
    {send}
    n += 1;
    console.log(n);
}}"#
        );
        std::fs::write(dir.path().join("main.velt"), program).unwrap();
        let mut errors = Vec::new();
        for command in ["check", "build"] {
            let (ok, said) = velt(command, dir.path());
            assert!(
                !ok && (said.contains("captured `n`") || said.contains("changes `n`"))
                    && said.contains("sent on a channel"),
                "{name}, {command}: {said}"
            );
            errors.push(said);
        }
        assert_eq!(errors[0], errors[1], "{name}");
    }
}

#[test]
fn both_refuse_with_the_same_words() {
    let dir = test_dir::TestDir::new();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang/errors/closure_by_any_key_in_sent_list.velt");
    std::fs::copy(golden, dir.path().join("main.velt")).unwrap();
    let (checked, built) = (velt("check", dir.path()), velt("build", dir.path()));
    assert!(!checked.0 && !built.0, "{}{}", checked.1, built.1);
    assert_eq!(checked.1, built.1);
}

/// What puts `hit` into the field `list` of `held`, which is sent, by way of std's code: a proxy, `Reflect`,
/// a descriptor however it is made, a record.
const INTO_A_SENT_OBJECT: [(&str, &str); 18] = [
    ("a proxy", "const q: any = new Proxy(held, {}); q.list = hit;"),
    ("a typed proxy", "const q = new Proxy(held, {}); q.list = hit;"),
    ("a proxy, in a `try`", "const q: any = new Proxy(held, {}); try { q.list = hit; } catch (e) { console.log(e); }"),
    ("a proxy, by a key", "const q: any = new Proxy(held, {}); const k: any = \"list\"; q[k] = hit;"),
    ("a proxy in a parameter", "const put = (o: any, k: string, f: () => void): void => { o[k] = f; }; put({}, \"z\", () => {}); put(new Proxy(held, {}), \"list\", hit);"),
    ("a receiver", "const q: any = {}; Reflect.set(q, \"list\", hit, held);"),
    ("a receiver that is a proxy", "const q: any = new Proxy(held, {}); Reflect.set({}, \"list\", hit, q);"),
    ("`Reflect.set` as a value", "const q: any = new Proxy(held, {}); const set: any = Reflect.set; set(q, \"list\", hit);"),
    ("a descriptor", "const q: any = held; const d: PropertyDescriptor = { value: hit, writable: true, enumerable: true, configurable: true }; Reflect.defineProperty(q, \"list\", d);"),
    ("a descriptor's `value` by a key", "const d: PropertyDescriptor = { writable: true, enumerable: true, configurable: true }; const a: any = d; const k: string = [\"value\"][0]; a[k] = hit; const q: any = held; Reflect.defineProperty(q, \"list\", d);"),
    ("a descriptor of another object", "const s: any = { x: hit }; const q: any = held; Reflect.defineProperty(q, \"list\", Reflect.getOwnPropertyDescriptor(s, \"x\")!);"),
    ("a record", "const q: any = new Proxy(held, {}); const r = q as Record<string, (() => void) | null>; r[\"list\"] = hit;"),
    ("a descriptor changed through a record", "const d: PropertyDescriptor = { value: 1, writable: true, enumerable: true, configurable: true }; const a: any = d; const r = a as Record<string, any>; r[\"value\"] = hit; const q: any = held; Reflect.defineProperty(q, \"list\", d);"),
    ("a descriptor changed through a view", "const d: PropertyDescriptor = { value: 1, writable: true, enumerable: true, configurable: true }; const a: any = d; const v = a as { value: () => void }; v.value = hit; const q: any = held; Reflect.defineProperty(q, \"list\", d);"),
    ("a record seen as a wider one", "const q: any = held; const r = q as Record<string, () => void>; const w: Record<string, any> = r; w[\"list\"] = hit;"),
    ("a record, in a `try`", "const q: any = held; const r = q as Record<string, (() => void) | null>; try { r[\"list\"] = hit; } catch (e) { console.log(e); }"),
    ("another record", "const q: any = held; const r = q as Record<string, unknown>; Object.assign(r, { list: hit });"),
    ("a view", "const q: any = held; const v = q as { list: (() => void) | null }; v.list = hit;"),
];

#[test]
fn a_store_by_way_of_std_reaches_the_object() {
    let program = |put: &str| {
        format!(
            "import {{ channel }} from \"velt/sync\";
class Other {{ cb: ((s: string) => number) | null = null; }}
class Held {{ list: (() => void) | null = null; }}
function main(): void {{
  let n = 0;
  const o = new Other();
  o.cb = (s) => s.length;
  const hit = (): void => {{ n += 1; }};
  const held = new Held();
  {put}
  console.log(channel<Held[]>(1).trySend([held]), n);
}}
main();
"
        )
    };
    let missed = |(what, put): &(&str, &str)| {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), program(put)).unwrap();
        let refused = |command: &&str| {
            let (ok, said) = velt(command, dir.path());
            !ok && said.contains("this function can be called on another thread")
        };
        let missed = ["check", "build"].into_iter().filter(|c| !refused(c));
        missed.map(|c| format!("{c}, {what}")).collect::<Vec<_>>()
    };
    let missed: Vec<String> = std::thread::scope(|s| {
        let parts = INTO_A_SENT_OBJECT.chunks(4);
        let parts: Vec<_> = parts
            .map(|part| s.spawn(move || part.iter().flat_map(missed).collect::<Vec<_>>()))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(missed.is_empty(), "accepted: {missed:?}");
}

/// A callback in a sent array or map still crosses, however it got there.
#[test]
fn the_functions_a_sent_container_holds_cross_with_it() {
    let dir = test_dir::TestDir::new();
    let cases = [
        "p.jobs.push(change);",
        "const a = p.jobs; a.push(change);",
        "p.jobs.unshift(change);",
        "p.jobs.splice(0, 0, change);",
        "p.jobs = [change];",
        "p.jobs[0] = change;",
        "const a = (p.jobs = []); a.push(change);",
        "p.jobs = [async () => {}]; p.jobs.fill(change);",
        "const a: any = p; a.jobs.push(change);",
        "const a = { ...p }; a.jobs.push(change);",
        "const fn = (dest: Work[]) => { dest.push(change); }; fn(p.jobs);",
        "const add = () => { p.byName.set(\"key\", change); }; add();",
        "p.byName.set(\"a\", async () => {}).set(\"b\", change);",
        "p.more.push([change]);",
        "p.add(change);",
        "p = new Child(change);",
        "p = new WithDefault(); p.jobs.push(change);",
    ];
    for put in cases {
        let src = r#"import { channel } from "velt/sync";
type Work = () => Promise<void>;
class Parcel {
  jobs: Work[] = [];
  byName = new Map<string, Work>();
}
function main() {
  let n = 0;
  const change: Work = async () => { n++; };
  let p = new Parcel();
  PUT
  channel<Parcel>(1).trySend(p);
  console.log(n);
}
main();"#
            .replace("PUT", put);
        let src = if put.contains("p.more") {
            src.replace("class Parcel {", "class Parcel { more: Work[][] = [];")
        } else if put.contains("p.add") {
            src.replace(
                "class Parcel {",
                "class Parcel { add(f: Work) { this.jobs.push(f); }",
            )
        } else if put.contains("new Child") {
            src.replace("function main()", "class Child extends Parcel { constructor(f: Work) { super(); this.jobs.push(f); } }\nfunction main()")
        } else if put.contains("WithDefault") {
            src.replace(
                "function main()",
                "class WithDefault extends Parcel { jobs: Work[] = []; }\nfunction main()",
            )
        } else {
            src
        };
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let check = velt("check", dir.path());
        assert!(
            !check.0 && check.1.contains("modifies captured"),
            "{put}: {check:?}"
        );
        assert_eq!(velt("build", dir.path()), check, "{put}");
    }
}

/// The function is sent by itself. The property it came from can be a
/// getter or a trap, or have been set by a constructor or by a generic call.
#[test]
fn sent_function_values_are_checked_at_the_send() {
    fn check(defs: &str, body: &str, ty: &str, sent: &str, name: &str) {
        let dir = test_dir::TestDir::new();
        let program = format!(
            r#"import {{ channel }} from "velt/sync";
type Job = () => void;
{defs}
function main() {{
  let n = 0;
  {body}
  const c = channel<{ty}>(1);
  c.trySend({sent});
  console.log(n);
}}
main();
"#
        );
        std::fs::write(dir.path().join("main.velt"), &program).unwrap();
        let checked = velt("check", dir.path());
        let built = velt("build", dir.path());
        assert_eq!(checked, built, "{program}");
        let (ok, said) = checked;
        assert!(
            !ok && said.contains(name) && said.contains("sent on a channel here"),
            "{program}\n{said}"
        );
    }

    // A store in a different field gives the graph a function node.
    // It still has none for the value `box` puts in `v`.
    check(
        "function box<T>(x: T): { v: T } { return { v: x }; }",
        "const k = { h: (): void => {} }; k.h(); const o = box<Job>(() => { n++; });",
        "Job",
        "o.v",
        "`n`",
    );
    let keep = "function keep<T>(o: { v: T | null }, v: T): void { o.v = v; }";
    let store = "const o: { v: Job | null } = { v: null }; keep<Job>(o, () => { n++; });";
    check(keep, store, "{ v: Job | null }", "o", "`n`");
    check(keep, store, "Job", "o.v!", "`n`");
    check(
        "",
        "const o = { get f() { return () => { n++; }; } };",
        "Job",
        "o.f",
        "`n`",
    );
    check(
        "",
        "const o = { get f(): Job { return () => { n++; }; } }; const g = o.f;",
        "Job",
        "g",
        "`n`",
    );
    check(
        "class Box { hits = 0; f: Job; constructor() { this.f = () => { this.hits++; }; } }",
        "const o = new Box();",
        "Job",
        "o.f",
        "`this`",
    );
    let same = "function same<T>(x: T): T { return x; }";
    check(
        same,
        "console.log(same(\"a\"));",
        "Job",
        "same(() => { n++; })",
        "`n`",
    );

    check(
        "",
        "const hit = (): void => { n++; }; const o = new Proxy({ f: (): void => {} }, { get() { return hit; } });",
        "Job",
        "o.f",
        "`n`",
    );
    for handler in [
        "get() { return () => { n++; }; }",
        "get: () => () => { n++; }",
        "get(): Job { return () => { n++; }; }",
        "get(_a, _b) { return () => { n++; }; }",
        "get: (_a, _b): Job => () => { n++; }",
    ] {
        let body = format!("const o = new Proxy({{ f: (): void => {{}} }}, {{ {handler} }});");
        check("", &body, "Job", "o.f", "`n`");
    }
    check(
        "",
        "const o: any = new Proxy({ f: (): void => {} }, { get() { return () => { n++; }; } });",
        "any",
        "o.f",
        "`n`",
    );
    check(
        "",
        "const o: any = new Proxy({}, { get: () => () => { n++; } });",
        "Job",
        "o.f",
        "`n`",
    );
}

#[test]
fn a_callback_taken_from_a_getter_or_carried_through_two_calls() {
    for (boundary, program) in [
        (
            "sent on a channel",
            r#"import { channel } from "velt/sync";
type F = () => void;
async function main() {
    let n = 0;
    const bump: F = () => { n++; };
    const { f } = { get f(): F { return bump; } };
    channel<F>(1).trySend(f);
    console.log(n);
}"#,
        ),
        (
            "reaches `spawn`",
            r#"async function run<T>(item: T): Promise<number> {
    const box: T[] = [item];
    const v: any = box[0];
    return await spawn(async (): Promise<number> => await v.add());
}
async function send<U>(f: U): Promise<number> {
    return await run({ add: f });
}
async function main() {
    let n = 0;
    const beside: { cb: () => void } = { cb: () => {} };
    beside.cb();
    const jobs: (() => Promise<number>)[] = [async () => { n++; return n; }];
    const task = send(jobs[0]);
    n += 100;
    console.log(await task, n);
}
await main();"#,
        ),
    ] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), program).unwrap();
        let (ok, said) = velt("check", dir.path());
        assert!(
            !ok && said.contains(boundary) && said.contains("`n`"),
            "{boundary}: {said}"
        );
        assert_eq!(velt("build", dir.path()), (false, said));
    }
}

/// The maker's result matters only on a path that sends it and then
/// uses the same captured variable. A read in the other arm is separate.
#[test]
fn sending_the_result_of_a_generic_call_on_one_path() {
    const CASES: &[(&str, bool)] = &[
        ("if (n > 0) { c.trySend(box(bump)); }", true),
        (
            "for (let i = 0; i < 2; i++) { c.trySend(box(bump)); }",
            true,
        ),
        (
            "try { c.trySend(box(bump)); } catch (e) { console.log(1); }",
            true,
        ),
        (
            "const ok = n > 0 ? c.trySend(box(bump)) : false; console.log(ok);",
            true,
        ),
        ("let o = box(bump); c.trySend(o);", true),
        ("let o = box(bump); c.trySend(o); o = box(calm);", true),
        (
            "let o = box(bump); (o = box(calm), c).trySend(o); o = box(calm);",
            false,
        ),
        (
            "let other = box(bump); c.trySend(box(bump)); other = box(calm); other.v();",
            true,
        ),
        ("const o = box(bump); c.trySend(o); c.trySend(o);", true),
        ("c.trySend(either(bump, true));", true),
        ("channel<{ v: F | null }>(1).trySend(maybe<F>(bump));", true),
        ("if (n > 0) { c.trySend(box(bump)); return; }", false),
        ("if (n > 0) { c.trySend(box(calm)); }", false),
        ("let o = box(bump); o = box(calm); c.trySend(o);", false),
        (
            "let o = box(bump); o.v = calm; c.trySend(o); c.trySend(o);",
            false,
        ),
        ("c.trySend(choose(bump, calm, false));", false),
    ];
    for &(body, refused) in CASES {
        let program = format!(
            r#"import {{ channel }} from "velt/sync";
type F = () => void;
function box<T>(x: T): {{ v: T }} {{ return {{ v: x }}; }}
function either<T>(x: T, k: boolean) {{ if (k) return {{ v: x }}; return {{ v: x }}; }}
function choose<T>(x: T, y: T, k: boolean) {{ if (k) return {{ v: x }}; return {{ v: y }}; }}
function maybe<T>(x?: T): {{ v: T | null }} {{ return {{ v: x ?? null }}; }}
async function main() {{
    let n = 0;
    const bump: F = () => {{ n += 1; }};
    const calm: F = () => {{}};
    bump();
    const beside: {{ cb: F }} = {{ cb: calm }};
    beside.cb();
    const c = channel<{{ v: F }}>(2);
    {body}
    n += 1;
    console.log(n);
}}"#
        );
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), &program).unwrap();
        let checked = velt("check", dir.path());
        assert_eq!(checked, velt("build", dir.path()), "{program}");
        let (ok, said) = checked;
        assert_eq!(ok, !refused, "{program}\n{said}");
        if refused {
            assert!(
                said.contains("`n`") && said.contains("sent on a channel"),
                "{program}\n{said}"
            );
        }
    }
}

//! Programs whose classes extend std's, or that call std through an interface, checked by the unit and
//! whole: both say the same. A pass that looks at the whole program may take a type or an instance
//! that only std's unit has for the program's (#7593: a `Set`'s `union` beside std's own map of
//! locks), and a class of a program that extends one of std's meets the most of std's code.
//!
//! The programs are generated: each class plain, with a method overridden and with a member of its
//! own, and each call of [`FAMILIES`]. A run takes a part of them, `VELT_UNITS_FAMILIES=all` every one.
//! A new class or method of std that walks something belongs in the table.

mod no_window;
mod test_dir;

use std::path::Path;

/// A class that extends one of std's (`{}`: its members), an override, a member of its own, what makes
/// one named `x`, and what is done with it.
struct Family {
    class: &'static str,
    overrides: &'static str,
    own: &'static str,
    make: &'static str,
    calls: &'static [&'static str],
}

const FAMILIES: &[Family] = &[
    Family {
        class: "class X extends Set<string> {{}}",
        overrides: "override add(k: string): this { super.add(k); return this; }",
        own: "override has(k: string): boolean { return super.has(k); }",
        make: r#"const x = new X(); x.add("a"); const o = new Set(["b"]);"#,
        calls: &[
            "x.union(o).size",
            "x.difference(o).size",
            "x.intersection(o).size",
            "x.symmetricDifference(o).size",
            "x.isSubsetOf(o)",
            "x.isSupersetOf(o)",
            "x.isDisjointFrom(o)",
            "o.union(x).size",
            "[...x].length",
            "[...x.keys()].length",
            "[...x.values()].length",
            "[...x.entries()].length",
            "Array.from(x).length",
            "x",
            "String(x)",
            "JSON.stringify(x)",
            "structuredClone(o).size",
            "x.keys().next().value",
            "x.values().toArray()",
            "x.keys()",
            "new Set(x).size",
            "(x as any).size",
            r#"x.delete("a")"#,
            "x[Symbol.iterator]().next().done",
            r#"[...x.keys().map(k => k + "1")].length"#,
            r#"x.values().filter(k => k === "a").toArray().length"#,
            "Object.keys(x).length",
            "x.forEach(v => console.log(v))",
        ],
    },
    Family {
        class: "class X extends Map<string, number> {{}}",
        overrides: "override set(k: string, v: number): this { super.set(k, v); return this; }",
        own: "override get(k: string): number | undefined { return super.get(k); }",
        make: r#"const x = new X(); x.set("a", 1); const o = new Map([["b", 2]]);"#,
        calls: &[
            "[...x].length",
            "[...x.keys()].length",
            "[...x.values()].length",
            "[...x.entries()].length",
            "Array.from(x).length",
            "Array.from(x.entries(), ([k, v]) => k + v).join()",
            "x",
            "String(x)",
            "JSON.stringify(x)",
            "x.keys().next().value",
            "x.values().toArray()",
            "x.entries()",
            "new Map(x).size",
            "(x as any).size",
            r#"(x as any).get("a")"#,
            r#"x.delete("a")"#,
            "Object.fromEntries(x)",
            "new Map([...x, ...o]).size",
            "x.forEach((v, k) => console.log(k, v))",
            "[...x.entries().map(e => e[1])].length",
            "x.entries().find(e => e[1] === 1)",
            "x.values().reduce((a, b) => a + b, 0)",
            r#"new Set(["a"]).union(x).size"#,
            r#"new Set(["a"]).isSubsetOf(x)"#,
            "Map.groupBy([1, 2], n => n % 2).size",
            "x.values().some(v => v > 0)",
            "x.values().every(v => v > 0)",
        ],
    },
    Family {
        class: "class X extends Array<number> {{}}",
        overrides: "override push(...v: number[]): number { return super.push(...v); }",
        own: "get last(): number | undefined { return this[this.length - 1]; }",
        make: "const x = new X(); x.push(3, 1, 2); const o = [5, 4];",
        calls: &[
            "x.length",
            "x.map(n => n + 1).length",
            "x.filter(n => n > 1).length",
            "x.slice(1).length",
            "x.concat(o).length",
            "x.sort((a, b) => a - b)[0]",
            "x.toSorted((a, b) => a - b)[0]",
            "x.reverse()[0]",
            r#"x.join("-")"#,
            "x.indexOf(1)",
            "x.includes(2)",
            "x.find(n => n > 1)",
            "x.flatMap(n => [n, n]).length",
            "x.reduce((a, b) => a + b, 0)",
            "[...x].length",
            "[...x.entries()].length",
            "x",
            "String(x)",
            "JSON.stringify(x)",
            "x.splice(0, 1).length",
            "Array.from(x).length",
            "x.at(-1)",
            "x.some(n => n > 2)",
            "x.every(n => n > 2)",
            "x.fill(0)[0]",
            "(x as any).length",
            "x.keys().next().value",
            "x.values().toArray()",
            "x.forEach(n => console.log(n))",
            "Math.max(...x)",
            "x.flat().length",
            "x.with(0, 9)[0]",
        ],
    },
    Family {
        class: "class X extends Error {{}}",
        overrides: r#"override toString(): string { return "X!"; }"#,
        own: "code = 7;",
        make: r#"const x = new X("m", { cause: new TypeError("t") });"#,
        calls: &[
            "x.message",
            "x.name",
            "String(x)",
            "`${x}`",
            "x",
            "JSON.stringify(x)",
            "x.cause",
            "x instanceof Error",
            "(x as any).message",
            "typeof x.stack",
            "Object.keys(x).length",
            "(() => { try { throw x; } catch (e) { return String(e); } })()",
            r#"new AggregateError([x], "all").errors.length"#,
            "Promise.reject(x).catch(e => console.log(String(e)))",
            "Promise.allSettled([Promise.reject(x)]).then(r => console.log(r[0].status))",
            "Promise.any([Promise.reject(x)]).catch(e => console.log(e.errors.length))",
            "Promise.race([Promise.reject(x)]).catch(e => console.log(e.message))",
            "Error.isError(x)",
            "structuredClone({ m: x.message }).m",
        ],
    },
    Family {
        class: "class X extends EventTarget {{}}",
        overrides: "override dispatchEvent(e: Event): boolean { return super.dispatchEvent(e); }",
        own: "n = 0;",
        make: r#"const x = new X(); x.addEventListener("a", () => console.log("got"));"#,
        calls: &[
            r#"x.dispatchEvent(new Event("a"))"#,
            "x",
            "JSON.stringify(x)",
            "(x as any).n",
            r#"x.removeEventListener("a", () => {})"#,
            "AbortSignal.any([AbortSignal.abort()]).aborted",
        ],
    },
    Family {
        class: "class X extends Event {{}}",
        overrides: r#"get [Symbol.toStringTag](): string { return "X"; }"#,
        own: "n = 1;",
        make: r#"const x = new X("a"); const t = new EventTarget(); t.addEventListener("a", (e) => console.log(e.type));"#,
        calls: &[
            "t.dispatchEvent(x)",
            "x.type",
            "x.defaultPrevented",
            "x",
            "String(x)",
        ],
    },
    Family {
        class: "class X extends ReadableStream<string> {{}}",
        overrides: "override getReader(): ReadableStreamDefaultReader<string> { return super.getReader(); }",
        own: "n = 1;",
        make: r#"const x = new X({ start(c) { c.enqueue("a"); c.close(); } });"#,
        calls: &[
            "await x.getReader().read()",
            "x.tee().length",
            "x.locked",
            "await x.cancel()",
            "await Array.fromAsync(x)",
            "x",
            "await x.pipeTo(new WritableStream({ write(c) { console.log(c); } }))",
            "x.pipeThrough(new TransformStream()).locked",
            "await new Response(x.pipeThrough(new TextEncoderStream())).text()",
        ],
    },
    Family {
        class: "class X extends Uint8Array {{}}",
        overrides: "get first(): number { return this[0]; }",
        own: "n = 1;",
        make: "const x = new X([3, 1, 2]);",
        calls: &[
            "x.length",
            "x.map(n => n + 1).length",
            "x.subarray(1).length",
            "x.slice(1).length",
            "[...x].length",
            "x",
            "x.join()",
            "new TextDecoder().decode(x)",
            "x.toSorted()[0]",
            "new Blob([x]).size",
            "structuredClone(x).length",
        ],
    },
    Family {
        class: "class X extends Date {{}}",
        overrides: r#"override toString(): string { return "d"; }"#,
        own: "n = 1;",
        make: "const x = new X(0);",
        calls: &[
            "x.getTime()",
            "x.toISOString()",
            "JSON.stringify(x)",
            "String(x)",
            "`${x}`",
            "x",
            "+x",
            "structuredClone(x).getTime()",
        ],
    },
    Family {
        class: "class X extends Promise<number> {{}}",
        overrides: "",
        own: "n = 1;",
        make: "const x = new X((r) => r(1));",
        calls: &[
            "await x",
            "await x.then(n => n + 1)",
            "await Promise.all([x])",
        ],
    },
    Family {
        class: "class X extends WeakMap<object, number> {{}}",
        overrides: "override get(k: object): number | undefined { return super.get(k); }",
        own: "n = 1;",
        make: "const k = {}; const x = new X(); x.set(k, 1);",
        calls: &[
            "x.get(k)",
            "x.has(k)",
            "x.delete(k)",
            "x",
        ],
    },
    Family {
        class: "class X extends URLSearchParams {{}}",
        overrides: "override get(k: string): string | null { return super.get(k); }",
        own: "n = 1;",
        make: r#"const x = new X("a=1&b=2");"#,
        calls: &[
            r#"x.get("a")"#,
            "[...x].length",
            "[...x.keys()].length",
            "x.toString()",
            "Object.fromEntries(x)",
            "new URLSearchParams(x).size",
            "x",
            "x.sort()",
        ],
    },
    Family {
        class: "class X extends Headers {{}}",
        overrides: "override get(k: string): string | null { return super.get(k); }",
        own: "n = 1;",
        make: r#"const x = new X({ a: "1" });"#,
        calls: &[
            r#"x.get("a")"#,
            "[...x].length",
            "[...x.keys()].length",
            "Object.fromEntries(x.entries())",
            r#"new Headers(x).get("a")"#,
            "x",
            r#"new Response("", { headers: x }).headers.get("a")"#,
        ],
    },
    Family {
        class: "class X extends Iterator<number> { i = 0; next(): IteratorResult<number> { this.i++; return this.i < 4 ? { done: false, value: this.i } : { done: true, value: undefined }; }{+} }",
        overrides: "override toArray(): number[] { return [7]; }",
        own: "n = 1;",
        make: "const x = new X();",
        calls: &[
            "x.toArray().length",
            "x.map(n => n + 1).toArray().length",
            "[...x].length",
            "x.take(2).toArray().length",
            "x.drop(1).toArray().length",
            "x.flatMap(n => [n, n]).toArray().length",
            "x.reduce((a, b) => a + b, 0)",
            "x.some(n => n > 2)",
            "new Set(x).size",
            "Array.from(x).length",
            "x",
        ],
    },
];

/// A generic default method of an interface, on values whose types only its instances name.
const SHAPE: &str = r#"interface Shape<T> { get(): T; both<U>(f: (t: T) => U): U[] { return [f(this.get()), f(this.get())]; } }
class H<T> implements Shape<T> { constructor(private t: T) {} get(): T { return this.t; } }
"#;

const SHAPE_CALLS: &[&str] = &[
    "new H(1).both(n => n + 1).length",
    r#"new H("a").both(n => new Map([[n, n]])).length"#,
    r#"((s: Shape<string>) => s.both(x => new Set([x]).union(new Set(["b"])).size))(new H("a"))"#,
    "[...new Map([[1, new H(2)]]).values().map(h => h.get())]",
    "((s: Shape<number>) => JSON.stringify(s.both(n => n)))(new H(1))",
];

/// Every program.
fn programs() -> Vec<String> {
    let done = |call: &str| match call.contains("console.log") {
        true => format!("{call};\n"),
        false => format!("console.log({call});\n"),
    };
    let mut out = vec![];
    for f in FAMILIES {
        for (i, members) in ["", f.overrides, f.own].iter().enumerate() {
            if i > 0 && members.is_empty() {
                continue;
            }
            let class = f
                .class
                .replace("{+}", members)
                .replace("{}", &format!("{{ {members} }}"));
            out.extend((f.calls.iter()).map(|c| format!("{class}\n{}\n{}", f.make, done(c))));
        }
    }
    out.extend(SHAPE_CALLS.iter().map(|c| format!("{SHAPE}{}", done(c))));
    out
}

/// `velt check` of `main.velt` in `dir`, by units as `units` says.
fn check(dir: &Path, units: &str, make: bool) -> String {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", dir.join("../units"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_SAY")
        .env_remove("VELT_UNITS_MAKE");
    if make {
        cmd.env("VELT_UNITS_MAKE", "1");
    }
    let out = cmd.output().unwrap();
    format!("{}\n{}", out.status, String::from_utf8_lossy(&out.stderr))
}

#[test]
fn classes_that_extend_std_s_are_checked_by_the_unit_as_whole() {
    let dir = test_dir::TestDir::new();
    let all = programs();
    let every = match std::env::var("VELT_UNITS_FAMILIES").as_deref() {
        Ok("all") => 1,
        _ => 37,
    };
    // The first is a `Set`'s `union`.
    let taken: Vec<&String> = all.iter().step_by(every).collect();
    let made = dir.path().join("made");
    std::fs::create_dir_all(&made).unwrap();
    std::fs::write(made.join("main.velt"), "console.log(1);\n").unwrap();
    check(&made, "2", true);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let differ = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for worker in 0..4 {
            let (next, differ, taken) = (&next, &differ, &taken);
            let app = dir.path().join(format!("app{worker}"));
            s.spawn(move || {
                std::fs::create_dir_all(&app).unwrap();
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(program) = taken.get(i) else { break };
                    std::fs::write(app.join("main.velt"), program).unwrap();
                    let (unit, whole) = (check(&app, "always", false), check(&app, "off", false));
                    if unit != whole {
                        let said = format!("{program}\nby the unit: {unit}\nwhole: {whole}");
                        differ.lock().unwrap().push(said);
                    }
                }
            });
        }
    });
    let differ = differ.into_inner().unwrap();
    assert!(
        differ.is_empty(),
        "{} differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

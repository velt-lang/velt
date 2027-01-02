//! Local async closures (`ownership::local_async`, #208): an async closure that never reaches a
//! thread boundary shares its captures with its calls (`FnDef::shares_captures`) and may modify
//! them; one that may reach one keeps per-call copies, and modifying a capture is an error that
//! names where it leaves its task.

mod common;

use common::programs::{err_src, ok_src};
use velt_sema::hir::{Def, Program};

/// `shares_captures` of each async closure created in function `f` (in definition order).
fn local(p: &Program, f: &str) -> Vec<bool> {
    p.defs
        .iter()
        .filter_map(|d| match d {
            Def::Fn(c) if c.is_async && c.name.starts_with(&format!("{f}::{{closure#")) => {
                Some(c.shares_captures)
            }
            _ => None,
        })
        .collect()
}

/// The locals of `f` that live in cells.
fn cells(p: &Program, f: &str) -> Vec<String> {
    p.defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(c) if c.name == f => Some(
                c.body
                    .locals
                    .iter()
                    .filter(|l| l.boxed)
                    .map(|l| l.name.clone())
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn closures_that_stay_on_their_task_are_local() {
    let p = ok_src(
        "class Ctx { n: i64 = 0; }
         function methods(ctx: Ctx): (by: i64) => Promise<i64> {
           return async (by: i64): Promise<i64> => { ctx.n += by; return ctx.n; };
         }
         async function main() {
           let count = 0;
           const bump = async (): Promise<i64> => { count += 1; return count; };
           const fs: (() => Promise<i64>)[] = [];
           fs.push(async (): Promise<i64> => count);
           await Promise.all([bump(), bump()]);
           count = 10;
           const inc = methods(new Ctx());
           console.log(await inc(1), await fs[0](), count);
         }",
    );
    assert_eq!(local(&p, "methods"), vec![true]);
    assert_eq!(local(&p, "main"), vec![true, true]);
    assert_eq!(cells(&p, "main"), vec!["count".to_string()]);
}

#[test]
fn spawned_closures_are_not_local() {
    let p = ok_src(
        "async function later(f: () => Promise<i64>): Promise<i64> { return await spawn(f()); }
         async function main() {
           const n = 1;
           const direct = async (): Promise<i64> => n;
           await spawn(direct());
           await later(async (): Promise<i64> => n + 1);
           await spawn(async (): Promise<i64> => n + 2);
           const kept = async (): Promise<i64> => n + 3;
           console.log(await kept());
         }",
    );
    assert_eq!(local(&p, "main"), vec![false, false, false, true]);
}

#[test]
fn closures_in_crossing_objects_are_not_local() {
    // `Jobs` reaches `spawn`, so a closure of its field's type stored anywhere may too; one of
    // another shape stays local.
    let p = ok_src(
        "class Jobs { run: () => Promise<i64>; constructor(r: () => Promise<i64>) { this.run = r; } }
         class Other { run: (x: i64) => Promise<i64>; constructor(r: (x: i64) => Promise<i64>) { this.run = r; } }
         async function work(j: Jobs): Promise<i64> { return await j.run(); }
         async function main() {
           const k = 2;
           const j = new Jobs(async (): Promise<i64> => k);
           const o = new Other(async (x: i64): Promise<i64> => x * k);
           await spawn(work(j));
           console.log(await o.run(1));
         }",
    );
    assert_eq!(local(&p, "main"), vec![false, true]);
}

#[test]
fn captures_of_a_crossing_closure_cross() {
    let p = ok_src(
        "async function main() {
           const k = 2;
           const inner = async (): Promise<i64> => k;
           await spawn(async (): Promise<i64> => await inner());
         }",
    );
    assert_eq!(local(&p, "main"), vec![false, false]);
}

#[test]
fn modifying_a_capture_of_a_crossing_closure_is_an_error() {
    let r = err_src(
        "async function main() { let total = 0; const t = spawn(async () => { total += 1; }); await t; }",
    );
    assert!(r.contains("modifies captured `total`"), "{r}");
    assert!(r.contains("reaches `spawn` here"), "{r}");
    assert!(r.contains("shared"), "{r}");
    let r = err_src(
        "class Box { f: () => Promise<void>; constructor(f: () => Promise<void>) { this.f = f; } }
         async function run(b: Box) { await b.f(); }
         async function main() {
           let n = 0;
           const b = new Box(async () => { n += 1; });
           await spawn(run(b));
         }",
    );
    assert!(
        r.contains("is stored in a `Box`, which reaches `spawn` here"),
        "{r}"
    );
}

#[test]
fn a_boundary_in_std_is_reported_at_the_users_call() {
    let r = err_src(
        "import { channel } from \"velt/sync\";
         async function main() {
           let n = 0;
           const ch = channel<() => Promise<void>>();
           await ch.send(async () => { n += 1; });
         }",
    );
    assert!(r.contains("is sent on a channel here"), "{r}");
    assert!(!r.contains("channel.velt"), "{r}");
}

/// A call through a function value or an interface method runs on this task, so a closure passed
/// to one stays local (#2726): a middleware's `next` shares what it captured and may change it.
#[test]
fn closures_passed_to_function_values_stay_local() {
    let p = ok_src(
        "interface Runner { run(g: () => Promise<void>): Promise<void>; }
         class Now implements Runner { async run(g: () => Promise<void>): Promise<void> { await g(); } }
         async function main() {
           let n = 0;
           const take = async (g: () => Promise<void>): Promise<void> => { await g(); };
           await take(async () => { n += 1; });
           const r: Runner = new Now();
           await r.run(async () => { n += 1; });
           console.log(n);
         }",
    );
    assert_eq!(local(&p, "main"), vec![true, true, true]);
    assert_eq!(cells(&p, "main"), vec!["n".to_string()]);
}

/// What an unknown callee keeps, it keeps in the heap: a closure passed to one crosses when a
/// value that crosses holds its function type, here a parameter the callee spawns.
#[test]
fn closures_passed_to_function_values_follow_the_heap_rule() {
    let r = err_src(
        "async function main() {
           let n = 0;
           const later = (g: () => Promise<void>): void => { spawn(g()); };
           later(async () => { n += 1; });
         }",
    );
    assert!(r.contains("modifies captured `n`"), "{r}");
    assert!(!r.contains("function value"), "{r}");
    // A named function used as a value is called the same way.
    let r = err_src(
        "function later(g: () => Promise<void>): void { spawn(g()); }
         async function main() {
           let n = 0;
           const l: (g: () => Promise<void>) => void = later;
           l(async () => { n += 1; });
         }",
    );
    assert!(r.contains("modifies captured `n`"), "{r}");
}

#[test]
fn a_spawned_tasks_result_crosses() {
    let r = err_src(
        "async function make(): Promise<() => Promise<i64>> {
           let n = 0;
           return async (): Promise<i64> => { n += 1; return n; };
         }
         async function main() { const f = await spawn(make()); console.log(await f()); }",
    );
    assert!(r.contains("modifies captured `n`"), "{r}");
    assert!(r.contains("reaches `spawn` here"), "{r}");
}

#[test]
fn generic_parameters_keep_the_callers_types() {
    let r = err_src(
        "class Job { run: () => Promise<void>; constructor(r: () => Promise<void>) { this.run = r; } }
         function wrap<T>(x: T): shared<Mutex<T>> { return shared(new Mutex<T>(x)); }
         async function main() {
           let n = 0;
           const w = wrap<Job>(new Job(async () => { n += 1; }));
         }",
    );
    // The `Mutex<T>` made in `wrap<T>` crosses with `wrap<Job>`'s instantiation.
    assert!(
        r.contains("is stored in a `Mutex<Job>`, which reaches `shared(...)` here"),
        "{r}"
    );
}

/// A crossing parameter that can't hold a function value carries no closure across (#3429).
/// std's `Symbol(description)` puts its string in the symbol's record with `slotPut`, a channel's
/// boundary for this check. sigx uses `Symbol` as a generic function value through `unknown`
/// (`createToken`), whose type then matches the calls through every generic function type: their
/// arguments crossed, and with them the closures their instantiations hold (`n`'s here, in a
/// `(() => void)[]` kept and run on this task). Node prints `1 x`.
#[test]
fn a_crossing_string_parameter_lets_no_closure_cross() {
    ok_src(
        "export const createToken = Symbol as unknown as <T>(description: string) => symbol;
         type Test<T> = { test: (x: T) => boolean };
         function keep<T>(xs: T[], t: Test<T>): T[] {
           const out: T[] = [];
           for (const x of xs) {
             if (t.test(x)) {
               out.push(x);
             }
           }
           return out;
         }
         function main() {
           let n = 0;
           const jobs: (() => void)[] = [() => { n++; }];
           const all: Test<() => void> = { test: (j: () => void): boolean => true };
           for (const j of keep(jobs, all)) {
             j();
           }
           console.log(n, createToken<number>(\"x\").description);
         }",
    );
}

/// `src` checked as std code, which may move a value into raw memory with `slotPut` (a channel's
/// boundary for this check); the rendered diagnostics.
fn std_diagnostics(src: &str) -> String {
    let mut l = common::programs::load_src(src);
    let root = l.root;
    l.modules[root].is_std = true;
    let (_, d) = l.check();
    l.render(&d)
}

/// std's `slotPut<U>(at, value)` of a closure that changes what it captured, held in a value of
/// type `U` (`decls` declares `F` and `Box`; `local` makes the value from `job`).
fn slot_put_of(decls: &str, u: &str, local: &str) -> String {
    std_diagnostics(&format!(
        "import {{ slotPut }} from \"velt/lang/intrinsics\";
         type F = () => Promise<void>;
         class Box {{ f: F; constructor(f: F) {{ this.f = f; }} }}
         {decls}
         async function main() {{
           let n = 0;
           const job: F = async () => {{ n += 1; }};
           const v: {u} = {local};
           if (false) {{
             // SAFETY: test code, never run.
             unsafe {{ slotPut<{u}>(16, v); }}
           }}
           await job();
           console.log(n);
         }}"
    ))
}

/// What a value carries across a boundary is read from its type at the boundary
/// (`types::carries_fn`, #379): a union is asked through each member its declaration lists, with
/// its type arguments in their places, so a function in any member still crosses, and a union of
/// strings and numbers carries none.
#[test]
fn a_union_carries_a_function_in_any_member() {
    let crosses = "modifies captured `n`";
    // A class member, a function member, an array of the union, and a generic union alias at a
    // function type.
    for (decls, u, local) in [
        ("", "string | Box", "new Box(job)"),
        ("", "string | F", "job"),
        ("", "(string | F)[]", "[\"a\", job]"),
        ("type Or<T> = string | T;", "Or<F>", "job"),
        (
            "type Two<T> = number | Box | T;",
            "Two<string>",
            "new Box(job)",
        ),
    ] {
        let d = slot_put_of(decls, u, local);
        assert!(d.contains(crosses), "{u}: {d}");
    }
    // Members that hold no function: the closure isn't in the value, and nothing crosses.
    for (u, local) in [
        ("string | number", "\"a\""),
        ("(string | number)[]", "[\"a\", 1]"),
    ] {
        let d = slot_put_of("", u, local);
        assert!(!d.contains("error"), "{u}: {d}");
    }
}

/// std makes the `resolve` of every promise with one closure. Where the one of a `Promise<string>`
/// goes to another task, what settles promises of other types stays on its own.
#[test]
fn a_crossing_resolve_is_one_of_its_promises_type() {
    let program = |sent: &str| {
        format!(
            "import {{ channel }} from \"velt/sync\";
             type Job = {{ run: () => Promise<void> }};
             async function main() {{
               let n = 0;
               const text = Promise.withResolvers<string>();
               const job = Promise.withResolvers<Job>();
               const any = Promise.withResolvers<any>();
               const texts = channel<(v: string) => void>(1);
               const jobs = channel<(v: Job) => void>(1);
               const anys = channel<(v: any) => void>(1);
               {sent}
               job.resolve({{ run: async (): Promise<void> => {{ n += 1; }} }});
               any.resolve({{ run: async (): Promise<void> => {{ n += 1; }} }});
               console.log(n);
             }}"
        )
    };
    ok_src(&program("await texts.send(text.resolve);"));
    for sent in [
        "await jobs.send(job.resolve);",
        "await anys.send(any.resolve);",
    ] {
        let e = err_src(&program(sent));
        assert!(e.contains("modifies captured `n`"), "{sent}: {e}");
    }
}

/// Past either limit of the search for instantiations, the resolver of a promise of text
/// still cannot be the call that takes a job. A resolver of a job must still count.
#[test]
fn a_resolver_with_many_callers_only_takes_what_it_can_settle() {
    for deep in [true, false] {
        let mut calls = String::new();
        for i in 0..if deep { 17 } else { 66 } {
            let make = if deep && i > 0 {
                format!("make{}<T>()", i - 1)
            } else {
                "Promise.withResolvers<T>()".into()
            };
            calls.push_str(&format!("function make{i}<T>() {{ return {make}; }}\n"));
            if !deep || i == 16 {
                calls.push_str(&format!("make{i}<string>();\n"));
            }
        }
        let program = |ty: &str| {
            format!(
                r#"import {{ channel }} from "velt/sync";
                type Work = () => Promise<void>;
                type Sink = {{ put: (job: Work) => void }};
                function sink(): Sink {{ return {{ put: (job) => {{ const jobs: Work[] = [job]; }} }}; }}
                {calls}
                async function test() {{
                    const tx = channel<(v: {ty}) => void>(1);
                    const pair = Promise.withResolvers<{ty}>();
                    await tx.send(pair.resolve);
                    let n = 0;
                    sink().put(async (): Promise<void> => {{ n++; }});
                    console.log(n);
                }}
                await test();"#
            )
        };
        ok_src(&program("string"));
        let e = err_src(&program("Work"));
        assert!(e.contains("modifies captured `n`"), "{e}");
    }
}

/// The table std shares for open files holds the functions that wake its readers, each a
/// `() => void`. It says nothing of a package's closures of that shape, nor of the program's: they
/// cross where the package itself hands std the value that holds them.
#[test]
fn a_package_closure_crosses_only_where_the_package_hands_it_over() {
    let checked = |uses: &str| {
        let pack = format!(
            "import {{ channel }} from \"velt/sync\";
             class Jobs {{ list: (() => void)[] = []; }}
             function kept<T>(x: T): T {{ return x; }}
             export async function count(): Promise<i64> {{
               const seen: i64[] = [];
               const jobs = new Jobs();
               jobs.list.push(async (): Promise<void> => {{ seen.push(1); }});
               for (const j of jobs.list) {{ j(); }}
               {uses}
               return seen.length as i64;
             }}"
        );
        let l = common::programs::load_with_package(
            &pack,
            "import { fsOpenRead, fsReaderRead } from \"velt/fs/stream_sched\";
             import { count } from \"./pack\";
             async function main() {
               const r = await fsOpenRead(\"x\");
               await fsReaderRead(r.value, 0);
               console.log(await count());
             }
             main();",
        );
        let (_, d) = l.check();
        l.render(&d)
    };
    assert_eq!(checked(""), "");
    for uses in [
        "const ch = channel<Jobs>(1); await ch.send(jobs);",
        "const ch = channel<Jobs>(1); await ch.send(kept(jobs));",
        "const ch = channel<() => void>(1); await ch.send(jobs.list[0]);",
        "const all = shared(new Mutex<Jobs>(jobs)); all.with((j) => j.list.length);",
        "const t = Promise.withResolvers<Jobs>(); const ch = channel<(v: Jobs) => void>(1);
         await ch.send(t.resolve); t.resolve(jobs);",
    ] {
        let e = checked(uses);
        assert!(e.contains("modifies captured `seen`"), "{uses}: {e}");
    }
}

/// A sync closure of a package runs on a copy of what it captured where the package gives it to a
/// `NativeCallback` or a channel: a change it makes there is refused, as by the package's own check, and
/// the error says whose code it is (#8568). One that changes nothing, or that only has the type of one
/// that is given away, is not.
#[test]
fn a_package_s_sync_closure_that_loses_its_changes_is_refused() {
    let checked = |body: &str, main: &str| {
        let pack = format!(
            "import {{ channel }} from \"velt/sync\";
             import {{ CallbackContext, NativeCallback }} from \"velt/ffi\";
             type Each = (i: i32, context: CallbackContext) => void;
             export function each(f: (i: i32) => void): void {{ using c = new NativeCallback<Each>(f); }}
             export function later(f: (i: i32) => void): void {{ each((i) => {{ f(i + 1); }}); }}
             export function here(f: (i: i32) => void): void {{ f(1); }}
             export function same<T>(x: T): T {{ return x; }}
             class Sum {{ n: i32 = 0; add(i: i32): void {{ this.n += i; }} get(): i32 {{ return this.n; }} }}
             export function total(): i32 {{ {body} }}"
        );
        let l = common::programs::load_with_package(
            &pack,
            &format!(
                "import {{ channel }} from \"velt/sync\";
                 import {{ here, same, total }} from \"./pack\";
                 async function main() {{ {main} console.log(total()); }}
                 main();"
            ),
        );
        let (_, d) = l.check();
        l.render(&d)
    };
    let sum = "let sum: i32 = 0;";
    for (body, name) in [
        ("each((i) => { sum += i; }); return sum;", "sum"),
        ("later((i) => { sum += i; }); return sum;", "sum"),
        ("const add = (i: i32) => { sum += i; }; each((i) => { add(i); }); return sum;", "sum"),
        ("const h = { on: (i: i32) => { sum += i; } }; each(h.on); return sum;", "sum"),
        ("const xs: i32[] = []; each((i) => { xs.push(i); }); return xs.length as i32;", "xs"),
        ("const o = { n: sum }; each((i) => { o.n += i; }); return o.n;", "o"),
        ("const s = new Sum(); each((i) => { s.add(i); }); return s.n;", "s"),
        ("const m = new Map<string, i32>(); each((i) => { m.set(\"a\", i); }); return m.size as i32;", "m"),
        ("const c = channel<(i: i32) => void>(1); c.trySend((i) => { sum += i; }); return sum;", "sum"),
    ] {
        let e = checked(&format!("{sum} {body}"), "");
        assert!(e.contains(&format!("captured `{name}`")), "{body}: {e}");
        assert!(e.contains("this is in the package `"), "{body}: {e}");
        assert_eq!(e.matches("error:").count(), 1, "{body}: {e}");
    }
    for (body, main) in [
        ("here((i) => { sum += i; }); return sum;", ""),
        ("each((i) => { let n = i; n += 1; }); return sum;", ""),
        (
            "const s = new Sum(); each((i) => { s.get(); }); return sum;",
            "",
        ),
        (
            "const all = shared(0); each((i) => { all.add(i as i64); }); return sum;",
            "",
        ),
        // Another of the type is given away: by the package, and by the program.
        (
            "each((i) => {}); const k = { on: (i: i32) => { sum += i; } }; here(k.on); return sum;",
            "",
        ),
        (
            "here(same((i: i32) => { sum += i; })); return sum;",
            "const c = channel<(i: i32) => void>(1); await c.send(same((i: i32) => {}));",
        ),
    ] {
        assert_eq!(checked(&format!("{sum} {body}"), main), "", "{body}");
    }
}

/// What a task is given is followed back only through values that can hold a function. A text or an
/// object of numbers holds none, and says nothing of what a function that stores in an `any` puts
/// in others it gets (`put`); an object that has a function may, and so may one of a subclass.
#[test]
fn a_value_that_holds_no_function_takes_nothing_across() {
    let program = |kind: &str, make: &str| {
        // (Any `Set` may be one of a class that extends it, where there is one.)
        let bag = match make.contains("Bag") {
            true => {
                "class Bag extends Set<number> {
                   run: () => Promise<void>;
                   constructor(f: () => Promise<void>) { super(); this.run = f; }
                 }"
            }
            false => "",
        };
        format!(
            "type Named = {{ name: string; run: () => Promise<void> }};
             type Plain = {{ side: f64; box: readonly [f64, f64]; lands: readonly i64[] }};
             type Kind = \"a\" | 1 | true;
             class Base {{ n = 1; }}
             class Holds extends Base {{
               run: () => Promise<void>;
               constructor(f: () => Promise<void>) {{ super(); this.run = f; }}
             }}
             {bag}
             class Alone {{ n = 1; next: Alone | null = null; }}
             function put(o: any, k: string, v: any): void {{ if (typeof o === \"object\") {{ o[k] = v; }} }}
             async function work(x: {kind}): Promise<void> {{ console.log(typeof x); }}
             async function send(x: {kind}): Promise<void> {{ put(x, \"n\", 1); await spawn(work(x)); }}
             async function main() {{
               let n = 0;
               const job = async (): Promise<void> => {{ n += 1; }};
               const named: Named = {{ name: \"x\", run: job }};
               const kept: any = {{}};
               put(kept, \"job\", named);
               const it: {kind} = {make};
               await send(it);
               await job();
               console.log(n);
             }}"
        )
    };
    let mut wrong = vec![];
    for (kind, make) in [
        ("string", "\"text\""),
        ("number", "1.5"),
        ("i64", "1"),
        ("boolean", "true"),
        ("string | null", "\"text\""),
        ("string | number", "\"text\""),
        ("Kind", "\"a\""),
        ("number[]", "[1.5]"),
        ("Plain", "{ side: 1.0, box: [1.0, 2.0], lands: [1] }"),
        ("Plain[]", "[{ side: 1.0, box: [1.0, 2.0], lands: [1] }]"),
        ("Alone", "new Alone()"),
        ("Set<string>", "new Set<string>()"),
        ("Record<string, number>", "{ a: 1 }"),
    ] {
        let (p, d) = common::programs::load_src(&program(kind, make)).check();
        if p.is_none() {
            wrong.push(format!("{kind} is refused: {} errors", d.len()));
        }
    }
    for (kind, make) in [
        ("Named", "named"),
        ("any", "named"),
        ("Base", "new Holds(job)"),
        ("Set<number>", "new Bag(job)"),
    ] {
        let e = err_src(&program(kind, make));
        if !e.contains("modifies captured `n`") {
            wrong.push(format!("{kind}: {e}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A resolver may be only one of the ways a parameter crosses. The channel takes
/// the argument independently of which type of resolver another task holds.
#[test]
fn a_parameter_both_sent_and_used_to_settle_still_crosses() {
    for deep in [true, false] {
        let mut wrappers = String::new();
        for i in 0..if deep { 17 } else { 66 } {
            let from = if deep && i > 0 {
                format!("wrap{}", i - 1)
            } else {
                "make".into()
            };
            wrappers.push_str(&format!(
                "function wrap{i}<T>(box: Channel<T>) {{ return {from}<T>(box); }}\n"
            ));
            if !deep {
                wrappers.push_str(&format!("wrap{i}<string>(channel<string>(1));\n"));
            }
        }
        for order in [
            "p.resolve(v); box.trySend(v);",
            "box.trySend(v); p.resolve(v);",
        ] {
            let src = format!(
                r#"import {{ channel, Channel }} from "velt/sync";
                type Work = () => Promise<void>;
                function make<T>(box: Channel<T>) {{
                    const p = Promise.withResolvers<T>();
                    return {{ put: (v: T) => {{ {order} }} }};
                }}
                {wrappers}
                const text = wrap16<string>(channel<string>(1));
                channel<(s: string) => void>(1).trySend(text.put);
                function give() {{
                    const jobs = wrap16<Work>(channel<Work>(1));
                    let n = 0;
                    jobs.put(async (): Promise<void> => {{ n++; }});
                    console.log(n);
                }}
                give();"#
            );
            let e = err_src(&src);
            assert!(e.contains("modifies captured `n`"), "{deep} {order}: {e}");
        }
    }
}

/// The same call through an any can pass a closure, even at the limit of the
/// search for instances. A primitive instance beside it doesn't change that.
#[test]
fn dynamic_call_to_a_resolver_that_takes_a_job() {
    let mut wrappers = String::new();
    for i in 0..17 {
        let from = if i == 0 {
            "Promise.withResolvers".into()
        } else {
            format!("wrap{}", i - 1)
        };
        wrappers.push_str(&format!(
            "function wrap{i}<T>() {{ return {from}<T>(); }}\n"
        ));
    }
    for (ty, value) in [
        ("Work", "job"),
        ("Box", "{ job }"),
        ("any", "job"),
        ("unknown", "job"),
        ("Work | string", "job"),
    ] {
        for make in ["Promise.withResolvers", "wrap16"] {
            let src = format!(
                r#"import {{ channel }} from "velt/sync";
                type Work = () => Promise<void>;
                type Box = {{ job: Work }};
                {wrappers}
                function give() {{
                    let n = 0;
                    const job = async (): Promise<void> => {{ n++; }};
                    const text = Promise.withResolvers<string>();
                    const p = {make}<{ty}>();
                    channel<(v: {ty}) => void>(1).trySend(p.resolve);
                    const f: any = {{ put: p.resolve, text: text.resolve }};
                    f.put({value});
                    console.log(n);
                }}
                give();"#
            );
            let e = err_src(&src);
            assert!(e.contains("modifies captured `n`"), "{ty} {make}: {e}");
        }
    }
}

#[test]
fn an_any_call_can_pass_a_job_to_a_generic_function() {
    let e = err_src(
        r#"import { channel } from "velt/sync";
        type Work = () => Promise<void>;
        function send<T>(v: T): void { channel<T>(1).trySend(v); }
        function give() {
            let n = 0;
            const put: (v: Work) => void = send;
            const f: any = put;
            f(async (): Promise<void> => { n++; });
        }
        give();"#,
    );
    assert!(e.contains("modifies captured `n`"), "{e}");
}

#[test]
fn guarded_growth_names_the_function_when_the_check_stops_expanding_it() {
    // The branch can only run once at run time, but the crossing check sees both paths.
    let errors = err_src(
        r#"
        type Primitive = string | number | boolean | symbol | bigint | null | undefined;
        function isPrimitive(x: unknown): x is Primitive {
            return x === null || (typeof x !== "object" && typeof x !== "function");
        }
        function send<T>(x: T): void {
            const box: T[] = [x];
            const v = box[0];
            spawn(async () => { const kind = typeof v; });
        }
        function relay<T>(x: T): void {
            send(x);
            if (isPrimitive(x)) relay({ value: x });
        }
        async function main() {
            let n = 0;
            const jobs: (() => Promise<void>)[] = [async (): Promise<void> => { n++; }];
            relay(2);
            await jobs[0]();
            console.log(n);
        }
    "#,
    );
    assert!(
        errors.contains("growing recursive instantiations of `relay`"),
        "{errors}"
    );
}

#[test]
fn swapping_parameters_does_not_limit_the_other_callers_of_a_recursive_function() {
    let calls = (0..20)
        .map(|i| {
            format!(
                "relay<[T, {i}], [T, {}]>([x, {i}], [x, {}], true);",
                i + 20,
                i + 20
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    ok_src(
        &r#"
        function send<T>(x: T): void {
            const box: T[] = [x];
            const v: any = box[0];
            spawn(async () => { const kind = typeof v; });
        }
        function relay<A, B>(x: A, y: B, first: boolean): void {
            send(x);
            if (first) relay(y, x, false);
        }
        function fan<T>(x: T): void { CALLS }
        async function main() {
            let n = 0;
            const jobs: (() => Promise<void>)[] = [async (): Promise<void> => { n++; }];
            fan(1);
            await jobs[0]();
        }
    "#
        .replace("CALLS", &calls),
    );
}

#[test]
fn a_generic_literal_halfway_to_the_task_keeps_the_callers_type() {
    // At step nine, eight more generic calls separate the literal from
    // the send. The callback also exists in the program that sends a number.
    let mut steps = String::new();
    for i in 1..=18 {
        let next = if i == 1 {
            "send".into()
        } else {
            format!("step{}", i - 1)
        };
        let arg = if i == 9 { "VALUE" } else { "x" };
        steps.push_str(&format!(
            "function step{i}<T>(x: T): void {{ {next}({arg}); }}\n"
        ));
    }
    for value in ["{ v: x }", "box(x)"] {
        check_boxed_send(&steps.replace("VALUE", value), "step18");
    }
}

#[test]
fn a_generic_literal_sent_alongside_many_other_types() {
    // Send the argument last. Stopping at the first 64 instantiations
    // would miss the only function that can reach the task.
    let mut fan = String::from("function fan<T>(x: T): void {\n");
    for i in 0..65 {
        fan.push_str(&format!("send(box<[{i}, number]>([{i}, 1]));\n"));
    }
    fan.push_str("send(box(x)); }");
    check_boxed_send(&fan, "fan");
}

fn check_boxed_send(functions: &str, call: &str) {
    let source = format!(
        r#"
        function box<T>(x: T): {{ v: T }} {{ return {{ v: x }}; }}
        function send<T>(x: T): void {{
            const values: T[] = [x];
            const v: any = values[0];
            spawn(async () => {{ const kind = typeof v; }});
        }}
        {functions}
        async function main() {{
            let n = 0;
            const jobs: (() => Promise<void>)[] = [async (): Promise<void> => {{ n++; }}];
            {call}(ARG);
            await jobs[0]();
            console.log(n);
        }}
    "#
    );
    ok_src(&source.replace("ARG", "1"));
    let errors = err_src(&source.replace("ARG", "jobs[0]"));
    assert!(errors.contains("modifies captured `n`"), "{errors}");

    // The same path with an ordinary function sent on a channel (#8045).
    let channel = format!(
        r#"
        import {{ channel }} from "velt/sync";
        function box<T>(x: T): {{ v: T }} {{ return {{ v: x }}; }}
        function send<T>(x: T): void {{ channel<T>(1).trySend(x); }}
        {functions}
        async function main() {{
            let n = 0;
            const bump: () => void = () => {{ n += 1; }};
            bump();
            {call}(ARG);
            n++;
            console.log(n);
        }}
    "#
    );
    ok_src(&channel.replace("ARG", "1"));
    let errors = err_src(&channel.replace("ARG", "bump"));
    assert!(
        errors.contains("`n`") && errors.contains("sent on a channel"),
        "{errors}"
    );
}

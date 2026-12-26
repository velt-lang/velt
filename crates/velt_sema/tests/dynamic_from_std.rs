//! What std's generic code gives the program as an `any` (`ownership/local_async/from_std.rs`): a
//! function that changes what it captured is refused where it reaches a spawned job that way. One
//! that was thrown or rejected with is left to the run time, which reports it where it crosses
//! (`Program::closure_changes`, tests/golden/lang/thrown_plain_closure_panics.velt).

mod common;

use common::programs::load_src;

fn load(body: &str) -> common::programs::Loaded {
    load_src(&format!(
        "import {{ installOnWorkers }} from \"velt/task\";
        const workers = installOnWorkers({{ n: 1 }});
        function run(job: () => Promise<number>): Promise<number> {{ return workers.spawnOn(0, (x) => job()); }}
        class Tool {{ n = 0; }}
        function boom(t: Tool): void {{
          const f: any = (e: number): number => {{ t.n += e; return t.n; }};
          if (t.n >= 0) throw f;
        }}
        const h: any = (s: string): string => s;
        async function fails(t: Tool): Promise<number> {{ await null; boom(t); return 1; }}
        async function no(k: number): Promise<number> {{
          await null;
          if (k > 0) throw new RangeError(\"r\");
          return h(\"ab\").length;
        }}
        async function main(): Promise<void> {{ const t = new Tool(); {body} console.log(t.n); }}
        await main();"
    ))
}

fn errors(body: &str) -> String {
    let l = load(body);
    let (_, d) = l.check();
    l.render(&d)
}

/// The programs of `bodies` that `wrong` says no to, with what the check says.
fn those(bodies: &[&str], wrong: impl Fn(&str) -> bool) -> Vec<String> {
    let all = bodies.iter().map(|b| (b, errors(b)));
    all.filter(|(_, e)| wrong(e))
        .map(|(b, e)| format!("{b}\n{e}"))
        .collect()
}

#[test]
fn a_function_std_hands_on_stays_on_its_task() {
    let missed = those(
        &[
        "const f: any = (e: number): number => { t.n += e; return t.n; }; let got: any = null; await Promise.resolve(f).then((v) => { got = v; }); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; let got: any = null; await new Promise<any>((ok) => ok(f)).then((v) => { got = v; }); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; const got: any = await new Promise<any>((ok) => ok(f)); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; const p = new Promise<any>((ok) => ok(f)); await run(async () => ((await p) as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; const got: any = [f].reduce((a, v) => v); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; const got: any = await Promise.resolve(1).then((x): any => f); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; const rs = await Promise.allSettled([new Promise<any>((ok) => ok(f))]); await run(async () => { const r = rs[0]; return r.status === \"fulfilled\" ? r.value(5) : 0; });",
            "const f: any = (e: number): number => { t.n += e; return t.n; }; const m: Record<string, any> = { a: f }; const v = Object.entries(m); await run(async () => { v.forEach(([k, x]) => x(5)); return 1; });",
            "const f: any = (e: number): number => { t.n += e; return t.n; }; const m: Record<string, any> = { a: f }; await run(async () => { Object.entries(m).forEach((p) => p[1](5)); return 1; });",
            "const f: any = (e: number): number => { t.n += e; return t.n; }; const xs: any[] = [{ a: f }]; const v = xs.filter((x: any) => x !== null).map((x: any) => x.a); await run(async () => v[0](5));",
        ],
        |e| !e.contains("this closure modifies captured `t`"),
    );
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn a_function_thrown_is_left_to_the_run_time() {
    for body in [
        "let got: any = null; await fails(t).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; const k = (e: any): number => { got = e; return 0; }; await fails(t).catch(k); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; await fails(t).then((x) => x, (e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; await fails(t).then((x) => x + 1).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; await fails(t).finally(() => {}).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; await Promise.race([fails(t)]).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "let got: any = null; await Promise.all([fails(t)]).catch((e) => { got = e; return [0]; }); const c = got; await run(async () => (c as any)(5));",
        "const got: any = await fails(t).then((x): any => x, (e): any => e); const c = got; await run(async () => (c as any)(5));",
        "const all = Promise.allSettled([fails(t)]); await run(async () => { const r = (await all)[0]; return r.status === \"rejected\" ? (r.reason as any)(5) : 0; });",
        "const rs = await Promise.allSettled([fails(t)]); await run(async () => { const r = rs[0]; return r.status === \"rejected\" ? (r.reason as any)(5) : 0; });",
        "const r = (await Promise.allSettled([fails(t)]))[0]; const o = { r }; await run(async () => { const q = o.r; return q.status === \"rejected\" ? (q.reason as any)(5) : 0; });",
        "const all = Promise.allSettled([fails(t)]).then((x) => x[0]); await run(async () => { const r = await all; return r.status === \"rejected\" ? (r.reason as any)(5) : 0; });",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; let got: any = null; const p: Promise<number> = Promise.reject(f); await p.catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; let got: any = null; await new Promise<number>((_, no) => no(f)).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as any)(5));",
        "const f: any = (e: number): number => { t.n += e; return t.n; }; let got: any = null; try { await new Promise<number>((_, no) => no(f)); } catch (e) { got = e; } const c = got; await run(async () => (c as any)(5));",
    ] {
        let l = load(body);
        let (p, d) = l.check();
        let p = p.unwrap_or_else(|| panic!("{body}\n{}", l.render(&d)));
        // Reported wherever it crosses, by the variable it changes.
        let mut all = p.closure_changes.values();
        assert!(
            all.any(|(alone, changes)| *alone && changes.iter().any(|(name, _)| name == "t")),
            "{body}"
        );
    }
}

#[test]
fn what_else_std_hands_on_may_leave() {
    let refused = those(
        &[
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); let got: any = null; await no(1).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as Error).message.length);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); let got = \"\"; await no(1).catch((e) => { got = (e as Error).message; return 0; }); const c = got; await run(async () => c.length);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const rs = await Promise.allSettled([no(0), no(1)]); await run(async () => { const r = rs[1]; return r.status === \"rejected\" ? (r.reason as Error).message.length : r.value; });",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); let got = 0; await no(0).then((v) => { got = v; }); const c = got; await run(async () => c);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const p = new Promise<number>((ok) => ok(4)); await run(async () => await p);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const o: any = JSON.parse(\"[1]\"); await run(async () => o[0]);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const o = await Promise.resolve(\"[7]\").then((s) => JSON.parse(s)); await run(async () => (o as any)[0]);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const xs: any[] = [1, 2]; const c = xs.reduce((a, v) => a + v, 0); await run(async () => c);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m: Record<string, any> = { a: 1 }; const es = Object.entries(m); await run(async () => es[0][0].length);",
        "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const xs: any[] = [1, 2]; const ys = xs.slice(); await run(async () => ys[0]);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m: Record<string, any> = { a: 1 }; const v = Object.entries(m); await run(async () => v.map(([k, x]) => k + String(x)).length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m: Record<string, any> = { a: 1 }; const v = Object.entries(m); await run(async () => v.map((p) => p[0]).length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m: Record<string, any> = { a: 1 }; await run(async () => Object.entries(m).map(([k, x]) => k + String(x)).length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m: Record<string, any> = { a: 1 }; await run(async () => { let s = 0; for (const [k, x] of Object.entries(m)) s += k.length; return s; });",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const xs: any[] = [{ a: 1 }]; const v = xs.map((x: any) => x); await run(async () => v.length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); let got: any = null; try { await no(1); } catch (e) { got = e; } const c = got; await run(async () => (c as Error).message.length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); let got: any = null; await new Promise<number>((_, r) => r(new Error(\"x\"))).catch((e) => { got = e; return 0; }); const c = got; await run(async () => (c as Error).message.length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const m = new Map<string, any>([[\"a\", 1]]); const v = m.get(\"a\"); await run(async () => v);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const xs: any[] = [{ a: 1 }]; const v = xs.map((x: any) => x.a) as number[]; await run(async () => v.length);",
            "const add: any = (e: number): number => { t.n += e; return t.n; }; add(1); const v = (await new Promise<any>((ok) => ok({ a: 1 }))) as { a: number }; await run(async () => v.a);",
        ],
        |e| e.contains("error"),
    );
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

#[test]
fn the_message_names_the_value_and_what_helps() {
    let e = errors(
        "let clicks = 0; const onClick: any = (): void => { clicks++; }; onClick();
        const v = await new Promise<any>((ok) => ok([1])); await run(async () => v.length);",
    );
    let note = "`v` (`any`) comes from std, and may hold any function the program made dynamic: if it holds no such function, give it a type that says what it holds";
    assert!(e.contains(note), "{e}");
    let e = errors(
        "let clicks = 0; const onClick: any = (): void => { clicks++; }; onClick();
        const xs: any[] = [{ a: 1 }];
        const v = xs.filter((x: any) => x.a > 0).map((x: any) => x.a); await run(async () => v.length);",
    );
    assert!(e.contains("`v` (`any[]`) comes from std"), "{e}");
}

//! What a local of a generic type takes to another thread (`ownership::local_async::hits`): what the program
//! calls its function with, nothing where nobody calls it, and its type as written, whose parameters match
//! anything, where the calls by name don't tell (`all_calls`): the function, or one that passes its own
//! type parameters on, is used as a value, or is a method of an object that is made an `any`.

mod common;

use common::programs::{err_src, ok_src};

/// A kept async closure reads `word`, which is assigned after: an error where a closure of its type may
/// run on another thread, as it reads a copy then.
fn program(declared: &str, run: &str) -> String {
    format!(
        "type Step = (n: number) => Promise<void>;
class Steps {{ all: Step[] = []; keep(step: Step): void {{ this.all.push(step); }} }}
{declared}
async function main() {{
  let word = 'pending';
  const steps = new Steps();
  steps.keep(async (n) => {{ await null; console.log(word, n); }});
  word = 'ready';
  {run}
  for (const step of steps.all) await step(3);
}}
main();
"
    )
}

const BODY: &str = "{ const h = { fn }; return spawn(async () => { await (h.fn as any)(1); }); }";

#[test]
fn a_call_the_program_may_make_keeps_the_closure_on_its_task() {
    let go = format!("function go<S, R>(fn: (s: S) => R): Promise<void> {BODY}");
    let mid = "function mid<S, R>(fn: (s: S) => R): Promise<void> { return go<S, R>(fn); }";
    let method = format!("class M {{ go<S, R>(fn: (s: S) => R): Promise<void> {BODY} }}");
    let of_class = format!(
        "class M<S, R> {{ go(fn: (s: S) => R): Promise<void> {BODY} }}
function mk<S, R>(): M<S, R> {{ return new M<S, R>(); }}"
    );
    let given = "steps.all[0]";
    for (declared, run) in [
        (
            go.clone(),
            format!("await go<number, Promise<void>>({given});"),
        ),
        (go.clone(), format!("const f: any = go; await f({given});")),
        (
            go.clone(),
            format!("const f: (s: Step) => Promise<void> = go; await f({given});"),
        ),
        (go.clone(), format!("await go<any, any>({given});")),
        (
            format!("{go} const table: any[] = [go];"),
            format!("await table[0]({given});"),
        ),
        (
            format!("{go} {mid}"),
            format!("await mid<number, Promise<void>>({given});"),
        ),
        (
            format!("{go} {mid}"),
            format!("const f: any = mid; await f({given});"),
        ),
        (method.clone(), format!("await new M().go({given});")),
        (
            method.clone(),
            format!("const m: any = new M(); await m.go({given});"),
        ),
        (
            format!("{method} class H {{ m = new M(); }}"),
            format!("const h: any = new H(); await h.m.go({given});"),
        ),
        (
            format!("{method} class N extends M {{ n = 1; }}"),
            format!("const m: any = new N(); await m.go({given});"),
        ),
        (
            of_class.clone(),
            format!("await mk<number, Promise<void>>().go({given});"),
        ),
        (
            of_class,
            format!("const k: any = mk; await k().go({given});"),
        ),
    ] {
        let e = err_src(&program(&declared, &run));
        assert!(
            e.contains("cannot assign to `word` after a stored closure captured it"),
            "{declared}\n{run}: {e}"
        );
    }
}

/// Nobody calls it, or only with what the closure is none of. What has a lock is no `any`, so nobody calls
/// its method through one.
#[test]
fn a_function_nobody_calls_takes_nothing_to_another_thread() {
    let class =
        "class Finish<S, R> { fn: (s: S) => R; constructor(fn: (s: S) => R) { this.fn = fn; } }";
    let body = "{ const h = new Finish<S, R>(fn); return spawn(async () => typeof h.fn); }";
    let go = format!("{class} export function go<S, R>(fn: (s: S) => R): Promise<string> {body}");
    let locked = format!("{class} class Db {{ private m = new Mutex<number>(1); go<S, R>(fn: (s: S) => R): Promise<string> {body} }}");
    for (declared, run) in [
        (go.as_str(), ""),
        (
            go.as_str(),
            "console.log(await go<number, number>((n) => n + 1));",
        ),
        (
            locked.as_str(),
            "const a: any = { n: 1 }; console.log(typeof new Db(), a.n);",
        ),
    ] {
        ok_src(&program(declared, run));
    }
}

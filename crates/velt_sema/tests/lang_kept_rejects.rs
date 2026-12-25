//! What a promise's `reject` hands to the task that awaits it is what the promise can be rejected
//! with: the check of what crosses to another thread judges `reject`, std's `(reason: E) => void`,
//! by what `E` is for that promise (`ownership/local_async/call_sites.rs`). One that nothing
//! rejects takes nothing along, whatever the program passes to its callbacks; one that is given a
//! closure lets it cross.

mod common;

use common::programs::{err_src, ok_src};

/// A program that passes an object with a closure that changes `inside` to a list of callbacks, and
/// awaits a promise that rejects with an `any` on another thread.
const PROGRAM: &str = r#"
type Load = { load: () => Promise<i64> };
const held: any = { load: async (): Promise<i64> => { if (Math.random() > 2.0) { throw new RangeError("late"); } return 5; } };
async function late(): Promise<i64> { const v = await (held as Load).load(); return v; }
class Panel { constructor(public undo: () => Promise<void>) {} }
function all<T>(v: T, fs: ((v: T) => void)[]): void { for (const f of fs) { f(v); } }
async function main() {
  let inside = 0;
  const up = async () => { await null; inside += 1; };
  const p: any = new Panel(up);
  BODY
  console.log(inside, await spawn(late(), { worker: 1 }));
}
"#;

const STOP: &str = r#"
class Stop extends Error { constructor(public undo: () => Promise<void>) { super("stop"); } }
"#;

#[test]
fn a_promise_nothing_rejects_takes_nothing_along() {
    for made in [
        "",
        "const { promise, resolve } = Promise.withResolvers<i64>(); resolve(1); console.log(await promise);",
        "const promise = new Promise<i64>((yes, _) => { yes(1); }); console.log(await promise);",
        r#"let no: (e: Error) => void = (_) => {}; const promise = new Promise<i64>((_, reject) => { no = reject; }); no(new Error("x")); try { console.log(await promise); } catch (_) { console.log("no"); }"#,
    ] {
        let body = format!("all(p, [(x: any) => {{ x; }}]); {made}");
        ok_src(&PROGRAM.replace("BODY", &body));
    }
}

#[test]
fn what_a_promise_is_rejected_with_crosses() {
    for given in [
        r#"let no: (e: Error) => void = (_) => {}; const promise = new Promise<i64>((_, reject) => { no = reject; }); no(new Stop(up)); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
        r#"let no: (e: Error) => void = (_) => {}; const promise = new Promise<i64>((_, reject) => { no = reject; }); const s: any = new Stop(up); no(s as Error); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
        r#"const nos: ((e: Error) => void)[] = []; const promise = new Promise<i64>((_, reject) => { nos.push(reject); }); all<Error>(new Stop(up), nos); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
        r#"const { promise, reject } = Promise.withResolvers<i64>(); reject(new Stop(up)); const t = spawn(async () => { try { console.log(await promise); } catch (e) { if (e instanceof Stop) { await e.undo(); } } }, { worker: 1 }); await t;"#,
        r#"const { promise, resolve } = Promise.withResolvers<Panel>(); const rs = [resolve]; all(new Panel(up), rs); const t = spawn(async () => { const q = await promise; await q.undo(); }, { worker: 1 }); await t;"#,
    ] {
        let mut src = PROGRAM.replace("BODY", given);
        // An error's class with a closure is one more way for each closure of its type.
        if given.contains("Stop") {
            src += STOP;
        }
        let err = err_src(&src);
        assert!(err.contains("must stay on the task"), "{given}: {err}");
    }
}

/// Of a promise that rejects with an `any`, the run time looks at the value where it crosses
/// (`Program::closure_changes`).
#[test]
fn what_is_rejected_with_as_an_any_is_left_to_the_run_time() {
    for given in [
        r#"const { promise, reject } = Promise.withResolvers<i64>(); reject(p); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
        r#"const { promise, reject } = Promise.withResolvers<i64>(); all(p, [reject]); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
        r#"let no: (e: any) => void = (_) => {}; const promise = new Promise<i64>((_, reject) => { no = reject; }); no(p); const t = spawn(async () => { try { console.log(await promise); } catch (e) { await (e as any).undo(); } }, { worker: 1 }); await t;"#,
    ] {
        let p = ok_src(&PROGRAM.replace("BODY", given));
        let mut all = p.closure_changes.values();
        assert!(
            all.any(|(alone, changes)| *alone && changes.iter().any(|(name, _)| name == "inside")),
            "{given}"
        );
    }
}

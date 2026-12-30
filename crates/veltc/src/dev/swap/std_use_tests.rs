//! A reload whose version no longer reaches the last `noteStdUse(name)` of the running one: the
//! counted seed hands the running version's notes to the next lowering (velt_vir
//! `lower/boxing/seed.rs`), so its `if (stdUsed(name) …)` blocks are still compiled, and the live
//! walk of a `velt dev` build walks them too (velt_sema `live_walk.rs` `Guarded`). A debug
//! compiler asserts that lowering builds nothing the live set lacks (`Cx::assert_live`). Each
//! name std guards with is dropped here but `foreignCalls`, which only an `@export` of a package
//! allowed native code notes.

use std::path::Path;

use crate::dev::edits::Snapshot;
use crate::dev::handover::reload::Reloaded;
use crate::driver::{self, BuildOptions, Session};

/// Build and load `before` as `velt dev` does, then reload `after`, cold and warm: neither fails.
fn reload_both(before: &str, after: &str) -> Vec<Reloaded> {
    let mut out = vec![];
    for warm in [false, true] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let main = dir.path().join("main.velt");
        write(&main, before);
        let opts = BuildOptions {
            input: main.clone(),
            ..BuildOptions::default()
        };
        let mut sess = Session::new();
        sess.keep_check = true;
        sess.counted_seed = Some(velt_vir::CountedSeed::default());
        let first = driver::compile_for_jit(&mut sess, &opts)
            .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()));
        let mut session =
            velt_codegen_cl::DevSession::new(&crate::dev::process_statics::symbol_table());
        session.load(&first).expect("load");
        let own = Snapshot::of_build(&sess, &opts.input);
        let mut carried = super::Carried {
            c: false,
            seed: sess.counted_seed.take(),
            params: sess.dev_params.clone(),
            own: Some(own.clone()),
            interfaces: None,
            retired: Default::default(),
            kept: sess.kept.take(),
            kept_own: Some(own),
            kept_files: Some(driver::copy_files(&sess.sm)),
            warm,
            warm_reloads: 0,
            kept_lowering: None,
            dev_program: None,
            ahead: Default::default(),
            library: None,
            lasting: driver::lasting::library(),
            refused: false,
            generators: vec![],
            c_libs: vec![],
            open_libs: None,
            c_inputs: vec![],
            known: true,
            unlike: false,
            handed: None,
            stale: Default::default(),
            stand_for: vec![],
            keeper: Default::default(),
            closures: Default::default(),
        };
        write(&main, after);
        let flags = super::Report {
            verbose: false,
            details: false,
            hands: false,
            behind: true,
        };
        let reloaded = super::reload_with(&mut session, &opts, flags, &mut carried, |_| Ok(()));
        assert!(
            !matches!(reloaded, Reloaded::Failed { .. }),
            "warm: {warm}: {reloaded:?}"
        );
        out.push(reloaded);
    }
    out
}

/// The VIR of `anyPrimitive` (std/lang/hooks/any_ops.velt) in the program `velt dev` builds of
/// `after` when the running version is `before`, or with no running version.
fn built_after(before: Option<&str>, after: &str) -> String {
    let mut seed = Some(velt_vir::CountedSeed::default());
    for src in before.into_iter().chain([after]) {
        let opts = BuildOptions {
            input: "main.velt".into(),
            root_source: Some(src.to_string()),
            ..BuildOptions::default()
        };
        let mut sess = Session::new();
        sess.counted_seed = seed.take();
        let p = driver::compile_for_jit(&mut sess, &opts)
            .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()));
        seed = sess.counted_seed.take();
        if std::ptr::eq(src, after) {
            return p.to_string();
        }
    }
    unreachable!("the loop builds `after`")
}

/// The function of the program `vir` whose mangled name ends in `name`, with its header.
fn function_of<'a>(vir: &'a str, name: &str) -> Option<&'a str> {
    let header = format!("{name}(");
    (vir.split("\nfn#")).find(|f| f.lines().next().is_some_and(|l| l.contains(&header)))
}

fn write(path: &Path, src: &str) {
    std::fs::write(path, src).expect("write the source");
}

/// The review's case: the only `new Date` goes, and `anyPrimitive` (any_ops.velt) still runs.
/// Lowering still has `stdUsed("Date")` from the seed, so it builds `Date`'s methods in the
/// block, which must be live.
#[test]
fn a_reload_that_removes_the_only_date_lowers_what_is_live() {
    let before = "const box: any[] = [];
function fill(): void {
  if (box.length == 0) box.push(new Date(1705311000000));
}
function show(): void {
  const x: any = box[0];
  console.log(String(x), x - 0, `${x}`);
}
async function main(): Promise<void> {
  fill();
  show();
}
";
    reload_both(before, &replaced(before, "new Date(1705311000000)", "7"));
}

/// Why the seeded notes stay noted rather than dropped: a `Date` the running version made is kept
/// in module state over a swap to a version that makes none, and an `any` holding it still
/// converts as a `Date` (`String(x)`, `x + 1`, as Node), through `anyPrimitive`'s test, which only
/// the seeded `stdUsed("Date")` keeps (with `Date`'s text, `timeText`). A version that never ran
/// with a `Date` has none of it.
#[test]
fn a_date_kept_over_a_swap_still_converts_as_a_date() {
    let before = "const T = 1705311000000;
const keep: Date[] = [];
function fill(): void {
  if (keep.length == 0) keep.push(new Date(T));
}
function show(): void {
  const x: any = keep[0];
  console.log(Date.parse(\"2024-01-15T09:30:00Z\"), String(x), x - 0, `${x}`, x + 1);
}
async function main(): Promise<void> {
  fill();
  show();
}
";
    let after = replaced(before, "keep.push(new Date(T))", "keep.length = 0");
    for reloaded in reload_both(before, &after) {
        assert!(matches!(reloaded, Reloaded::Swapped { .. }), "{reloaded:?}");
    }
    // `anyPrimitive` hands a `Date` to `dateToPrimitive`, which calls its methods (`valueOf`,
    // `toString`).
    let any_primitive = "N12anyPrimitive";
    let asks = |vir: &str| {
        let asker = function_of(vir, any_primitive).expect("anyPrimitive is built");
        asker.contains("N15dateToPrimitive(")
    };
    let swapped = built_after(Some(before), &after);
    assert!(asks(&swapped), "{:?}", function_of(&swapped, any_primitive));
    let date = function_of(&swapped, "N15dateToPrimitive").expect("dateToPrimitive is built");
    assert!(date.contains("P4dateN"), "{date}");
    let fresh = built_after(None, &after);
    assert!(!asks(&fresh), "{:?}", function_of(&fresh, any_primitive));
}

/// A timer, then none: the executor's park and run loops test `nodeTimers`.
#[test]
fn a_reload_that_drops_the_last_timer_lowers_what_is_live() {
    let before = "async function main(): Promise<void> {
  await new Promise((r) => setTimeout(r, 1));
  console.log(await Promise.resolve(1));
}
";
    reload_both(
        before,
        &replaced(
            before,
            "await new Promise((r) => setTimeout(r, 1));",
            "await Promise.resolve(0);",
        ),
    );
}

/// A `yieldNow()`, then none (`yields`).
#[test]
fn a_reload_that_drops_the_last_yield_lowers_what_is_live() {
    let before = "
async function main(): Promise<void> {
  await yieldNow();
  console.log(await Promise.resolve(1));
}
";
    reload_both(
        before,
        &replaced(before, "await yieldNow();", "await Promise.resolve(0);"),
    );
}

/// A class getter read through a typed proxy, then a field.
#[test]
fn a_reload_that_drops_the_last_proxy_getter_lowers_what_is_live() {
    let before = "class Box {
  v = 1;
  get twice(): number {
    return this.v * 2;
  }
}
async function main(): Promise<void> {
  const p = new Proxy(new Box(), {
    get(t: any, k: string | symbol, r: any) {
      return Reflect.get(t, k, r);
    },
  });
  console.log(p.v, p.twice);
}
";
    reload_both(before, &replaced(before, "p.v, p.twice", "p.v, p.v"));
}

/// A proxy of an array sorted through `any`, then not (`proxyArrayHoles`).
#[test]
fn a_reload_that_drops_the_last_proxy_sort_lowers_what_is_live() {
    let before = "async function main(): Promise<void> {
  const p: any = new Proxy([3, 1, 2] as any, {});
  p.sort((a: any, b: any) => a - b);
  console.log(p[0], p.length);
}
";
    reload_both(
        before,
        &replaced(before, "p.sort((a: any, b: any) => a - b);", "p.length;"),
    );
}

/// A bigint held as `any`, then a number, and a program without the class (`anyBigint`, which
/// lowering notes itself).
#[test]
fn a_reload_that_drops_the_last_bigint_lowers_what_is_live() {
    let before = "const box: any[] = [];
function show(): void {
  const x: any = box[0];
  const t: any = \"2\";
  console.log(x < t, x == t, x + x, x - x, Number(x));
}
async function main(): Promise<void> {
  if (box.length == 0) box.push(BigInt(3));
  show();
}
";
    let after = replaced(before, "BigInt(3)", "3");
    reload_both(before, &after);
    reload_both(&after, before);
}

/// `src` with `from` replaced, which it has.
fn replaced(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "{from}");
    src.replace(from, to)
}

/// `reactorTls` and `fetch-pool-reactor`: a `fetch` over TLS, then a plain TCP stream, which keeps
/// std/net/tcp_sched.velt's tests of both live.
#[test]
fn a_reload_that_drops_tls_and_the_fetch_pool_lowers_what_is_live() {
    let before = "import { connect } from \"velt/net\";
async function get(): Promise<void> {
  const r = await fetch(\"https://127.0.0.1:1/\");
  console.log(r.status);
}
async function main(): Promise<void> {
  if (Date.now() < 0) {
    await get();
    const c = await connect(\"127.0.0.1:1\");
    await c.write(\"x\");
  }
}
";
    let fetched = "const r = await fetch(\"https://127.0.0.1:1/\");\n  console.log(r.status);";
    reload_both(before, &replaced(before, fetched, "console.log(1);"));
}

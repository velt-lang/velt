//! Warm reloads of edits that change whether a function returns a promise unstarted.

use super::{Differential, Reload};

/// Whether a synchronous function returns a call's promise unstarted (velt_vir
/// `async_fn/lazy_return.rs`) is read where callers in other files were lowered: they start the
/// promise when they keep it. An edit that changes it lowers the program whole.
#[test]
fn an_edit_changing_whether_a_promise_is_returned_unstarted_lowers_whole() {
    let main = "import { get } from \"./util\";
function main() {
  get().then((n) => console.log(n));
  console.log(\"after get\");
}
";
    let util = "export async function load(): Promise<number> {
  console.log(\"load\");
  await Promise.resolve(0);
  return 1;
}
export function get(): Promise<number> { return load(); }
";
    let (from, to) = ("{ return load(); }", "{ const p = load(); return p; }");
    let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
        .expect("the program builds");
    let out = d.reload(&[("util.velt", &util.replacen(from, to, 1))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let whole = d.whole.clone().unwrap_or_default();
    assert!(
        whole.contains("returns a promise unstarted"),
        "lowered whole? {whole:?}"
    );
    assert!(matches!(d.reload(&[("util.velt", util)]), Reload::Warm));
}

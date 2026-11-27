//! What a program that runs nothing on the executor in Velt asks about a promise (lower/sched.rs
//! `sched_rt`, `sched_share`): no runtime has promises (velt_rt's went with #2196, velt_rt_wasm's
//! with its executor, #3905), so a peek is answered inline and a share and an identity are std's
//! off-task hub's (share_off.velt), on every target; the module links no such function.

use super::c_wasi::{check_for, lower_checked_for};
use crate::vir;

/// Promise-typed members held as `any` in a program with no async code: printed, copied and
/// compared, so their peek, share and identity glue is lowered.
const SRC: &str = include_str!("../../../../tests/golden/lang/any_promise_no_async.velt");

const ASKS: [&str; 3] = ["velt_rt_fut_peek", "velt_rt_fut_share", "velt_rt_fut_id"];

fn asks(target: &str) -> Vec<String> {
    let (p, sm) = check_for(SRC, target);
    let v: vir::Program = lower_checked_for(&p, &sm, target).unwrap_or_else(|e| panic!("{e}"));
    (v.externs.iter())
        .filter(|x| ASKS.contains(&x.symbol.as_str()))
        .map(|x| x.symbol.clone())
        .collect()
}

#[test]
fn no_target_asks_a_runtime_about_promises() {
    for target in [
        "wasm32-wasip1",
        "wasm32-unknown-unknown",
        "x86_64-unknown-linux-gnu",
    ] {
        assert_eq!(asks(target), Vec::<String>::new(), "{target}");
    }
}

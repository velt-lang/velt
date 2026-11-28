//! `tests/golden/m3/async_basic.velt`: embedded awaits, `sleep`, `Promise.all` over compiled
//! calls and over leaf futures, `spawn` + join, awaits in loops. It prints numbers through std's
//! hooks (#2197), so it is loaded from source with the real std (std_src.rs).

use super::{m3_golden, run_src};

#[test]
#[ignore = "#2921"]
fn async_basic_golden() {
    let out = run_src(&super::golden_src("m3", "async_basic"));
    assert_eq!(out.stdout, m3_golden("async_basic"));
    assert_eq!(out.code, 0);
}

/// An async function's loop with a view test (a cast of an `any[]` element to an object type, in
/// a program that has `Proxy`) bounded by a parameter: the loop's copy without the view side
/// (view_unswitch.rs) reads the parameter from the state, as the loop does, so the poll
/// function verifies (#4031; it was "local rounds may be used before it is assigned").
#[test]
fn a_versioned_async_loop_reads_its_parameter() {
    let v = super::lower_src(
        "const pp: any = new Proxy({ id: 7 }, {});
type Item = { id: number };
async function hammer(rounds: number): Promise<number> {
  const objs: any[] = [{ id: 1 }];
  let t = 0;
  for (let r = 0; r < rounds; r++) {
    t += (objs[0] as Item).id;
  }
  return t;
}
console.log(await hammer(3), pp.id);
",
    );
    let poll = v.funcs.iter().find(|f| f.symbol == "_V6hammer$poll");
    assert!(poll.is_some(), "no poll function in:\n{v}");
}

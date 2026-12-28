//! A check told to stop (velt_common `give_up`) at any of its places leaves what `velt dev` keeps as
//! it was: the save after it is checked from it and gives the cold program.

use velt_common::give_up::Token;

use super::super::warm_harness::Rng;
use super::differential::{Differential, Reload};
use crate::driver::{self, Session};

/// More points than any check has.
const ALL: usize = usize::MAX - 1;

const APP: &str = "class Tally {
  n: number = 0;
  add(k: number): number { this.n += k; return this.n; }
}
function score(xs: number[]): number {
  let s = 0;
  xs.forEach((x) => { s += x * 2; });
  return s;
}
function risky(n: number): number { if (n > 90) throw new RangeError(`n=${n}`); return n; }
function main() {
  const t = new Tally();
  t.add(score([1, 2, 3]));
  try { console.log(risky(t.n)); } catch (e) { console.log(`${e}`); }
}
";

#[test]
fn a_warm_check_stopped_anywhere_leaves_what_is_kept() {
    let start = || Differential::start(&[("main.velt", APP)]).expect("the program builds");
    let edit = |k: usize| APP.replace("x * 2", &format!("x * {k} + 1"));
    let all = start().stopped(&[("main.velt", &edit(3))], ALL);
    assert!(!all.stopped, "{all:?}");
    assert!(
        all.points > 20,
        "a warm check may stop nearly nowhere: {all:?}"
    );
    let mut d = start();
    let mut rng = Rng(0x51_7c_c1_b7_27_22_0a_95);
    // (A later reload has fewer: it knows what the scans found.)
    let places = (0..6).map(|_| rng.below(all.points / 2));
    for (k, at) in [all.points - 1, 0].into_iter().chain(places).enumerate() {
        let out = d.stopped(&[("main.velt", &edit(k + 4))], at);
        assert!(out.stopped, "at {at} of {}", all.points);
        // Another edit than the one that was stopped, now and then.
        if k % 3 == 1 {
            let now = APP.replace("this.n += k", &format!("this.n += k * {k}"));
            let out = d.reload(&[("main.velt", &now)]);
            assert!(matches!(out, Reload::Warm), "{out:?}");
        }
    }
    let out = d.reload(&[("main.velt", APP)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert!(d.spliced > 1, "none spliced: {:?}", d.whole);
}

/// The whole check is the program's alone: stopped anywhere, at its last round or in its lowering,
/// it gives nothing, and the next one is the same as ever.
#[test]
fn a_whole_check_stopped_anywhere_ends() {
    let d = Differential::start(&[("main.velt", APP)]).expect("the program builds");
    let build = |at: usize| {
        let mut sess = Session::new();
        let token = Token::after(at);
        sess.stop = Some(token.clone());
        let built = driver::compile_for_jit(&mut sess, &d.opts);
        (built, sess.is_stopped(), token.left())
    };
    let (built, stopped, left) = build(ALL);
    let first = built.expect("it builds").to_string();
    assert!(!stopped);
    let all = ALL - left;
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let places = (0..10).map(|_| rng.below(all));
    for at in [0, all - all / 50 - 1].into_iter().chain(places) {
        let (built, stopped, _) = build(at);
        assert!(built.is_err() && stopped, "at {at} of {all}");
    }
    assert_eq!(build(ALL).0.expect("it builds").to_string(), first);
}

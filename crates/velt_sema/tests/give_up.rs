//! A check that is told to stop (`velt_common::give_up`) leaves at one of its points and leaves
//! nothing behind: the next check of the same text finds what a first one finds.

mod common;

use common::programs::{load_src, Loaded};
use velt_common::give_up::{until, Token};
use velt_sema::ide::check_for_ide;

/// More points than any check has.
const ALL: usize = usize::MAX - 1;

const PROGRAM: &str = "class Tally {
  n: number = 0;
  add(k: number): number { this.n += k; return this.n; }
}
const doubled = <T>(xs: T[], f: (x: T) => number): number[] => xs.map((x) => f(x) * 2);
function risky(n: number): number { if (n > 90) throw new RangeError(`n=${n}`); return n; }
function main() {
  const t = new Tally();
  for (const n of doubled([1, 2, 3], (x) => x + 1)) t.add(n);
  try { console.log(risky(t.n)); } catch (e) { console.log(`${e}`); }
  const wrong: string = t.n;
}
";

/// What the checks of `l` say: `velt check`'s, or the editor's with where it knows a name.
fn whole(l: &Loaded) -> String {
    l.render(&l.check().1)
}

fn editor(l: &Loaded) -> String {
    let file = l.modules[l.root].file;
    let a = check_for_ide(&l.modules, l.root, None);
    let named = |at: &u32| a.def_at(file, *at).is_some();
    let names = (0..PROGRAM.len() as u32).filter(named).count();
    format!("{}{names} names", l.render(&a.diagnostics().to_vec()))
}

#[test]
fn a_check_stopped_at_any_point_leaves_the_next_as_it_was() {
    let l = load_src(PROGRAM);
    for check in [whole, editor] {
        let first = check(&l);
        assert!(first.contains("main.velt:11:"), "{first}");
        let token = Token::after(ALL);
        assert_eq!(until(&token, || check(&l)).as_ref(), Some(&first));
        let points = ALL - token.left();
        assert!(points > 100, "a check may stop nearly nowhere: {points}");
        // The first ones and the last ones, each, and some of all between: a check takes a while.
        let step = points / 24;
        let some = (0..points).filter(|at| *at < 4 || points - at <= 4 || at % step == 0);
        for at in some {
            let token = Token::after(at);
            assert_eq!(until(&token, || check(&l)), None, "at {at} of {points}");
            assert!(token.is_given_up());
            if at % 5 == 0 {
                assert_eq!(check(&l), first, "after a stop at {at} of {points}");
            }
        }
        assert_eq!(check(&l), first);
    }
}

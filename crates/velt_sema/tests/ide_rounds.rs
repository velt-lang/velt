//! How often the editor's check goes through a whole program: no more often than `velt check` does. In
//! a process of its own, since the rounds are counted for all checks of one.

mod common;

use common::programs::load_src;
use velt_sema::check_rounds;
use velt_sema::ide::check_for_ide;

/// Declarations in parts and names of themselves, with closures whose errors are inferred: where the
/// editor's check sees an error that isn't one, it goes through all it gives up for errors.
const PROGRAM: &str = "interface Box { w: number; }
interface Box { h: number; }
type Tree = { kids: Tree[]; box: Box };
interface Each { (t: Tree): number; }
const area: Each = (t) => { if (t.box.w < 0) throw new RangeError(\"w\"); return t.box.w * t.box.h; };
function sum(t: Tree, f: Each): number { let s = f(t); for (const k of t.kids) s += sum(k, f); return s; }
const { unit, more: [first] } = { unit: 2, more: [3] };
function main() {
  const box = { w: unit, h: first };
  try { console.log(sum({ box, kids: [{ box, kids: [] }] }, area)); } catch (e) { console.log(`${e}`); }
}
";

/// A pattern takes an `any` apart before the program is seen to hold a generator as one: a check starts
/// with what an `any` may hold, and has nothing to go back for.
const LATE_GENERATOR: &str = "function first(a: any): any { const [x] = a; return x; }
function* each() { yield 1; }
function main() {
  console.log(first([2]));
  const g: any = each();
  console.log(first(g));
}
";

#[test]
fn the_editor_goes_through_a_program_no_more_often_than_a_check() {
    for program in [PROGRAM, LATE_GENERATOR] {
        let l = load_src(program);
        let begun = check_rounds();
        let said = l.check().1;
        let check = check_rounds() - begun;
        assert!(said.is_empty(), "{}", l.render(&said));
        let editor = check_for_ide(&l.modules, l.root, None);
        let editor_rounds = check_rounds() - begun - check;
        let said = editor.diagnostics().to_vec();
        assert!(said.is_empty(), "{}", l.render(&said));
        assert!(check > 0 && editor_rounds > 0);
        assert!(
            editor_rounds <= check,
            "{editor_rounds} rounds, a check's {check}, of\n{program}"
        );
    }
}

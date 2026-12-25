//! A lowered program's lists hold no room beyond what is in them (`Function::trim`): a block's
//! statements start with room for four, and most blocks have one or two.

use super::std_src::check_src;
use crate::{lower_with, LowerOptions};

#[test]
fn a_lowered_function_keeps_no_spare_room() {
    let hir = check_src(
        "class Point { x: number = 1; y: number = 2; }
function sum(ps: Point[]): number {
  let n = 0;
  for (const p of ps) { n += p.x * p.y; }
  return n;
}
function main() { console.log(sum([new Point(), new Point()])); }
",
    );
    let program = lower_with(&hir, &LowerOptions::default());
    let (mut held, mut room) = (0, 0);
    for f in &program.funcs {
        for b in &f.blocks {
            held += b.stmts.len();
            room += b.stmts.capacity();
        }
        held += f.blocks.len() + f.locals.len();
        room += f.blocks.capacity() + f.locals.capacity();
    }
    // What is filled in after a function is built may leave a little.
    assert!(room * 100 <= held * 102, "room for {room}, {held} held");
}

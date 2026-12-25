//! An object read from a field into a `const` holds no count while nothing writes the field
//! (lower/lent_read.rs). A `new` of a class the cycle collector tracks may collect first and run
//! the `dispose` of any garbage, or of what the garbage holds, which may write it: it counts as
//! code that writes anything where that can be, and only there.

use super::{lower_src, user_fn};
use crate::vir::{BinOp, Program, Rvalue, Stmt};

/// `look` reads a field a dispose of the program writes, makes a `Plain` and reads the object
/// again; `field` is the second field of `Ring`, the class of the garbage.
fn program(field: &str) -> Program {
    lower_src(&format!(
        "class Part {{\n  text: string = \"part\";\n}}\n\n\
         class Holder {{\n  cur: Part = new Part();\n  old: Part | null = null;\n}}\n\n\
         class Plain {{\n  me: Plain | null = null;\n}}\n\n\
         const holder = new Holder();\n\n\
         class Writer {{\n  [Symbol.dispose]() {{\n    holder.cur = new Part();\n  }}\n}}\n\n\
         class Ring {{\n  me: Ring | null = null;\n  {field}\n}}\n\n\
         function replace(h: Holder) {{\n  h.old = h.cur;\n  h.cur = new Part();\n}}\n\n\
         function look(h: Holder): i64 {{\n  const p = h.cur;\n  const q = new Plain();\n  \
         q.me = q;\n  return p.text.length;\n}}\n\n\
         function main() {{\n  const r = new Ring();\n  r.me = r;\n  {{\n    \
         const w = new Writer();\n  }}\n  replace(holder);\n  console.log(look(holder));\n}}\n"
    ))
}

/// The additions in `look`: a share of an object is one.
fn additions(p: &Program) -> usize {
    let blocks = user_fn(p, "look").blocks.iter();
    let adds = |s: &&Stmt| matches!(s, Stmt::Assign(_, Rvalue::Binary(BinOp::Add, ..)));
    blocks.flat_map(|b| &b.stmts).filter(adds).count()
}

#[test]
fn a_new_that_may_run_a_dispose_leaves_what_was_read_a_share() {
    let without = additions(&program("n: i64 = 0;"));
    let own = "[Symbol.dispose]() {\n    holder.cur = new Part();\n  }";
    let held = "writer: Writer | null = null;";
    let closure = "run: (() => void) | null = null;";
    for field in [own, held, closure] {
        assert_eq!(additions(&program(field)), without + 1, "{field}");
    }
}

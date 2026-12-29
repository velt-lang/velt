//! Where definitions are (`Cx::extent`): what a kept function's lines are counted from.

use velt_sema::hir::{Def, DefId};

use crate::vir::Extent;
use crate::LowerOptions;

const SRC: &str = "export function plain(a: number): number {
  return a + 1;
}

/**
 * Says what it is.
 */
function documented(a: number): number {
  // A remark.
  const b = [a, 2][a]!;
  return b;
}

class Box {
  first = [1][0]!;
  constructor(public n: number) {
    this.n = n + 1;
  }
  twice(): number { return this.n * 2; }
}

function one(): number { return 1; } function two(): number { return 2; }

function main() {
  const add = (a: number) =>
    a + 1;
  console.log(plain(1), documented(1), new Box(1).twice(), one(), two(), add(1));
}
";

/// The line and column where a definition starts and its last line, of each of `of`.
fn extents(src: &str, of: &[&str]) -> Vec<(u32, u32, u32)> {
    let (p, sm) = crate::tests::std_src::check_src_map(src, None);
    let opts = LowerOptions {
        source_map: Some(&sm),
        ..Default::default()
    };
    let (.., cx) = crate::lower::lower_program_kept(&p, &opts, false, true);
    let cx = cx.expect("the last pass's context");
    let find = |end: &str| {
        let at = p.defs.iter().position(|d| match d {
            Def::Fn(f) => f.name == end || f.name.ends_with(&format!("::{end}")),
            Def::Adt(a) => a.name == end,
            _ => false,
        });
        DefId(at.unwrap_or_else(|| panic!("no `{end}`")) as u32)
    };
    (of.iter())
        .map(|n| {
            let Extent { start, last } = cx.extent(find(n)).expect("an extent");
            (start.line, start.col, last)
        })
        .collect()
}

#[test]
fn a_definition_is_from_its_first_word_to_its_last_part() {
    let of = [
        "plain",
        "documented",
        "Box",
        "Box.constructor",
        "Box.twice",
        "one",
        "two",
        "main::{closure#0}",
    ];
    let here = extents(SRC, &of);
    let expected = [
        (1, 1, 3),
        (8, 1, 12),
        (14, 7, 15),
        (16, 3, 18),
        (19, 3, 19),
        (22, 1, 22),
        (22, 38, 22),
        (25, 15, 26),
    ];
    let named: Vec<_> = of.iter().zip(&here).collect();
    let right: Vec<_> = of.iter().zip(&expected).collect();
    assert_eq!(named, right);
    // Lines above move all of it, and nothing else.
    let down: Vec<_> = (here.iter())
        .map(|&(l, c, last)| (l + 2, c, last + 2))
        .collect();
    assert_eq!(extents(&format!("// One.\n// Two.\n{SRC}"), &of), down);
}

/// Count duplicate bodies at the boundary between the last pass and
/// KeptLowering. By the time the optimizer runs, a copy here is gone.
#[test]
fn no_kept_body_copies_after_the_last_pass() {
    let (p, sm) = crate::tests::std_src::check_src_map(SRC, None);
    let opts = LowerOptions {
        source_map: Some(&sm),
        ..Default::default()
    };
    let (program, diags, _, cx) = crate::lower::lower_program_kept(&p, &opts, true, true);
    assert!(diags.is_empty(), "{diags:?}");
    let cx = cx.expect("the last pass's context");
    assert_eq!(program.funcs.len(), cx.funcs.len());
    let mut bodies = 0;
    let mut copies = 0;
    for (f, kept) in program.funcs.iter().zip(&cx.funcs) {
        let kept = kept.as_ref().expect("a lowered function");
        if f.blocks.iter().any(|b| !b.stmts.is_empty()) {
            bodies += 1;
            if kept.blocks.iter().any(|b| !b.stmts.is_empty()) {
                copies += 1;
            }
        }
    }
    assert!(bodies > 0);
    assert_eq!(copies, 0, "of {bodies} bodies");
    let (ordinary, _) = crate::lower_seeded(&p, &opts).expect("a seeded lowering");
    assert!(crate::vir::codec::encode(&ordinary) == crate::vir::codec::encode(&program));
    for kept in cx.funcs.iter().flatten() {
        assert!(kept.locals.is_empty() && kept.locs.is_empty());
    }
}

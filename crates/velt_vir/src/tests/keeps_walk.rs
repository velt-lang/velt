//! The memo rules of the dispose-hook keep walk (lower/type_kinds.rs `Keeps`): a `false` found
//! under a cycle is not final, and a query that finds `true` remembers no `false` it met on the
//! way. Functions `a` and `b` call each other with their parameter `p`, which `a` also passes to
//! a function value (a call the walk does not follow, so `a` may keep `p`): `b` may keep it
//! through `a`, whichever is asked first.

use velt_sema::hir::{self, DefId};

const SRC: &str = "class C {\n  n: number = 0;\n}\n\
function a(p: C, f: (c: C) => void, d: number): void {\n  if (d > 0) {\n    b(p, f, d - 1);\n  }\n  f(p);\n}\n\
function b(p: C, f: (c: C) => void, d: number): void {\n  if (d > 0) {\n    a(p, f, d - 1);\n  }\n  p.n += 1;\n}\n\
function main() {\n  const kept: C[] = [];\n  const c = new C();\n  a(c, (x) => {\n    kept.push(x);\n  }, 2);\n  \
b(c, (x) => {}, 1);\n  console.log(kept.length, c.n);\n}\n";

/// The root module's function named `name`.
fn user_fn(p: &hir::Program, name: &str) -> DefId {
    (0..p.defs.len())
        .map(|i| DefId(i as u32))
        .find(|&d| matches!(p.def(d), hir::Def::Fn(f) if f.name == name))
        .unwrap_or_else(|| panic!("no function `{name}`"))
}

#[test]
fn a_cycle_keeps_through_either_end() {
    let p = super::std_src::check_src(SRC);
    let (a, b) = (user_fn(&p, "a"), user_fn(&p, "b"));
    for (f, _) in [(a, 0), (b, 0)] {
        let hir::Def::Fn(fd) = p.def(f) else {
            unreachable!()
        };
        // Borrowed: an owned parameter would answer before the walk.
        assert_ne!(fd.params[0].mode, hir::PassMode::Owned, "{}", fd.name);
    }
    // `a` first: its walk meets `b`, which finds `a` being walked (a cycle) and nothing else.
    assert_eq!(
        crate::lower::keeps_queries(&p, &[(a, 0), (b, 0)]),
        [true, true]
    );
    assert_eq!(
        crate::lower::keeps_queries(&p, &[(b, 0), (a, 0)]),
        [true, true]
    );
}

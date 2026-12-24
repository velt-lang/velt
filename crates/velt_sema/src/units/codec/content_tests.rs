//! What a definition says is the same in every program that has it, whatever its numbers, and
//! another when the definition is (`content`).

use rustc_hash::FxHashMap;

use super::super::hir_tests::SRC;
use super::{Aside, Contents};
use crate::hir::{Def, DefId, PassMode, Program, TyId, TyKind};
use crate::script_locals::sema_tests::programs;

fn name(d: &Def) -> &str {
    match d {
        Def::Fn(f) => &f.name,
        Def::ExternFn(f) => &f.name,
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Global(g) => &g.name,
        Def::Interface(i) => &i.name,
        Def::Absent => "",
    }
}

/// A type by its structure, its definitions by name.
fn spell(p: &Program, t: TyId, depth: u32) -> String {
    let kind = p.types.kind(t);
    if depth > 6 {
        return String::new();
    }
    let parts: Vec<String> = (crate::types::children(kind).into_iter())
        .map(|t| spell(p, t, depth + 1))
        .collect();
    let of = match kind {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) => {
            name(&p.defs[d.0 as usize]).to_string()
        }
        k if parts.is_empty() => format!("{k:?}"),
        k => format!("{:?}", std::mem::discriminant(k)),
    };
    format!("{of}<{}>", parts.join(","))
}

/// The numbers put aside, as what they mean in `p`.
fn meant(p: &Program, aside: &[Aside]) -> Vec<String> {
    let of = |a: &Aside| match a {
        Aside::Def(d) => name(&p.defs[d.0 as usize]).to_string(),
        Aside::Ty(t) => spell(p, *t, 0),
        Aside::File(_) => "file".to_string(),
        Aside::Impl(i) => {
            let i = &p.impls[*i as usize];
            let of = name(&p.defs[i.iface.0 as usize]);
            format!("{of} of {}", spell(p, i.ty, 0))
        }
    };
    aside.iter().map(of).collect()
}

/// The definitions only one of `p` has under their name, by name.
fn named(p: &Program) -> FxHashMap<&str, DefId> {
    let mut out: FxHashMap<&str, Option<DefId>> = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        (out.entry(name(d)).and_modify(|d| *d = None)).or_insert(Some(DefId(i as u32)));
    }
    (out.into_iter())
        .filter_map(|(n, d)| Some((n, d?)))
        .collect()
}

/// Definitions that come before all others of the program.
const BEFORE: &str = "
class AaFirst { items: Map<string, number[]> = new Map(); one(): number { return this.items.size; } }
interface AaSecond { two(a: AaFirst, b: [string, bigint]): Set<string> }
";

/// Made of the program: its classes, each with its text.
const BY_CLASS: &str = "std/lang/hooks/any_text::anyText";

fn on_sema_stack(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(crate::SEMA_STACK_BYTES)
            .spawn_scoped(s, f)
            .expect("test thread")
            .join()
            .expect("compared")
    });
}

#[test]
fn a_definition_says_the_same_in_another_program() {
    let (a, b) = (
        programs::ok_src(SRC),
        programs::ok_src(&format!("{SRC}{BEFORE}")),
    );
    on_sema_stack(|| {
        let (mut ca, mut cb) = (Contents::default(), Contents::default());
        let there = named(&b);
        let mut files = FxHashMap::default();
        let (mut same, mut moved) = (0, 0);
        for (n, d) in named(&a) {
            let Some(e) = there.get(n) else { continue };
            let (x, y) = (&a.defs[d.0 as usize], &b.defs[e.0 as usize]);
            let (bytes, aside) = ca.of(x);
            let (other, theirs) = cb.of(y);
            if n == BY_CLASS {
                assert!(bytes != other, "`{n}` has an arm for each class");
                continue;
            }
            assert!(bytes == other, "`{n}` says something else:\n{x:?}\n{y:?}");
            moved += usize::from(aside != theirs);
            assert_eq!(meant(&a, aside), meant(&b, theirs), "`{n}`");
            for pair in aside.iter().zip(theirs) {
                if let (Aside::File(f), Aside::File(g)) = pair {
                    assert_eq!(files.entry(*f).or_insert(*g), g, "`{n}`");
                }
            }
            assert!(ca.of_signature(x).0 == cb.of_signature(y).0, "`{n}`");
            same += 1;
        }
        assert!(same > 1000, "std's prelude is compared: {same}");
        assert!(moved > 100, "the programs' numbers differ: {moved}");
    });
}

#[test]
fn a_changed_definition_says_something_else() {
    let p = programs::ok_src(SRC);
    let largest = |d: &&Def| name(d).rsplit("::").next() == Some("largest");
    let Some(Def::Fn(f)) = p.defs.iter().find(largest) else {
        panic!("the function `largest`")
    };
    let mut c = Contents::default();
    let mut said = |f: &crate::hir::FnDef| {
        let def = Def::Fn(f.clone());
        let whole = c.of(&def);
        let whole = (whole.0.to_vec(), meant(&p, whole.1));
        let signature = c.of_signature(&def);
        (whole, (signature.0.to_vec(), meant(&p, signature.1)))
    };
    let was = said(f);
    assert_eq!(was, said(f));
    let mut body = f.clone();
    body.body.block.stmts.pop();
    let now = said(&body);
    assert!(now.0 != was.0 && now.1 == was.1, "a body is no signature");
    let mut mode = f.clone();
    mode.params[0].mode = PassMode::Owned;
    let now = said(&mode);
    assert!(now.0 != was.0 && now.1 != was.1);
    let mut ty = f.clone();
    ty.params[0].ty = ty.params[1].ty;
    let now = said(&ty);
    assert!(now.0 != was.0 && now.1 != was.1);
}

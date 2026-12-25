//! A definition has one digest in every program that says the same of it, and another where one
//! says something else, in the definition or beside it.

use rustc_hash::FxHashMap;
use velt_common::FileId;

use super::{sets_of_defs, Digest, Digests};
use crate::hir::{self, Def, DefId, FnWrapped, FreshClosure, Program};
use crate::script_locals::sema_tests::programs;

const SRC: &str = "
class Point { constructor(public x: number, public y: number) {} sum(): number { return this.x + this.y; } }
interface Named { name: string }
type Tree = { value: number; kids: Tree[]; at: { x: number } };
function count(t: Tree): number { let n = 1; for (const k of t.kids) { n += count(k); } return n; }
const add = (a: number) => (b: number): number => a + b;
function text(n: Named): string { return n.name; }
console.log(new Point(1, 2).sum(), count({ value: 1, kids: [], at: { x: 1 } }), add(1)(2), text({ name: \"a\" }));
";

/// Moves every number of the program.
const BEFORE: &str = "
class AaFirst { items: Map<string, number[]> = new Map(); one(): number { return this.items.size; } }
interface AaSecond { two(a: AaFirst, b: [string, bigint]): Set<string> }
";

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

fn digests(p: &Program) -> Digests<'_> {
    // (A file has another number in each; that a path counts is `another_file_counts`.)
    Digests::new(p, |_: FileId| "file".into())
}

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

/// The definitions only one of `p` has under their name.
fn named(p: &Program) -> FxHashMap<&str, DefId> {
    let mut out: FxHashMap<&str, Option<DefId>> = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        (out.entry(name(d)).and_modify(|d| *d = None)).or_insert(Some(DefId(i as u32)));
    }
    (out.into_iter())
        .filter_map(|(n, d)| Some((n, d?)))
        .collect()
}

/// The sets of the program that have `d`.
fn sets(p: &Program, d: DefId) -> Vec<&'static str> {
    (sets_of_defs(p).into_iter())
        .filter(|(_, s)| s.contains(&d))
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn a_definition_has_one_digest_in_two_programs() {
    let (a, b) = (
        programs::ok_src(SRC),
        programs::ok_src(&format!("{SRC}{BEFORE}")),
    );
    on_sema_stack(|| {
        let (mut of_a, mut of_b) = (digests(&a), digests(&b));
        let there = named(&b);
        let (mut same, mut apart, mut other) = (0, 0, vec![]);
        for (n, d) in named(&a) {
            let Some(&e) = there.get(n) else { continue };
            let (x, y) = (of_a.of(d), of_b.of(e));
            // One program leaves functions unchecked that the other reaches: they say so.
            if sets(&a, d) != sets(&b, e) {
                assert!(x.is_none() || x != y, "`{n}` is in other sets");
                // (One left unchecked has no body yet.)
                if a.unchecked.contains(&d) == b.unchecked.contains(&e) {
                    assert_eq!(of_a.own(d), of_b.own(e), "`{n}` itself is the same");
                    apart += 1;
                }
                continue;
            }
            match x.is_some() && x == y {
                true => same += 1,
                false => other.push(n),
            }
        }
        assert!(same > 1000, "std's prelude is compared: {same}");
        assert!(
            apart > 0,
            "the programs say something else of some: {apart}"
        );
        // What the other program's classes and interfaces change: a dispatch over every class.
        assert!(other.len() < 40, "{} differ: {other:?}", other.len());
        let ours = |n: &&&str| !n.contains("std/") && n.contains("::");
        assert_eq!(
            other.iter().filter(ours).collect::<Vec<_>>(),
            Vec::<&&str>::new()
        );
    });
}

/// Every set, table and part beside a definition moves its digest.
#[test]
fn what_is_said_beside_a_definition_counts() {
    let p = programs::ok_src(SRC);
    on_sema_stack(|| {
        let find = |n: &str| {
            let at = p
                .defs
                .iter()
                .position(|d| name(d).rsplit("::").next() == Some(n));
            DefId(at.expect("the definition") as u32)
        };
        let (d, other) = (find("count"), find("text"));
        let Def::Fn(f) = p.def(d) else {
            panic!("`count` is a function")
        };
        let (ty, ret) = (f.params[0].ty, f.ret);
        let digest = |p: &Program| digests(p).of(d).expect("a digest");
        let was = digest(&p);
        assert_eq!(was, digest(&p));
        type Change = Box<dyn Fn(&mut Program)>;
        let sets: [fn(&mut Program) -> &mut std::collections::HashSet<DefId>; 11] = [
            |p| &mut p.assigned_objects,
            |p| &mut p.kept_closures,
            |p| &mut p.freezable,
            |p| &mut p.disposed_explicitly,
            |p| &mut p.changes_held,
            |p| &mut p.runs_code,
            |p| &mut p.code_written,
            |p| &mut p.weak_crossed,
            |p| &mut p.arg_free_generic_fns,
            |p| &mut p.lock_free_callbacks,
            |p| &mut p.unchecked,
        ];
        assert_eq!(sets.len(), sets_of_defs(&p).len());
        let mut changes: Vec<Change> = vec![];
        for set in sets {
            changes.push(Box::new(move |p| {
                let s = set(p);
                if !s.remove(&d) {
                    s.insert(d);
                }
            }));
        }
        let more: Vec<Change> = vec![
            Box::new(move |p| _ = p.upcasts.insert(d, vec![other])),
            Box::new(move |p| _ = p.dyn_bounds.insert(d, vec![(other, vec![ty])])),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::New(ty))),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::Several(ty))),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::New(ret))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Hidden(other))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Entry(other))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Fn(other, vec![ty]))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Fn(other, vec![ret]))),
            Box::new(move |p| {
                let u = hir::Decorator {
                    def: other,
                    args: vec![hir::ConstTree::Int(4)],
                    span: Default::default(),
                };
                p.decorators.insert(hir::DecoratorTarget::Def(d), vec![u]);
            }),
            Box::new(move |p| {
                let Def::Fn(f) = &mut p.defs[d.0 as usize] else {
                    return;
                };
                f.body.block.stmts.pop();
            }),
            Box::new(move |p| {
                let Def::Fn(f) = &mut p.defs[d.0 as usize] else {
                    return;
                };
                f.throws = Some(ty);
            }),
        ];
        changes.extend(more);
        let mut seen: Vec<Digest> = vec![was];
        for (i, change) in changes.iter().enumerate() {
            let mut q = p.clone();
            change(&mut q);
            let now = digest(&q);
            assert!(!seen.contains(&now), "change {i} gives a digest there was");
            seen.push(now);
        }
    });
}

/// A type that reaches itself has one digest wherever its reading starts.
#[test]
fn a_type_that_reaches_itself_has_a_digest() {
    let p = programs::ok_src(SRC);
    let all: Vec<hir::TyId> = (0..p.types.len() as u32).map(hir::TyId).collect();
    let forward: Vec<_> = {
        let mut of = digests(&p);
        all.iter().map(|&t| of.ty(t)).collect()
    };
    let mut of = digests(&p);
    let mut back: Vec<_> = all.iter().rev().map(|&t| of.ty(t)).collect();
    back.reverse();
    assert_eq!(forward, back);
    let own: std::collections::HashSet<_> = forward.iter().flatten().collect();
    assert!(
        own.len() * 100 > forward.len() * 95,
        "types have digests of their own"
    );
}

#[test]
fn another_file_counts() {
    let p = programs::ok_src(SRC);
    let at = p.defs.iter().position(|d| name(d).ends_with("count"));
    let d = DefId(at.expect("`count`") as u32);
    let in_file = |n: &'static str| Digests::new(&p, move |_: FileId| n.into()).of(d);
    assert!(in_file("a").is_some() && in_file("a") == in_file("a"));
    assert_ne!(in_file("a"), in_file("b"));
}

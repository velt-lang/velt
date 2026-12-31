//! A definition has one digest in every program that says the same of it, and another where one
//! says something else, in the definition or beside it.

use rustc_hash::FxHashMap;
use velt_common::{FileId, Room, SourceMap, Span};

use super::{sets_of_defs, Digest, Digests, Files, ModuleNames, Own};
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
    Digests::new(p, names(p), NoLines)
}

fn names(p: &Program) -> std::rc::Rc<ModuleNames> {
    // (All the C functions here are std's.)
    ModuleNames::of(p, |_| true).into()
}

/// (That lines count is `a_moved_definition_has_the_same_digest`.)
struct NoLines;

impl Files for NoLines {
    fn lines(&self, _: FileId) -> &[u32] {
        &[]
    }
    fn room(&self, _: FileId) -> Option<&Room> {
        None
    }
}

/// The lines of the program's own text; std's are left out.
struct Lines {
    of: FileId,
    starts: Vec<u32>,
    room: Room,
}

impl Files for Lines {
    fn lines(&self, file: FileId) -> &[u32] {
        if file == self.of {
            &self.starts
        } else {
            &[]
        }
    }
    fn room(&self, file: FileId) -> Option<&Room> {
        (file == self.of).then_some(&self.room)
    }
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
            let said = |o: Option<Own>| o.map(|o| o.digest);
            let (x, y) = (said(of_a.of(d)), said(of_b.of(e)));
            // One program leaves functions unchecked that the other reaches: they say so.
            if sets(&a, d) != sets(&b, e) {
                assert!(x.is_none() || x != y, "`{n}` is in other sets");
                // (One left unchecked has no body yet.)
                if a.unchecked.contains(&d) == b.unchecked.contains(&e) {
                    let (x, y) = (said(of_a.own(d)), said(of_b.own(e)));
                    assert_eq!(x, y, "`{n}` itself is the same");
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
            apart > 5,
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
        let (ty, ret, span) = (f.params[0].ty, f.ret, f.span);
        let digest = |p: &Program| digests(p).of(d).expect("a digest").digest;
        let was = digest(&p);
        assert_eq!(was, digest(&p));
        type Change = Box<dyn Fn(&mut Program)>;
        let sets: [fn(&mut Program) -> &mut super::DefSet; 13] = [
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
            |p| &mut p.ends_uncaught,
            |p| &mut p.viewless_callbacks,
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
            Box::new(move |p| _ = p.whole_copies.insert(d, (other, false, vec![]))),
            Box::new(move |p| _ = p.whole_copies.insert(d, (other, true, vec!["n".into()]))),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::New(ty))),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::Several(ty))),
            Box::new(move |p| _ = p.fresh_closures.insert(d, FreshClosure::New(ret))),
            Box::new(move |p| _ = p.closure_changes.insert(d, (false, vec![]))),
            Box::new(move |p| _ = p.closure_changes.insert(d, (true, vec![]))),
            Box::new(move |p| {
                _ = p
                    .closure_changes
                    .insert(d, (true, vec![("n".into(), span)]))
            }),
            Box::new(move |p| {
                _ = p
                    .closure_changes
                    .insert(d, (true, vec![("m".into(), span)]))
            }),
            Box::new(move |p| {
                let later = Span {
                    lo: span.lo + 1,
                    ..span
                };
                p.closure_changes
                    .insert(d, (true, vec![("n".into(), later)]));
            }),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Hidden(other))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Entry(other))),
            Box::new(move |p| _ = p.fn_wrappers.insert(d, FnWrapped::Method(hir::LocalId(0)))),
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
                let Some(Def::Fn(f)) = p.defs.get_mut(d.0 as usize) else {
                    return;
                };
                f.body.block.stmts.pop();
            }),
            Box::new(move |p| {
                let Some(Def::Fn(f)) = p.defs.get_mut(d.0 as usize) else {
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
    let own: rustc_hash::FxHashSet<_> = forward.iter().flatten().collect();
    assert!(
        own.len() * 100 > forward.len() * 95,
        "types have digests of their own"
    );
}

/// What `of` of the program `src`, by the last part of its name, says itself.
fn own_in(src: &str, of: &str) -> Own {
    let p = programs::ok_src(src);
    let at = (p.defs.iter()).position(|d| name(d).rsplit("::").next() == Some(of));
    let d = DefId(at.unwrap_or_else(|| panic!("no `{of}`")) as u32);
    let file = match p.def(d) {
        Def::Fn(f) => f.span.file,
        Def::Adt(a) => a.span.file,
        d => panic!("`{}` has no place", name(d)),
    };
    let lines = (src.match_indices('\n')).map(|(i, _)| i as u32 + 1);
    let files = Lines {
        of: file,
        starts: [0].into_iter().chain(lines).collect(),
        room: Room::default(),
    };
    let own = Digests::new(&p, names(&p), files).own(d);
    own.expect("a digest")
}

const MOVED: &str = "function far(a: number[], i: number): number {
  // a remark
  const x = a[i]!;
  return x + 1;
}
class Base { n: number = [1][0]!; }
class Sub extends Base {
  m: number = [2][0]!;
}
console.log(far([1], 0), new Sub().m);
";

/// Where a definition is in its file is beside its digest, not in it; what moves within it, or
/// changes the line or the column of a place of it, is another digest.
#[test]
fn a_moved_definition_has_the_same_digest() {
    for of in ["far", "Sub"] {
        let was = own_in(MOVED, of);
        for above in [
            "//\n",
            "// \u{e5}\n",
            "function near(): number { return 1; }\n",
        ] {
            let now = own_in(&format!("{above}{MOVED}"), of);
            assert_eq!(was.digest, now.digest, "`{of}` below {above:?}");
            let by = |o: Own| o.place.expect("a place").start.lo as usize;
            assert_eq!(
                by(was) + above.len(),
                by(now),
                "`{of}` {above:?} {was:?} {now:?}"
            );
        }
    }
    let was = own_in(MOVED, "far").digest;
    // The offsets of these are as they were.
    let same_length = [
        ("  // a remark\n  const", "  /* remark */  const"),
        ("a[i]!;\n  return", "a[i]!;  \nreturn"),
    ];
    for (a, b) in same_length {
        assert_eq!(a.len(), b.len());
        assert_ne!(was, own_in(&MOVED.replace(a, b), "far").digest, "{b:?}");
    }
    for (a, b) in [
        ("a remark", "remark"),
        ("x + 1", "x + 2"),
        ("function far", " function far"),
    ] {
        assert_ne!(was, own_in(&MOVED.replace(a, b), "far").digest, "{b:?}");
    }
}

/// Spare blanks move no line or column, but a place after them: they count.
#[test]
fn spare_blanks_in_a_definition_count() {
    let src = "function far(a: number): number { return a; }\nconsole.log(far(1));\n";
    let p = programs::ok_src(src);
    let at = p.defs.iter().position(|d| name(d).ends_with("far"));
    let d = DefId(at.expect("`far`") as u32);
    let Def::Fn(f) = p.def(d) else {
        panic!("`far` is a function")
    };
    let mut sm = SourceMap::new();
    let mut own = |at: u32| {
        let (text, room) =
            Room::open(&" ".repeat(200), &[velt_common::End::Firm(at, 0)], |_| 4).expect("room");
        let id = sm.add_with_room("a.velt", text, room);
        let files = Lines {
            of: f.span.file,
            starts: vec![0],
            room: sm.get(id).room().clone(),
        };
        let own = Digests::new(&p, names(&p), files).own(d);
        own.expect("a digest").digest
    };
    assert_ne!(own(f.span.lo + 10), own(f.span.lo + 11));
    // (After it: not its own.)
    let end = src.find('}').expect("its end") as u32 + 1;
    assert_eq!(own(end), own(end + 1));
}

/// Where a class starts matters only where it has code of its own, whose lines the constructor's
/// code says.
#[test]
fn a_class_without_code_has_no_place() {
    assert!(own_in(MOVED, "Sub").place.is_some());
    assert!(own_in(SRC.trim_start(), "Point").place.is_none());
    assert!(own_in(SRC.trim_start(), "count").place.is_some());
}

/// The type a spread takes its keys from counts by its name: not by its number, which another program
/// gives to another.
#[test]
fn a_spreads_sources_are_types() {
    const SRC: &str = "interface C { s: string; }
interface D { s: string; }
function copy(a: C): C { return { ...a, s: \"b\" }; }
function other(d: D): string { return d.s; }
console.log(copy({ s: \"a\" }).s, other({ s: \"c\" }));
";
    // `copy` where its literal takes its keys from `from`: the digest, and that type's number.
    let of = |more: &str, from: &str| {
        let mut p = programs::ok_src(&format!("{more}{SRC}"));
        let by_name = |n: &str| {
            let at = (p.defs.iter()).position(|d| name(d).rsplit("::").next() == Some(n));
            DefId(at.unwrap_or_else(|| panic!("no `{n}`")) as u32)
        };
        let (d, from) = (by_name("copy"), by_name(from));
        let Some(Def::Fn(f)) = p.defs.get_mut(d.0 as usize) else {
            panic!("`copy` is a function")
        };
        let mut plans = 0;
        crate::visit::exprs_mut(&mut f.body.block, &mut |e| {
            if let hir::ExprKind::AdtLit { spread, .. } = &mut e.kind {
                let plan = vec![crate::key_order::PLAN_SOURCE, from.0, 0, 0, 0];
                spread.get_or_insert_default().kept = hir::spread_lit::Plan(plan);
                plans += 1;
            }
        });
        assert_eq!(plans, 1);
        let mut digest = None;
        on_sema_stack(|| digest = digests(&p).own(d).map(|o| o.digest));
        (digest.expect("a digest"), from)
    };
    let more = "class More { a = 1; }\nfunction more() {}\n";
    let (was, now) = (of("", "C"), of(more, "C"));
    assert_ne!(
        was.1, now.1,
        "the program with more gives it another number"
    );
    assert_eq!(was.0, now.0);
    assert_ne!(was.0, of("", "D").0);
}

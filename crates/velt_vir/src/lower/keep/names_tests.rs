//! Names written in one program and read in another, whose numbers differ.

use std::path::Path;

use super::names::Names;
use crate::lower::record::{Said, Say};
use crate::lower::{lower_program_kept, Cx, LkMode, Work};
use crate::LowerOptions;
use velt_sema::hir::{DefId, TyId};

const PROGRAM: &str = "interface Named { name(): string; }
class Dog implements Named { name(): string { return \"dog\"; } }
class Puppy extends Dog { override name(): string { return \"puppy\"; } }
class Pair<A, B> { constructor(public a: A, public b: B) {} }
type Shape = { kind: \"circle\", r: number } | { kind: \"square\", side: number };
function area(s: Shape): number { return s.kind === \"circle\" ? s.r : s.side; }
async function later(n: number): Promise<number> { return n + 1; }
async function main() {
  const all: Named[] = [new Dog(), new Puppy()];
  for (const n of all) console.log(n.name());
  const p = new Pair<string, Map<string, i64[]>>(\"x\", new Map());
  p.b.set(\"k\", [1, 2]);
  const twice = (f: (n: number) => number, n: number) => f(f(n));
  console.log(p.a, p.b.size, twice((n) => n + p.b.size, 3), area({ kind: \"circle\", r: 2 }));
  console.log(await later(1));
  const any: any = { a: 1, d: new Dog() };
  console.log(any.a, any.d.name());
}
";

/// `test` on the context of `src`'s last pass, and its names.
fn with<T>(src: &str, test: impl FnOnce(&mut Cx, &mut Names) -> T) -> T {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let std = manifest.join("../../std").canonicalize().unwrap();
    let (mut sm, mut diags) = (velt_common::SourceMap::new(), vec![]);
    let opts = velt_loader::LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some(src.to_string()),
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags).unwrap();
    let check = velt_sema::CheckOptions::default();
    let (p, diags) = velt_sema::check_with(&loaded.modules, loaded.root, check);
    let p = p.unwrap_or_else(|| panic!("check:\n{diags:#?}"));
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        ..Default::default()
    };
    let (.., cx) = lower_program_kept(&p, &opts, false, true);
    let mut cx = cx.expect("the last pass's context");
    cx.works = Some(cx.work_map.iter().map(|(w, f)| (*f, w.clone())).collect());
    let mut names = Names::of(&cx);
    test(&mut cx, &mut names)
}

fn name(cx: &Cx, names: &Names, said: &Said) -> Option<Vec<u8>> {
    let mut out = vec![];
    names.write(cx, said, &mut out).map(|()| out)
}

/// The names of every type, definition, implementation and function of the program, and how many of
/// each kind have one, of how many.
fn all(cx: &Cx, names: &Names) -> (Vec<Vec<u8>>, [(usize, usize); 4]) {
    let between = crate::lower::record::between;
    let types = (0..cx.types.len() as u32).map(|t| Said::Ty(TyId(t)));
    let defs = (0..cx.hir.all_defs(between()).len() as u32).map(|d| Said::Def(DefId(d)));
    let imps = (0..cx.hir.all_impls(between()).len() as u32).map(Said::Imp);
    let mut works: Vec<_> = cx.work_map.values().map(|f| Said::Func(*f)).collect();
    works.sort_by_key(|f| format!("{f:?}"));
    let kinds: [Vec<Said>; 4] = [types.collect(), defs.collect(), imps.collect(), works];
    let mut written = vec![];
    let counts = kinds.map(|all| {
        let before = written.len();
        let named = all.iter().filter_map(|s| name(cx, names, s));
        written.extend(named);
        (written.len() - before, all.len())
    });
    (written, counts)
}

/// What one program writes, another that has the same and more before it reads as its own, and
/// writes the same. Nearly everything has a name.
#[test]
fn a_name_means_the_same_in_another_program() {
    let (written, counts) = with(PROGRAM, |cx, names| all(cx, names));
    eprintln!("types, definitions, implementations, functions with a name: {counts:?}");
    for (named, of) in counts {
        assert!(named > 0 && named * 10 > of * 9, "{counts:?}");
    }
    let first = "class First { constructor(public n: u16) {} }
function first(a: First, b: u16[]): u32 { return (a.n + b[0]) as u32; }
async function main() { console.log(first(new First(1), [2])); await main_(); }
";
    let renamed = PROGRAM.replace("async function main()", "async function main_()");
    let more = format!("{first}{renamed}");
    with(&more, |cx, names| {
        let mut lost = vec![];
        for w in &written {
            let mut from = &w[..];
            match names.read(cx, &mut from) {
                Some(said) => {
                    assert!(from.is_empty());
                    cx.works = Some(cx.work_map.iter().map(|(w, f)| (*f, w.clone())).collect());
                    assert_eq!(name(cx, names, &said).as_ref(), Some(w), "{said:?}");
                }
                None => lost.push(String::from_utf8_lossy(w).into_owned()),
            }
        }
        // What names `main` itself.
        assert!(lost.len() < 20, "{} lost: {lost:#?}", lost.len());
    });
}

/// Bytes cut anywhere or changed are another name or none, never a panic.
#[test]
fn damaged_names_are_no_names() {
    with(PROGRAM, |cx, names| {
        for w in all(cx, names).0.iter().step_by(37) {
            for cut in 0..w.len() {
                let mut from = &w[..cut];
                assert!(names.read(cx, &mut from).is_none(), "cut at {cut}");
            }
            // Not of functions: one that is read is made, whatever it is of.
            if matches!(w[0], 7 | 10 | 11 | 12) {
                continue;
            }
            for at in 0..w.len() {
                let mut other = w.clone();
                other[at] ^= 0x15;
                names.read(cx, &mut &other[..]);
            }
        }
    });
}

/// Reading the name of a function nobody asked for yet makes it, as asking for it does.
#[test]
fn a_function_is_made_when_its_name_is_read() {
    with(PROGRAM, |cx, names| {
        let array = cx.types.intern(velt_sema::hir::TyKind::Array(TyId(0)));
        let array = cx.types.intern(velt_sema::hir::TyKind::Array(array));
        let work = Work::Glue(crate::lower::Glue::Drop, array);
        assert!(!cx.work_map.contains_key(&work), "asked for already");
        let mut bytes = vec![7];
        names.write(cx, &work.say(), &mut bytes).unwrap();
        let Some(Said::Func(f)) = names.read(cx, &mut &bytes[..]) else {
            panic!("no function");
        };
        assert_eq!(cx.func_in_mode(work, LkMode::Plain), f);
    });
}

/// Read by its name, a glue that is built last waits there too: built with the others, it would
/// know of the functions so far alone.
#[test]
fn a_glue_that_is_built_last_is_read_as_one() {
    let written = with(PROGRAM, |cx, names| {
        let unit = cx.types.intern(velt_sema::hir::TyKind::Unit);
        let number = cx
            .types
            .intern(velt_sema::hir::TyKind::Float(velt_sema::hir::FloatTy::F64));
        let last = [
            cx.fn_table_of(crate::lower::Glue::FnTakesValue, unit),
            cx.late_glue(crate::lower::Glue::AnyNumbersKept, number),
        ];
        last.map(|f| name(cx, names, &Said::Func(f)).expect("a name"))
    });
    with(PROGRAM, |cx, names| {
        let (queue, late, tables) = (cx.queue.len(), cx.iface_glues.len(), cx.fn_tables.len());
        for w in &written {
            let said = names.read(cx, &mut &w[..]).expect("read");
            assert_eq!(name(cx, names, &said).as_ref(), Some(w));
        }
        assert_eq!(cx.queue.len(), queue);
        assert_eq!(
            (cx.iface_glues.len(), cx.fn_tables.len()),
            (late + 1, tables + 1)
        );
    });
}

/// A type is read where its name is one of the same kind, with as many type parameters.
#[test]
fn a_type_of_a_name_that_is_something_else_is_none() {
    let of = |decl: &str, made: &str| format!("{decl}\nconst d = {made};\nconsole.log(d.n);\n");
    let class = of("class Dog { n = 1; }", "new Dog()");
    let dog = |d: &velt_sema::hir::Def| match d {
        velt_sema::hir::Def::Adt(a) => a.name.ends_with("Dog"),
        _ => false,
    };
    let written = with(&class, |cx, names| {
        let defs = cx.hir.all_defs(crate::lower::record::between());
        let d = DefId(defs.iter().position(|d| dog(d)).unwrap() as u32);
        let t = cx.types.intern(velt_sema::hir::TyKind::Adt(d, vec![]));
        name(cx, names, &Said::Ty(t)).unwrap()
    });
    let read = |src: &str| {
        with(src, |cx, names| {
            let mut from = &written[..];
            names.read(cx, &mut from).is_some()
        })
    };
    assert!(read(&format!(
        "{class}class Cat {{ m = 2; }}\nconsole.log(new Cat().m);\n"
    )));
    assert!(!read(&of(
        "interface Dog { n: number; go(): number }",
        "({ n: 1, go() { return this.n; } } as Dog)"
    )));
    assert!(!read(&of(
        "class Dog<T> { n = 1; t: T | null = null; }",
        "new Dog<string>()"
    )));
}

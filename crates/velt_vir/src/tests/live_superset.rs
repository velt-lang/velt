//! The live set is a superset of the functions lowering builds (velt_sema
//! `body/lazy_std/live.rs`): each row is a program where lowering builds something no code names,
//! one row per rule of the live set, and lowering asserts it was live (`Cx::assert_live`) in a
//! compiler with assertions on, as this test's is. Each row fails if its rule is taken out.

use velt_sema::hir;

use super::{lower_ok, std_src};

/// Lower `src`, asserting that the check was on: an empty result would prove nothing.
fn lowers(src: &str) {
    let p = std_src::check_src(src);
    assert!(p.live.is_some(), "the live set was not worked out:\n{src}");
    lower_ok(&p);
}

/// Is a function named `name` in the program's live set?
fn is_live(p: &hir::Program, name: &str) -> bool {
    let live = p.live.as_ref().expect("the live set");
    (p.defs.iter().enumerate()).any(|(i, d)| {
        matches!(d, hir::Def::Fn(f) if f.name == name) && live.contains(&hir::DefId(i as u32))
    })
}

#[test]
fn an_any_converted_to_an_array_is_an_array_view() {
    let src = "function main() {\n  const a: any = [1, 2];\n  const xs = a as number[];\n  \
               xs.push(3);\n  console.log(xs.length);\n}\n";
    lowers(src);
    let p = std_src::check_src(src);
    assert!(is_live(&p, "std/lang/hooks/array_view::arrayViewNew"));
    assert!(is_live(&p, "std/lang/hooks/array_view::mirrorCut"));
}

/// `gate` kept lowering's helpers for function values closed here: this program has no `any`.
#[test]
fn a_function_value_that_throws_lowers() {
    lowers(
        "function f(): void throws string { }\n\
         function main() { const h = f; if (h == null) { return; } }\n",
    );
}

/// Lowering converts `get`'s result to the interface's in the adapter `make_dynamic_impls` makes
/// for the object in the `any`, which is the first mention of `Set`, after the bodies' check. So
/// the check runs again with `Set` live from the start (its constructor, live with the class).
#[test]
fn what_an_adapter_made_after_the_check_reaches_is_checked_in_time() {
    let src = "interface Src { get(): Set<string>; }\n\
               function main() {\n  const o = { get(): any { return \"a\"; } };\n  \
               const a: any = o;\n  const s = a as Src;\n  console.log(\"x\");\n}\n";
    lowers(src);
    let p = std_src::check_src(src);
    assert!(is_live(&p, "std/collections/set::Set.constructor"));
}

/// The same for a conversion to a record, whose hooks' module wasn't loaded.
#[test]
fn a_record_conversion_an_adapter_makes_demands_the_record_hooks() {
    let src = "interface Src { get(): Record<string, string>; }\n\
               function main() {\n  const r: Record<string, string> = { a: \"b\" };\n  \
               console.log(r[\"a\"]);\n  const o = { get(): any { return r; } };\n  \
               const a: any = o;\n  const s = a as Src;\n  console.log(s.get());\n}\n";
    lowers(src);
    let p = std_src::check_src(src);
    assert!(is_live(&p, "std/lang/hooks/any_record::anyToRecord"));
}

#[test]
fn the_text_of_an_any_may_be_an_error() {
    lowers("function main() {\n  const a: any = 1;\n  console.log(String(a));\n}\n");
}

/// `gate` left `uncaughtHeader` closed for this one: no `Error` in the program's types.
#[test]
fn a_thrown_unknown_may_be_an_error() {
    let src = "function main() {\n  const e: unknown = \"x\";\n  throw e;\n}\n";
    lowers(src);
    let p = std_src::check_src(src);
    assert!(is_live(&p, "std/lang/hooks/error::uncaughtHeader"));
    assert!(is_live(&p, "std/prelude/errors::Error.toString"));
}

#[test]
fn a_generator_behind_an_interface_is_a_generator() {
    lowers(
        "function* nums(): Iterator<i64> {\n  yield 1;\n}\n\
         function main() {\n  const g = nums();\n  console.log(g.next());\n}\n",
    );
}

#[test]
fn an_async_generator_behind_an_interface_is_an_async_generator() {
    lowers(
        "async function* nums(): AsyncIterator<i64> {\n  yield 1;\n}\n\
         async function main() {\n  const g = nums();\n  console.log(await g.next());\n}\n",
    );
}

/// Lowering calls `hostAwait`, gated on `HostSettled`, which no code names. Only the live set is
/// looked at: lowering a host function needs a host target (`veltc`'s `live_check` lowers one).
#[test]
fn an_async_host_function_is_awaited_through_a_host_settled() {
    let p = std_src::check_src(
        "declare host(\"env\") async function f(): Promise<i32>;\n\
         function main() {\n  spawn(f());\n}\n",
    );
    assert!(is_live(&p, "std/host/promise::hostAwait"));
}

/// `make_dynamic_impls` runs after the last `reach`: its functions are in the program's module,
/// and this row needs them walked.
#[test]
fn a_function_converted_through_any_is_live() {
    lowers(
        "interface Src {\n  get: () => string;\n}\n\
         function main() {\n  const s: any = Object.create(null);\n  \
         s.get = (): any => \"a\";\n  console.log((s as Src).get());\n}\n",
    );
}

#[test]
fn an_object_converted_to_an_interface_through_any_is_live() {
    lowers(
        "interface I {\n  n: number;\n  show(): string;\n}\n\
         function main() {\n  const o = { n: 1, show: () => \"s\" };\n  const a: any = o;\n  \
         console.log((a as I).show());\n}\n",
    );
}

/// The adapter of `Tree<number>` to `Tree<any>`, and what it calls (`T[].map`).
#[test]
fn an_adapter_to_any_arguments_is_live() {
    lowers(
        "interface Tree<T> {\n  value: T;\n  kids: Tree<T>[] | null;\n  label(): string;\n}\n\
         class N<T> implements Tree<T> {\n  value: T;\n  kids: Tree<T>[] | null = null;\n  \
         constructor(v: T) {\n    this.value = v;\n  }\n  label(): string {\n    return \"n\";\n  \
         }\n}\n\
         function main() {\n  const t = new N<number>(1);\n  const b: Tree<any> = t;\n  \
         console.log(b.value, b.label());\n}\n",
    );
}

/// `hooks::check_shapes` makes the adapter of a `toString` with another shape.
#[test]
fn the_adapter_of_a_to_string_is_live() {
    lowers(
        "class R {\n  toString(radix: i64 = 10): string {\n    return \"r\";\n  }\n}\n\
         function main() {\n  const a: any = new R();\n  console.log(`${a}`);\n}\n",
    );
}

/// `Ctx::upcast_tables` makes the setters after every check.
#[test]
fn the_forwarders_of_an_upcast_are_live() {
    lowers(
        "interface A {\n  x: number;\n  y: number;\n  f(): number;\n}\n\
         interface B {\n  x: number;\n  f(): number;\n}\n\
         class K implements A {\n  x = 1;\n  y = 2;\n  f() {\n    return this.x;\n  }\n}\n\
         function main() {\n  const a: A = new K();\n  const b: B = a;\n  b.x = 5;\n  \
         console.log(a.x, b.x, b.f());\n}\n",
    );
}

/// `queued` is read by no code a program reaches, and lowering runs its initializer.
#[test]
fn a_module_slot_is_live() {
    lowers(
        "import { expect } from \"velt/test\";\n\
         function main() {\n  expect(1).toEqual(1);\n}\n",
    );
}

/// No live code makes an `Error`, so the header of an uncaught one is a stub, and a type says all the
/// same that a call may throw: of one class, of a union, or unknown. Lowering asks nothing of the stub.
/// (A build has this where the executor is linked as an object: crates/veltc/tests/no_error_made.rs.)
#[test]
fn an_error_nothing_makes_needs_no_header() {
    let throws = |e: &str| {
        format!(
            "class A extends Error {{}}\nclass B extends Error {{}}\nfunction f(n: number): number throws {e} {{ \
             return n; }}\nfunction g(n: number): number {{ if (n > 5) {{ throw new A(\"a\"); }} return f(n); }}\n"
        )
    };
    let sync = "function main() { console.log(g(1)); }\n";
    let turns = "async function main(): Promise<void> { await sleep(1); console.log(g(1)); }\n";
    let task = "const t = spawn(async (): Promise<number> => g(1));\nconsole.log(await t);\n";
    for main in [sync, turns, task] {
        for e in ["Error", "A | B", "unknown"] {
            let mut p = std_src::check_src(&format!("{}{main}", throws(e)));
            let header = (p.defs.iter())
                .position(|d| matches!(d, hir::Def::Fn(f) if f.name == "std/lang/hooks/error::uncaughtHeader"))
                .expect("the header");
            p.unchecked.insert(hir::DefId(header as u32));
            lower_ok(&p);
        }
    }
}

/// The check catches what it is for: without one definition it stops, naming it.
#[test]
#[should_panic(expected = "built by lowering but not live")]
fn what_lowering_builds_that_is_not_live_is_an_ice() {
    let mut p = std_src::check_src(
        "function f(): i32 {\n  return 1;\n}\nfunction main() {\n  console.log(f());\n}\n",
    );
    let i = (p.defs.iter())
        .position(|d| matches!(d, hir::Def::Fn(f) if f.name == "f"))
        .expect("f");
    let live = p.live.as_mut().expect("the live set");
    assert!(live.remove(&hir::DefId(i as u32)));
    lower_ok(&p);
}

/// A package converts an `any` to a function type in code that nobody calls, before the program converts
/// one to the same type: it is the program's too.
#[test]
fn a_function_of_an_any_that_a_package_makes_too_is_the_program_s() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = here.join("src/tests/main.velt");
    let src = "import { Load } from \"./live_package\";\n\
               const m: any = new Map<string, Load>([[\"a\", new Load(\"b\")]]);\n\
               const f: any = (v: any, k: any) => { console.log(v.key, k); };\n\
               m.forEach(f);\n";
    let std = here.join("../../std");
    let opts = velt_loader::LoadOptions {
        std_root: Some(std),
        root_source: Some(src.to_string()),
        ..Default::default()
    };
    let (mut sm, mut diags) = (velt_common::SourceMap::new(), vec![]);
    let mut loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags).expect("loaded");
    assert!(diags.iter().all(|d| !d.is_error()), "{diags:#?}");
    for (i, m) in loaded.modules.iter_mut().enumerate() {
        if !m.is_std && i != loaded.root {
            m.package = Some("lib".into());
        }
    }
    let (program, diags) = velt_sema::check(&loaded.modules, loaded.root);
    let program = program.unwrap_or_else(|| panic!("{diags:#?}"));
    assert!(is_live(&program, "<any as (Load, string) => void>"));
    lower_ok(&program);
}

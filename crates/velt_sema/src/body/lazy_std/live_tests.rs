//! Each construct of `hook_demand::Construct` is found where live code has it. Once one integer
//! hook is live its std code brings the others, so what a program demands can't tell these apart
//! (#2312's review). The constructs of a program that demands one hook are those of the hook's
//! code too, so each row looks at what was found before the first hook was demanded.

use std::cell::{Cell, RefCell};

use velt_common::std_hooks::{Construct, ConstructSet};

use crate::script_locals::sema_tests::programs;
use crate::{CheckOptions, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

thread_local! {
    /// What the live set held when the last check on this thread asked for the demand set: its
    /// constructs and how many implementations it opened.
    pub(super) static PRESENT: Cell<(ConstructSet, usize)> = const { Cell::new((0, 0)) };
    /// The constructs found before the first hook was demanded in the last check on this thread.
    static BEFORE_HOOKS: Cell<ConstructSet> = const { Cell::new(0) };
    /// Have [`finish`] demand this std module, as no program does.
    static LATE_DEMAND: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// The names of the functions live when the last check asked for the demand set.
    static NAMES: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
    /// The `noteStdUse` names noted by then.
    static NOTED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// In [`finish`], what its tests ask of it.
pub(super) fn note_finish(cx: &mut crate::ctx::Ctx) {
    if let Some(path) = LATE_DEMAND.get() {
        cx.demand_std(path);
    }
}

/// Constructs `present` are about to demand their hooks.
pub(super) fn note_first_demand(present: ConstructSet) {
    BEFORE_HOOKS.set(present);
}

/// What the live set holds where a check asks for the demand set.
pub(super) fn note_demanded(cx: &crate::ctx::Ctx) {
    let live = &cx.lazy.live;
    PRESENT.set((live.present, live.impls.len()));
    NOTED.with_borrow_mut(|n| *n = live.std_noted.iter().cloned().collect());
    NAMES.with_borrow_mut(|names| {
        names.clear();
        names.extend(
            live.live
                .iter()
                .filter_map(|d| match &cx.info[d.0 as usize] {
                    crate::defs::DefInfo::Fn(f) => Some(f.name.clone()),
                    _ => None,
                }),
        );
    });
}

/// [`PRESENT`] after a check of `src`, on a thread with sema's stack.
fn live(src: &str) -> (ConstructSet, usize) {
    checked(src).0
}

/// [`PRESENT`] and [`NAMES`] after a check of `src`, on a thread with sema's stack.
fn checked(src: &str) -> ((ConstructSet, usize), Vec<String>) {
    after_check(src, || (PRESENT.get(), NAMES.with_borrow(Vec::clone)))
}

/// `read` of the thread that checked `src`, which has sema's stack.
fn after_check<T: Send>(src: &str, read: impl Fn() -> T + Send + Sync) -> T {
    after_check_with(src, CheckOptions::default(), read)
}

/// [`after_check`] of a check with `opts`.
fn after_check_with<T: Send>(
    src: &str,
    opts: CheckOptions,
    read: impl Fn() -> T + Send + Sync,
) -> T {
    let l = programs::load_src(src);
    let (modules, root) = (&l.modules, l.root);
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, || {
                let budget = SEMA_STACK_BUDGET;
                let (out, _) = crate::check_timed(modules, root, opts, &[], None, None, budget);
                let diags = out.1;
                assert!(
                    !diags.iter().any(|d| d.is_error()),
                    "{src}\n{}",
                    l.render(&diags)
                );
                read()
            });
        spawned.expect("sema thread").join().expect("sema thread")
    })
}

use Construct::{Dynamic, Format, IndexCheck, TextInt, TextUint};

#[test]
fn each_construct_is_found_where_live_code_has_it() {
    for (why, src, want) in [
        (
            "a template of a signed integer",
            "function main() { const n: i64 = 7; const s = `n=${n}`; if (s == \"\") { return; } }",
            &[TextInt][..],
        ),
        (
            "String() of an unsigned integer",
            "function main() { const n: u32 = 7; const s = String(n); if (s == \"\") { return; } }",
            &[TextUint],
        ),
        (
            "console.log of an integer",
            "function main() { const n: i32 = 7; console.log(n); }",
            &[Format],
        ),
        (
            "an array: the out-of-bounds message of an index",
            "function main() { const xs = [\"a\"]; const i: i64 = 0; const s = xs[i]; \
             if (s == \"b\") { return; } }",
            &[IndexCheck],
        ),
        (
            "a class converted to any: the format slot of its table",
            "class P { x = 1; }\nfunction main() { const a: any = new P(); if (a == 2) { return; } }",
            &[Format],
        ),
        (
            "a struct converted to any: the format slot of its table",
            "struct P { v: u32; }\nfunction main() { const p: P = { v: 1 }; const a: any = p; \
             if (a == 2) { return; } }",
            &[Format],
        ),
        (
            "a class converted to an interface: the format slot of its table",
            "interface I { f(): void; }\nclass P implements I { x = 1; f() { } }\n\
             function main() { const i: I = new P(); i.f(); }",
            &[Format],
        ),
        (
            "a class printed",
            "class P { x = 1; }\nfunction main() { console.log(new P()); }",
            &[Format],
        ),
        (
            "an any: its numeric keys",
            "function main() { const a: any = \"s\"; if (a == \"t\") { return; } }",
            &[Dynamic],
        ),
        (
            "an integer converted to any",
            "function main() { const n: i32 = 5; const a: any = n; if (a == \"t\") { return; } }",
            &[Format],
        ),
        (
            "text of a type parameter, whose instance may be an integer of either sign",
            "function t<T>(v: T): string { return `${v}`; }\n\
             function main() { const s = t(\"a\"); if (s == \"\") { return; } }",
            &[TextInt, TextUint, Format],
        ),
        (
            "text of a type parameter's member type: an operation on it, which only the \
             conversion marks (a `T` itself is also converted to an `any`, which formats)",
            "function t<T extends { x: i64 }>(v: T[\"x\"]): string { return `${v}`; }\n\
             function main() { const s = t<{ x: i64 }>(1); if (s == \"\") { return; } }",
            &[TextInt, TextUint, Format],
        ),
    ] {
        let present = after_check(src, || BEFORE_HOOKS.get());
        for c in want {
            assert!(
                present & c.bit() != 0,
                "{why}: no {}, found {present:#b} in\n{src}",
                c.name()
            );
        }
    }
}

/// One program with every construct user code can have (all but `CatchUnwind`, std's own) keeps
/// each of them: the newest, `Clock`, `Weak` and `Mutex`, beside the first.
#[test]
fn a_program_with_every_construct_keeps_them_all() {
    let src = "class K { x = 1; }\n\
               function main() { const k = new K(); const m = new WeakMap<K, number>(); \
               m.set(k, 1); const t = Date.now(); const q = performance.now(); const p = 2.5 ** q; const n: i64 = 7 ** 1; \
               const u: u32 = 7; const xs = [\"a\"]; const a: any = \"s\"; \
               const mu = new Mutex<i64>(1); const g = mu.with((v) => v + 1); \
               const c = \"é\".charCodeAt(0); const un: number | string = c > 0 ? 1 : \"a\"; const same = un == un; const ord = xs[0] < \"b\"; \
               console.log(`n=${n}`, String(u), xs[n - 7], m.has(k), p, t, a == \"t\", g, c, same, ord); }";
    let (present, _) = live(src);
    for c in [
        TextInt,
        TextUint,
        Format,
        IndexCheck,
        Dynamic,
        Construct::PowFloat,
        Construct::PowInt,
        Construct::Clock,
        Construct::Weak,
        Construct::Mutex,
        Construct::CharCode,
        Construct::DynamicNumber,
        Construct::DeepEq,
        Construct::StrOrder,
    ] {
        assert!(
            present & c.bit() != 0,
            "no {}, found {present:#b}",
            c.name()
        );
    }
    // A build that isn't for `velt dev` counts no `Mutex` (`CheckOptions::jit`).
    assert_eq!(present & Construct::MutexHeld.bit(), 0, "{present:#b}");
}

#[test]
fn a_program_with_no_integer_has_no_construct() {
    let (present, _) = live("function main() { console.log(\"hi\"); }");
    assert_eq!(present, 0);
}

/// A class's or struct's table is built only where something can format it (`velt_vir`
/// `Cx::format_demanded`), so the type alone demands nothing (#2513).
#[test]
fn a_class_or_struct_nothing_formats_has_no_construct() {
    for src in [
        "struct P { v: u32; }\n\
         function main() { const p: P = { v: 1 }; console.log(p.v > 0); }",
        "class P { v: u32 = 1; }\nfunction main() { const p = new P(); console.log(p.v > 0); }",
        "class P { v: u32 = 1; }\nclass Q extends P { w: i64 = 2; }\n\
         function main() { const p: P = new Q(); console.log(p.v > 0); }",
    ] {
        assert_eq!(live(src).0, 0, "{src}");
    }
}

/// The program's own code is live anyway, so a construct can't show this: the row asserts that
/// the implementation is opened.
#[test]
fn an_interface_called_on_a_type_parameter_opens_its_implementations() {
    let (_, impls) = live(
        "interface I { f(): string; }\n\
         extend string implements I { f(): string { return \"\"; } }\n\
         function u<T extends I>(v: T): string { return v.f(); }\n\
         function main() { console.log(u(\"a\")); }",
    );
    assert!(impls > 0);
}

/// What sema makes after the last `reach` is walked in time for what it demands to be checked:
/// before ownership, not only where `live_defs` adds what is made after it.
#[test]
fn what_sema_makes_after_the_bodies_are_checked_is_live_before_ownership() {
    let (_, names) = checked(
        "interface Src {\n  get: () => string;\n}\n\
         class R {\n  toString(radix: i64 = 10): string {\n    return \"r\";\n  }\n}\n\
         function main() {\n  const s: any = Object.create(null);\n  \
         s.get = (): any => \"a\";\n  console.log((s as Src).get(), `${new R()}`);\n}\n",
    );
    for name in ["<any as () => string>", "R.<toString>"] {
        assert!(names.iter().any(|n| n == name), "no {name}");
    }
}

/// The diagnostics of a check of `src`, on a thread with sema's stack.
fn check_diags(src: &str, set: impl Fn() + Send + Sync) -> Vec<String> {
    let l = programs::load_src(src);
    let (modules, root) = (&l.modules, l.root);
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(crate::SEMA_STACK_BUDGET)
            .spawn_scoped(s, || {
                set();
                let opts = CheckOptions::default();
                let budget = SEMA_STACK_BUDGET;
                let (out, _) = crate::check_timed(modules, root, opts, &[], None, None, budget);
                out.1.iter().map(|d| d.message.clone()).collect()
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// Lowering calls a root that mentions an `any` for an `any`. Printing an integer has an array
/// (a table of powers of ten), which must not open the `any` methods that take one, and with
/// them `Date` and the rest of what an `any` may hold.
#[test]
fn printing_an_integer_holds_no_any() {
    let (_, names) = checked("function main() {\n  const n: i64 = 7;\n  console.log(n);\n}\n");
    assert!(names.iter().any(|n| n.ends_with("::pushI64")), "{names:?}");
    for name in ["anyArr_push", "anyPrimitive", "Date.parse"] {
        assert!(!names.iter().any(|n| n.ends_with(name)), "{name} is live");
    }
}

/// `anyPrimitive` tests an `any` for a `Date` only behind `stdUsed("Date")`, which `Date`'s
/// constructor notes (#4204): a program that operates on objects held as `any` and makes no
/// `Date` has neither `Date`'s text nor its zone names live, and one that makes a `Date` walks the
/// test again once the constructor is live, with what it calls.
#[test]
fn the_date_test_of_any_primitive_is_live_with_a_date_only() {
    let no_date = "const o: any = { valueOf: () => 3 };\nconsole.log(o + 1, o.valueOf());\n";
    let (_, names) = checked(no_date);
    assert!(
        names.iter().any(|n| n.ends_with("::anyPrimitive")),
        "{names:?}"
    );
    for name in ["::timeText", "Date.toString", "::dateZoneName"] {
        assert!(!names.iter().any(|n| n.ends_with(name)), "{name} is live");
    }
    assert!(
        !names.iter().any(|n| n.starts_with("std/time/zone_name::")),
        "{names:?}"
    );
    let date = "const a: any = new Date(0);\nconsole.log(a + 1);\n";
    let (_, names) = checked(date);
    for name in ["::anyPrimitive", "::timeText", "::dateZoneName"] {
        assert!(
            names.iter().any(|n| n.ends_with(name)),
            "{name} is not live"
        );
    }
}

/// Calling toString on an ordinary array through any doesn't bring in Buffer's encoders.
#[test]
fn buffer_methods_wait_for_bytes_in_an_any() {
    for (expr, bytes) in [
        ("[104, 105]", false),
        ("Buffer.from(\"hi\")", true),
        ("[Buffer.from(\"hi\")]", true),
    ] {
        let (_, names) = checked(&format!(
            "const b: any = {expr};\nconsole.log(b.toString(\"hex\"));\n"
        ));
        assert_bytes_methods(&names, bytes, expr);
    }
}

fn assert_bytes_methods(names: &[String], bytes: bool, src: &str) {
    for name in [
        velt_common::std_hook!(any_bytes_to_string),
        velt_common::std_hook!(any_bytes_write),
        velt_common::std_hook!(any_bytes_equals),
    ] {
        assert_eq!(names.iter().any(|n| n == name), bytes, "{name}: {src}");
    }
}

#[test]
fn an_array_compared_with_an_any_has_its_methods_too() {
    for (expr, bytes) in [
        ("(a as number[]).length", false),
        ("(a as u8[]).length", true),
        ("(a as u8[][]).length", true),
        ("(a as string | u8[]) == null", true),
        ("first<number>(a)", false),
        ("first<u8>(a)", true),
    ] {
        let (_, names) = checked(&format!(
            "function first<T>(x: any): T {{ return (x as T[])[0]; }}\n\
             const a: any = [104, 105];\nconsole.log({expr}, a.toString());\n"
        ));
        assert_bytes_methods(&names, bytes, expr);
    }
}

/// The `any` operators call into any_bigint.velt only behind `stdUsed("anyBigint")`, which lowering
/// notes: it is live with velt/math's `BigInt`, whatever way one gets into an `any`, and not
/// without (#4233).
#[test]
fn the_bigint_side_of_the_any_operators_is_live_with_bigints_only() {
    let ops = "const t: any = \"2\";
        console.log(o < t, o == t, o + t, o - t, +o, Number(o), JSON.stringify(t));
";
    let big = [
        "::anyBigCompare",
        "::bigCompareText",
        "::anyBigLooseEq",
        "::anyBigAdd",
        "::anyBigNumber",
        "::anyNumberOfBig",
    ];
    let (_, names) = checked(&format!(
        "const o: any = {{ valueOf: () => 3 }};
{ops}"
    ));
    for name in big {
        assert!(!names.iter().any(|n| n.ends_with(name)), "{name} is live");
    }
    for o in [
        "const o: any = BigInt(3);",
        "const o: any = { valueOf: () => BigInt(3) };",
        "function box<T>(v: T): unknown {
  return v;
}
const o: any = box(BigInt(3));",
    ] {
        let (_, names) = checked(&format!(
            "{o}
{ops}"
        ));
        for name in big {
            let live = names.iter().any(|n| n.ends_with(name));
            assert!(live, "{name} is not live: {o}");
        }
    }
}

/// An error's `message`, read, is tested for a thrown value that is no `Error` only behind
/// `stdUsed("thrownValue") && e instanceof ThrownValue`: the class is live, with what its methods
/// call, in a program that may throw such a value.
#[test]
fn the_class_of_a_thrown_value_is_live_where_one_is_thrown_only() {
    let read = "try { throw new Error(\"x\"); } catch (e) { console.log((e as Error).message); }\n";
    let live = |src: &str| {
        let (_, names) = checked(src);
        names.iter().any(|n| n.ends_with("::ThrownValue.toString"))
    };
    assert!(!live(read));
    assert!(live(&format!("{read}const v: any = 1;\nthrow v;\n")));
}

#[test]
fn a_module_demanded_after_the_passes_is_an_internal_error() {
    let src = "function main() {\n  const n: i64 = 7;\n  console.log(`${n}`);\n}\n";
    let late = check_diags(src, || {
        LATE_DEMAND.set(Some("std/lang/hooks/no_such_module"));
    });
    assert!(
        late.iter()
            .any(|m| m.starts_with("ICE: std module `std/lang/hooks/no_such_module`")),
        "{late:?}"
    );
}

/// Each intrinsic that starts a transfer marks `Construct::Transfer` in the walk, so sema
/// demands std's transfer map wherever lowering starts one for it (velt_vir's `transfer_sites`
/// checks lowering's sites against the same list).
#[test]
fn each_intrinsic_that_starts_a_transfer_demands_the_transfer_map() {
    let ty = crate::types::Types::new();
    for &i in crate::transfer_starts::INTRINSICS {
        let call = crate::hir::Expr {
            kind: crate::hir::ExprKind::Call {
                callee: crate::hir::Callee::Intrinsic(i),
                args: vec![],
            },
            ty: ty.unit,
            span: velt_common::Span::default(),
        };
        let mut w = super::Walk::default();
        super::walk::walk_expr(&ty, &call, &mut w);
        assert!(
            w.constructs & Construct::Transfer.bit() != 0,
            "{i:?} starts a transfer but the walk does not mark `Construct::Transfer`"
        );
    }
}

/// `fnAddress(f)` makes `f` live but no function value: its type isn't one of the walk's, so
/// std's `Function` methods (and the arrays they take) stay unchecked in a program whose only
/// function values are the addresses std's hooks take (the cycle collector's `visit`).
#[test]
fn the_function_of_fn_address_is_live_without_its_type() {
    use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, TyKind};
    let mut ty = crate::types::Types::new();
    let f = ty.intern(TyKind::FnPtr {
        params: vec![ty.i64],
        ret: ty.unit,
        throws: ty.never,
        rest: false,
    });
    let expr = |kind, ty| Expr {
        kind,
        ty,
        span: velt_common::Span::default(),
    };
    let named = || expr(E::FnRef(DefId(7), vec![]), f);
    let call = expr(
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::FnAddress),
            args: vec![named()],
        },
        ty.u64,
    );
    let walk = |es: &[&Expr]| {
        let mut w = super::Walk::default();
        for e in es {
            crate::visit_ref::exprs_in(e, &mut |e| super::walk::walk_expr(&ty, e, &mut w));
        }
        (w.refs, w.types)
    };
    assert_eq!(walk(&[&call]), (vec![DefId(7)], vec![]));
    // Read as a value, before or after an address of it is taken, its type counts.
    assert_eq!(walk(&[&call, &named()]), (vec![DefId(7); 2], vec![f]));
    assert_eq!(walk(&[&named(), &call]), (vec![DefId(7); 2], vec![f]));
}

/// A conversion of an `any` in the program's own code, or an object put into one, may make a
/// view: sema demands std's table of views (`Construct::View`). A program that puts only
/// scalars into an `any` and converts it only to scalars makes none, and checks none of it.
#[test]
fn a_conversion_of_an_any_demands_the_table_of_views() {
    for src in [
        "type P = { x: number };\nfunction main() { const a: any = JSON.parse(\"{}\"); \
         const p = a as P; console.log(p.x); }",
        "function main() { const a: any = [\"a\"]; const xs = a as string[]; \
         console.log(xs.length); }",
        "class K { xs: string[] = []; }\nfunction main() { const a: any = new K(); \
         a.xs = [\"b\"]; console.log(a.xs); }",
    ] {
        let (present, _) = live(src);
        assert_ne!(present & Construct::View.bit(), 0, "{src}: {present:#b}");
    }
    for src in [
        "function main() { const a: any = 1; console.log(a == 2); }",
        "function main() { const a: any = 1; const n = a as number; const s = a as string; \
         console.log(n, s); }",
    ] {
        let (present, _) = live(src);
        assert_eq!(present & Construct::View.bit(), 0, "{src}: {present:#b}");
    }
}

/// `stdUsed("anyCollections")` is true where the program has a live `Set`, a `Map` whose keys are
/// not strings, or a subclass of either (std's comparison of their members through `any`), and
/// false otherwise: a program comparing other `any` values, string-keyed maps included.
#[test]
fn any_collections_is_noted_with_a_set_or_a_keyed_map_only() {
    let noted = |src: &str| {
        let names = after_check(src, || NOTED.with_borrow(Vec::clone));
        names.iter().any(|n| n == super::ANY_COLLECTIONS)
    };
    let cmp = "console.log(deepEqual(a, b));\n";
    for without in [
        "const a: any = { x: 1 };\nconst b: any = { x: 1 };\n",
        "const a: any = new Map<string, number>([[\"k\", 1]]);\nconst b: any = a;\n",
        "const a: any = [1, 2];\nconst b: any = new Map<string, string[]>();\n",
    ] {
        assert!(!noted(&format!("{without}{cmp}")), "noted: {without}");
    }
    for with in [
        "const a: any = new Set([1]);\nconst b: any = a;\n",
        "const a: any = new Map<number, string>();\nconst b: any = a;\n",
        "const a: any = { s: new Set<string>() };\nconst b: any = a;\n",
        "class S extends Map<string, number> {}\nconst a: any = new S();\nconst b: any = a;\n",
        "function box<K>(m: Map<K, number>): any {\n  return m;\n}\nconst a = box(new Map<number, number>());\nconst b: any = a;\n",
    ] {
        assert!(noted(&format!("{with}{cmp}")), "not noted: {with}");
    }
}

/// `Object.defineProperty` of a key a value held as `object` doesn't declare is std's
/// `addedDefine` (`body::expr::added_props`): the `any` slots read std's table of added
/// properties (`AddedProps`). The same call on a typed object assigns its field, and has none.
#[test]
fn a_property_added_through_object_demands_the_added_table() {
    let (present, _) = live(
        "function main() { const o = { y: 1 }; \
         Object.defineProperty(o as object, \"k\", { value: 2 }); console.log(\"done\"); }",
    );
    assert!(present & Construct::AddedProps.bit() != 0, "{present:#x}");
    let (present, _) = live(
        "function main() { const o = { y: 1 }; \
         Object.defineProperty(o, \"y\", { value: 2 }); console.log(\"done\"); }",
    );
    assert_eq!(present & Construct::AddedProps.bit(), 0, "{present:#x}");
}

/// `velt check` (`CheckOptions::check_only`, `lazy_std::lowers`): nothing lowers the program, so
/// what only lowering calls stays out of the live set: the hooks of standard output that
/// `console.log` lowers to and that every exit flushes, which a build has live. What the
/// program's code calls is live either way.
#[test]
fn a_check_nothing_lowers_leaves_lowerings_hooks_unchecked() {
    let src =
        "function greet(): string { return \"hi\"; }\nfunction main() { console.log(greet()); }";
    let names = |opts: CheckOptions| after_check_with(src, opts, || NAMES.with_borrow(Vec::clone));
    let build = names(CheckOptions::default());
    let check = names(CheckOptions {
        check_only: true,
        ..CheckOptions::default()
    });
    for hook in [
        "std/lang/hooks/stdout::writeStr",
        "std/lang/hooks/stdout::flushForExit",
    ] {
        assert!(
            build.iter().any(|n| n == hook),
            "{hook} not live in a build: {build:?}"
        );
        assert!(
            !check.iter().any(|n| n == hook),
            "{hook} live in a check: {check:?}"
        );
    }
    assert!(
        check.iter().any(|n| n == "greet"),
        "the program's own code: {check:?}"
    );
    assert!(
        check.len() < build.len(),
        "{} live in a check, {} in a build",
        check.len(),
        build.len()
    );
}

/// The cycle collector is lowering's alone: a check nothing lowers has none of it, where a build of
/// the same program has it live.
#[test]
fn a_check_nothing_lowers_has_no_cycle_collector() {
    let src = "class Node { next: Node | null = null; }\nfunction main() { console.log(new Node().next === null); }";
    let collector = |opts: CheckOptions| {
        let names = after_check_with(src, opts, || NAMES.with_borrow(Vec::clone));
        (names.into_iter())
            .filter(|n| n.starts_with("std/lang/hooks/cycles"))
            .collect::<Vec<_>>()
    };
    let build = collector(CheckOptions::default());
    assert!(!build.is_empty(), "the collector is not live in a build");
    let check = collector(CheckOptions {
        check_only: true,
        ..CheckOptions::default()
    });
    assert_eq!(check, Vec::<String>::new(), "live in a check");
}

/// The cycle collector (`Cycles`) is demanded where live code has a class whose objects may form a
/// cycle a collection can walk: a parent pointer, an array of its own objects, two classes that
/// hold each other, through a struct, a union, a type argument, a base class or an interface, a
/// callback where a closure captures what leads back, or a class with an `any` that one of its own
/// objects is put into. Object types as classes. A program whose classes hold one another in one direction, or hold only
/// callbacks that capture none of them and dynamic values that lead nowhere, never loads it.
#[test]
fn a_class_on_a_cycle_of_classes_demands_the_cycle_collector() {
    for with in [
        "class Node { next: Node | null = null; }\nfunction main() { console.log(new Node().next === null); }",
        "class Bag { items: Bag[] = []; }\nfunction main() { console.log(new Bag().items.length); }",
        "class A { b: B | null = null; }\nclass B { of: A[] = []; }\nfunction main() { console.log(new A().b === null, new B().of.length); }",
        "class Box<T> { v: T | null = null; }\nclass Own { me: Box<Own> = new Box(); }\nfunction main() { console.log(new Own().me.v === null); }",
        "struct Link { to: Node; }\nclass Node { links: Link[] = []; }\nfunction main() { console.log(new Node().links.length); }",
        "class Tree { kids: Map<string, Tree | string> = new Map(); }\nfunction main() { console.log(new Tree().kids.size); }",
        "class Shape { n = 1; }\nclass Group extends Shape { kids: Shape[] = []; }\nfunction main() { console.log(new Group().kids.length); }",
        "class Part { up: Part | null = null; }\nclass Leaf extends Part { n = 1; }\nfunction main() { console.log(new Leaf().n); }",
        "interface Sub { fire(): void; }\nclass Bus { subs: Sub[] = []; }\nclass Log implements Sub { bus = new Bus(); fire() {} }\nfunction main() { const l = new Log(); l.bus.subs.push(l); }",
        "type P = { a: number };\nclass Src { a = 1; b = 2; back: P | null = null; }\nfunction pass(v: any): any { return v; }\nfunction main() { const s = new Src(); const t = pass(s) as P; s.back = t; console.log(t.a); }",
        "class A { n = 1; }\nclass B extends A { v: any = null; }\nfunction main() { const b = new B(); b.v = b; console.log(1); }",
        "class A { v: any = null; }\nfunction main() { const a = new A(); a.v = a; console.log(1); }",
        "class A { b: B | null = null; }\nclass B { list: unknown[] = []; }\nfunction main() { const a = new A(); const b = new B(); a.b = b; b.list.push(a); console.log(1); }",
        "class Fail extends Error { why = 1; }\nfunction main() { try { const f = new Fail(\"x\"); f.cause = f; throw f; } catch (e) { console.log((e as any).message); } }",
        "class View { id = 1; read: () => number = () => 0;\n  wire(): void { this.read = () => this.id; } }\nfunction main() { const v = new View(); v.wire(); console.log(v.read()); }",
        "class Bus { on: ((n: number) => void)[] = []; }\nclass Part { bus = new Bus(); n = 0; }\nfunction main() { const p = new Part(); p.bus.on.push((n) => { p.n += n; }); for (const f of p.bus.on) f(2); console.log(p.n); }",
        // A closure with fewer parameters than the callback's type, and one through a second.
        "class Bus { on: ((n: number) => void)[] = []; n = 0; }\nfunction main() { const b = new Bus(); b.on.push(() => { b.n++; }); for (const f of b.on) f(2); console.log(b.n); }",
        "class View { read: () => number = () => 0; }\nfunction main() { const v = new View(); const n = (): number => v.read === null ? 1 : 2; const twice = (f: () => number) => () => f() * 2; v.read = twice(n); console.log(v.read()); }",
        // With a parameter that may be left out, and a rest parameter on either side.
        "class Bus { on: ((n: number) => void)[] = []; n = 0; }\nfunction main() { const b = new Bus(); b.on.push((n: number, by?: number) => { b.n += n + (by ?? 0); }); for (const f of b.on) f(2); console.log(b.n); }",
        "class Bus { on: ((n: number) => void)[] = []; n = 0; }\nfunction main() { const b = new Bus(); b.on.push((n: number, ...more: number[]) => { b.n += n + more.length; }); for (const f of b.on) f(2); console.log(b.n); }",
        "class Bus { on: ((...all: number[]) => void)[] = []; n = 0; }\nfunction main() { const b = new Bus(); b.on.push((n?: number, by?: number) => { b.n += (n ?? 0) + (by ?? 0); }); for (const f of b.on) f(2, 3); console.log(b.n); }",
        // As `null` or a function, in a union, and as a type argument.
        "class Bus { on: (() => void) | null = null; n = 0; }\nfunction main() { const b = new Bus(); b.on = () => { b.n++; }; b.on?.(); console.log(b.n); }",
        "class Bus { on: string | (() => void) = \"\"; n = 0; }\nfunction main() { const b = new Bus(); b.on = () => { b.n++; }; if (typeof b.on === \"function\") b.on(); console.log(b.n); }",
        "class Box<T> { v: T; constructor(v: T) { this.v = v; } }\nclass Bus { on: Box<() => void> | null = null; n = 0; }\nfunction main() { const b = new Bus(); b.on = new Box(() => { b.n++; }); b.on?.v(); console.log(b.n); }",
        // Through a generic function, bound, and through `any` as another function type.
        "class Bus { on: () => void = () => {}; n = 0; }\nfunction same<T>(v: T): T { return v; }\nfunction main() { const b = new Bus(); b.on = same(() => { b.n++; }); b.on(); console.log(b.n); }",
        "class Bus { on: () => void = () => {}; n = 0; }\nfunction main() { const b = new Bus(); const add = (): void => { b.n += 2; }; b.on = add.bind(null); b.on(); console.log(b.n); }",
        "class Bus { on: () => string = () => \"\"; n = 0; }\nfunction main() { const b = new Bus(); const add = (n: number, by: number): number => b.n + n + by; b.on = (add as any) as () => string; console.log(typeof b.on); }",
        "class Bus { on: any = null; n = 0; }\nfunction main() { const b = new Bus(); b.on = () => { b.n++; }; b.on(); console.log(b.n); }",
        // A generic function, and one that another function holds.
        "class Bus { same: (<T>(v: T) => T) | null = null; n = 0; }\nfunction main() { const b = new Bus(); b.same = <T>(v: T): T => { b.n++; return v; }; console.log(b.same(1)); }",
        "class Bus { on: (() => number) | null = null; n = 0; }\nfunction main() { const b = new Bus(); const same = <T>(v: T): T => (b.n > 0 ? v : v); b.on = () => same(1); console.log(b.on()); }",
        // Objects of object types and interfaces, without a class.
        "type Props = { n: number; cb?: () => number };\nfunction main() { const p: Props = { n: 1 }; p.cb = () => p.n; console.log(p.cb()); }",
        "interface Node { n: number; next?: Node; }\nfunction main() { const a: Node = { n: 1 }; a.next = a; console.log(a.n); }",
        "type Left = { right?: Right };\ntype Right = { left: Left };\nfunction main() { const a: Left = {}; a.right = { left: a }; console.log(a.right.left === a); }",
        "type Gen<T> = { v: T; get?: () => T };\nfunction make<T>(v: T): Gen<T> { const g: Gen<T> = { v }; g.get = () => g.v; return g; }\nfunction main() { console.log(make(1).get!()); }",
        "type Box<T> = { v: T };\nfunction main() { let out = 0; const b: Box<(() => void) | null> = { v: null }; b.v = () => { out += b.v === null ? 1 : 2; }; b.v(); console.log(out); }",
        "function main() { const o: { of: unknown } = { of: null }; o.of = o; console.log(o.of === null); }",
        // An array, a map or a set of functions that read it.
        "function main() { const fs: (() => number)[] = []; fs.push(() => fs.length); console.log(fs[0]()); }",
        "function main() { const m = new Map<string, () => number>(); m.set(\"a\", () => m.size); console.log(m.size); }",
        "function main() { const s = new Set<() => number>(); s.add(() => s.size); console.log(s.size); }",
        "type One = { n: number; cb?: () => number };\nfunction main() { const all: One[] = [{ n: 1 }]; all[0].cb = () => all.length; console.log(all[0].cb()); }",
        // A variable that closures share and that may come to hold one of them.
        "function main() { let f: (() => number) | null = null; f = () => (f == null ? 1 : 2); console.log(f()); }",
        "function main() { const even = (n: number): number => (n < 1 ? 0 : odd(n - 1)); const odd = (n: number): number => (n < 1 ? 1 : even(n - 1)); const run = () => even(3); console.log(run()); }",
        "function main() { let fs: (() => number)[] = []; fs = [() => fs.length]; console.log(fs[0]()); }",
        // What an `any` holds is a class whose type argument is one: a record is a `Map`.
        "function main() { const m: Record<string, unknown> = {}; m[\"self\"] = m; console.log(1); }",
        "interface Meta { name?: string; [key: string]: unknown; }\nfunction main() { const m: Meta = { name: \"m\" }; m[\"self\"] = m; console.log(m.name); }",
        "function main() { const m = new Map<string, unknown>(); m.set(\"self\", m); console.log(m.size); }",
        "function main() { const m: Record<string, unknown[]> = { all: [] }; m[\"all\"].push(m); console.log(1); }",
        "class Box<T> { v: T | null = null; }\nfunction main() { const b = new Box<{ of: unknown }>(); b.v = { of: b }; console.log(b.v === null); }",
    ] {
        let (present, _) = live(with);
        assert!(present & Construct::Cycles.bit() != 0, "{with}: {present:#x}");
    }
    for without in [
        "function fib(n: number): number { return n < 2 ? n : fib(n - 1) + fib(n - 2); }\nfunction main() { console.log(fib(20)); }",
        "class P { x: number = 1; name: string = \"p\"; tags: string[] = []; }\nfunction main() { const p = new P(); console.log(p.x, p.name, p.tags.length); }",
        "class View { onClick: () => void = () => {}; }\nfunction main() { new View().onClick(); }",
        "class Leaf { n = 1; }\nclass View { read: () => number = () => 0; }\nfunction main() { const l = new Leaf(); const v = new View(); v.read = () => l.n; console.log(v.read()); }",
        "class Leaf { n = 1; }\nclass View { same: (<T>(v: T) => T) | null = null; }\nfunction main() { const l = new Leaf(); const v = new View(); v.same = <T>(x: T): T => (l.n > 0 ? x : x); console.log(v.same(1)); }",
        // A callback captures what holds callbacks, of a type it is no value of.
        "class Leaf { n = 1; }\nclass View { read: () => number = () => 0; }\nclass Router { routes: ((path: string) => string)[] = []; }\nfunction main() { const l = new Leaf(); const v = new View(); v.read = () => l.n; const r = new Router(); r.routes.push((path) => `${path} ${v.read()}`); for (const f of r.routes) console.log(f(\"a\")); }",
        "class Leaf { n = 1; }\nclass Bag { items: Leaf[] = []; first: Leaf | null = null; }\nclass Room { bags: Map<string, Bag> = new Map(); }\nfunction main() { console.log(new Room().bags.size); }",
        "class Shape { n = 1; }\nclass Sq extends Shape { side = 2; }\nclass Page { all: Shape[] = [new Sq()]; }\nfunction main() { console.log(new Page().all.length); }",
        "interface Sub { fire(): void; }\nclass Bus { subs: Sub[] = []; }\nclass Log implements Sub { n = 1; fire() {} }\nfunction main() { const b = new Bus(); b.subs.push(new Log()); }",
        "class AppError extends Error { code = 1; }\nfunction main() { try { throw new AppError(\"x\"); } catch (e) { console.log((e as Error).message); } }",
        "struct Pt { x: f64; y: f64; }\nclass Path { pts: Pt[] = []; }\nfunction main() { console.log(new Path().pts.length); }",
        "class Cfg { v: any = 1; }\nfunction main() { console.log(new Cfg().v); }",
        "class Leaf { n = 1; }\nclass Cfg { v: any = null; }\nfunction main() { const c = new Cfg(); c.v = new Leaf(); console.log(c.v.n); }",
        "class Fail extends Error { why = 1; }\nfunction main() { try { throw new Fail(\"x\"); } catch (e) { console.log((e as any).message); } }",
        // No collection starts from an array alone, so the collector would not free it.
        "function main() { const a: unknown[] = []; a.push(a); console.log(a.length); }",
        // Options with a callback that captures none of them, and objects that hold one another in one direction.
        "type Opts = { n: number; map: (x: number) => number };\nfunction run(o: Opts): number { return o.map(o.n); }\nfunction main() { const k = 2; console.log(run({ n: 1, map: (x) => x + k })); }",
        "type Item = { n: number };\ntype Page = { items: Item[]; first?: Item };\nfunction main() { const p: Page = { items: [{ n: 1 }] }; p.first = p.items[0]; console.log(p.first?.n); }",
        "function main() { const m: Record<string, number> = { a: 1 }; const v: any = m; console.log(v.a); }",
        // Handlers that read nothing of the list they are in, and a map of them.
        "function main() { const k = 2; const fs: ((n: number) => number)[] = [(n) => n + k]; console.log(fs[0](1)); }",
        "function main() { const k = 2; const m = new Map<string, () => number>(); m.set(\"a\", () => k); console.log(m.size); }",
        // Variables that closures share and that hold no function, and a function in a constant whose
        // value is there before any closure.
        "function main() { let n = 0; let s = \"a\"; const up = () => { n++; s += \"b\"; return n + s.length; }; const get = () => n; console.log(up(), get()); }",
        "function main() { const k = 2; const add = (n: number) => n + k; const twice = (n: number) => add(add(n)); const run = () => twice(1); console.log(run()); }",
    ] {
        let (present, _) = live(without);
        assert_eq!(present & Construct::Cycles.bit(), 0, "{without}: {present:#x}");
    }
}

/// `JSON.stringify` of an `any` calls an object's own `toJSON` behind `stdUsed("ownToJSON")`: noted
/// when a type of the program's declares a member `toJSON` that may be a function, or its code
/// writes the text, not otherwise (#5873).
#[test]
fn own_to_json_is_noted_with_such_a_member_only() {
    let noted = |src: &str| {
        let names = after_check(src, || NOTED.with_borrow(Vec::clone));
        names.iter().any(|n| n == super::OWN_TO_JSON)
    };
    let json = "const a: any = { v: 1 };\nconsole.log(JSON.stringify(a));\n";
    for without in [
        "",
        "class C { toJSON(): string { return \"c\"; } }\nconsole.log(new C().toJSON());\n",
        "console.log(JSON.stringify({ toJSON: 1 }));\n",
        "console.log(\"toJson\");\n",
    ] {
        assert!(!noted(&format!("{without}{json}")), "noted: {without}");
    }
    for with in [
        "console.log(JSON.stringify({ toJSON: (): number => 1 }));\n",
        "const b: any = { toJSON(): string { return \"b\"; } };\nconsole.log(typeof b);\n",
        "const r: Record<string, any> = {};\nr[\"toJSON\"] = 1;\n",
        "class F { toJSON: (() => string) | null = null; }\nconsole.log(new F().toJSON === null);\n",
    ] {
        assert!(noted(&format!("{with}{json}")), "not noted: {with}");
    }
}

/// A method of a `Map` or a `Set` is a function value behind `stdUsed("fnMethods")`: noted when the
/// program's own code calls `bind`, `call` or `apply` through `any`, not otherwise (#6898).
#[test]
fn fn_methods_is_noted_with_such_a_call_only() {
    let noted = |src: &str| {
        let names = after_check(src, || NOTED.with_borrow(Vec::clone));
        names.iter().any(|n| n == super::own_json::FN_METHODS)
    };
    let proxy =
        "const p: any = new Proxy({ a: 1 }, { get(t, k) { return Reflect.get(t, k); } });\n";
    for without in [
        "console.log(p.a);\n",
        "console.log(p.bound());\n",
        "console.log(\"bind\", p.bind);\n",
        "const f = (x: number): number => x;\nconsole.log(f.call(null, 1));\n",
    ] {
        assert!(!noted(&format!("{proxy}{without}")), "noted: {without}");
    }
    for with in [
        "console.log(p.f.bind(p)(1));\n",
        "console.log(p.f.call(p, 1));\n",
        "console.log(p.f.apply(p, [1]));\n",
    ] {
        assert!(noted(&format!("{proxy}{with}")), "not noted: {with}");
    }
}

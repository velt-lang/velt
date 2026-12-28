//! Parameter attributes (vir.rs invariant 9) set from pass modes; a modified (`BorrowMut`)
//! or borrowed class param gets the attributes of its object, like `this`.

use velt_sema::hir::{AdtKind, Def, PassMode, UseMode as U};

use super::builder::*;
use super::builder_m2::*;
use super::lower_ok;
use crate::vir::ParamAttrs;

/// `class Res { n: i64 }` with a constructor and a method; a free function taking `xs: i64[]`
/// (modified), `ys: i64[]` (read) and `r: Res` (modified) and returning a string. It prints
/// arrays of numbers through std's hooks (#2197): Velt source loaded with the real std.
const PROGRAM: &str = "class Res {\n  n: i64;\n  constructor(n: i64) {\n    this.n = n;\n  }\n  \
    bump() {\n    console.log(this.n);\n  }\n}\n\n\
    function describe(xs: i64[], ys: i64[], r: Res): string {\n  xs.push(7);\n  console.log(ys);\n  \
    r.n = 5;\n  return \"done\";\n}\n\nfunction peek(r: Res) {\n  console.log(r.n);\n}\n\n\
    function main() {\n  const a: i64[] = [];\n  const b: i64[] = [1];\n  const r = new Res(1);\n  \
    console.log(describe(a, b, r));\n  r.bump();\n  peek(r);\n  console.log(a);\n}\n";

/// With std's variants for every system: what one of them does on its own ways to print, run a
/// process or wait must not cost a program's params their attributes (#5375).
#[test]
fn attributes_follow_pass_modes() {
    for target in [
        None,
        Some("x86_64-pc-windows-msvc"),
        Some("x86_64-unknown-linux-gnu"),
        Some("aarch64-apple-darwin"),
    ] {
        attributes_for(target);
    }
}

fn attributes_for(target: Option<&str>) {
    let v = lower_ok(&super::std_src::check_src_for(PROGRAM, target));
    let attrs = |sym: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.starts_with(sym));
        f.unwrap_or_else(|| panic!("no `{sym}…` in\n{v}"))
            .param_attrs
            .clone()
    };
    let mutable = ParamAttrs {
        noalias: true,
        readonly: false,
        frozen: false,
        nonnull: true,
        dereferenceable: 24,
    };
    let shared = ParamAttrs {
        noalias: false,
        readonly: true,
        frozen: true,
        ..mutable
    };
    let out = ParamAttrs {
        dereferenceable: 24,
        ..mutable
    };
    // A class value is the object pointer: the attributes describe the object (8 bytes: `n`),
    // borrowed mutably / shared — for `this` and every other class-typed param (FINDINGS 8.1).
    let object = |noalias| ParamAttrs {
        noalias,
        readonly: !noalias,
        frozen: !noalias,
        nonnull: true,
        dereferenceable: 8,
    };
    // `xs`, `ys`, `r` (modified), the string out-pointer.
    assert_eq!(
        attrs("_V8describe"),
        vec![mutable, shared, object(true), out],
        "{target:?}"
    );
    assert_eq!(attrs("_V3ResM11constructor")[0], object(true));
    assert_eq!(attrs("_V3ResM4bump"), vec![object(false)]);
    assert_eq!(attrs("_V4peek"), vec![object(false)]);
    assert!(v
        .to_string()
        .contains("[noalias nonnull dereferenceable(24)] // xs"));
}

#[test]
fn a_mutable_string_skips_noalias_but_a_shared_string_stays_readonly() {
    let mut pb = PB::new();
    let t = pb.t;
    let mut f = FB::new("append", t.unit);
    f.param("dst", t.str, PassMode::BorrowMut);
    let src = f.param("src", t.str, PassMode::Borrow);
    f.immutable(src);
    let append = pb.add_fn(f.build(vec![]));
    let mut main = FB::new("main", t.unit);
    let a = main.local("a", t.str);
    let b = main.local("b", t.str);
    let body = vec![
        let_(a, s("a", t)),
        let_(b, s("b", t)),
        se(call(append, vec![main.bm(a), main.bw(b)], t.unit)),
    ];
    pb.add_main(main.build(body));
    let v = lower_ok(&pb.finish());
    let f = v.funcs.iter().find(|f| f.symbol == "_V6append").unwrap();
    let dst = ParamAttrs {
        nonnull: true,
        dereferenceable: 24,
        ..ParamAttrs::default()
    };
    let src = ParamAttrs {
        readonly: true,
        frozen: true,
        ..dst
    };
    assert_eq!(f.param_attrs, vec![dst, src]);
}

#[test]
fn modified_class_param_is_seen_by_the_caller() {
    let out = super::run_src(PROGRAM);
    assert_eq!(out.stdout, "[ 1 ]\ndone\n5\n5\n[ 7 ]\n");
}

/// A borrowed param holding one of the prelude's `Mutex`, `RwLock` or `Atomic` in its own memory
/// is never `readonly`: the runtime writes a lock's word, and an `Atomic`'s methods write its
/// word, through a borrow. A plain struct of the same shape stays `readonly`. One holding an
/// `Atomic` is still `frozen` (only the atomic's word changes); one holding a `Mutex` is not
/// (the value it guards changes in place).
#[test]
fn borrowed_locks_and_atomics_are_not_readonly() {
    let mut pb = PB::new();
    let t = pb.t;
    let mut tys = vec![];
    for name in [
        "std/prelude/sync::Mutex",
        "std/prelude/sync::Atomic",
        "Plain",
    ] {
        let d = pb.declare();
        let ty = pb.adt_ty(d, vec![]);
        let mut ad = adt(
            name,
            AdtKind::Struct,
            vec![("w", t.i64, None), ("v", t.i64, None)],
        );
        ad.opaque = name.starts_with("std/");
        pb.set_def(d, Def::Adt(ad));
        tys.push((d, ty));
    }
    let mut peeks = vec![];
    for (i, &(_, ty)) in tys.iter().enumerate() {
        let mut f = FB::new(&format!("peek{i}"), t.unit);
        let x = f.param("x", ty, PassMode::Borrow);
        f.immutable(x);
        let body = vec![se(print(vec![field(f.bw(x), 1, U::Copy, t.i64)], t))];
        peeks.push(pb.add_fn(f.build(body)));
    }
    let mut f = FB::new("main", t.unit);
    let mut body = vec![];
    for (&(d, ty), &peek) in tys.iter().zip(&peeks) {
        let l = f.local("x", ty);
        body.push(let_(l, adt_lit(d, vec![int(0, t.i64), int(1, t.i64)], ty)));
        body.push(se(call(peek, vec![f.bw(l)], t.unit)));
    }
    pb.add_main(f.build(body));
    let v = lower_ok(&pb.finish());
    let attr = |sym: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.contains(sym)).expect(sym);
        f.param_attrs.first().copied().unwrap_or_default()
    };
    let readonly = |sym: &str| attr(sym).readonly;
    assert!(
        !readonly("peek0"),
        "a Mutex param is written by the runtime"
    );
    assert!(
        !readonly("peek1"),
        "an Atomic param is written by its methods"
    );
    assert!(readonly("peek2"), "a plain struct param is only read");
    assert!(!attr("peek0").frozen, "a Mutex's value changes in place");
    assert!(attr("peek1").frozen, "only an Atomic's word changes");
    assert!(attr("peek2").frozen, "a plain struct param does not change");
}

/// A loop's array is read again after each call where the function value it calls may own the same
/// one, whatever way both came to have it: each a program of its own, since one array the program
/// may write counts for all.
#[test]
fn an_array_a_function_value_took_with_it_may_be_the_params() {
    let lengths = "function lengths(b: number[], g: () => void): number {
  let t = 0;
  for (let i = 0; i < 5; i++) { g(); t += b.length; }
  return t;
}
class P { n: number = 0; }
function sums(b: P, g: () => void): number {
  let t = 0;
  for (let i = 0; i < 5; i++) { g(); t += b.n; }
  return t;
}
";
    let read_only = |decls: &str, body: &str| {
        let src = format!(
            "{lengths}{decls}\nfunction run(): number {{ {body} }}\n\
             function main() {{ console.log(run()); }}\n"
        );
        let v = super::lower_src(&src);
        let name = if body.contains("sums(") {
            "_V4sums"
        } else {
            "_V7lengths"
        };
        let f = v.funcs.iter().find(|f| f.symbol.starts_with(name));
        let b = f.expect("a loop").param_attrs[0];
        b.readonly || b.frozen
    };
    for (decls, body) in [
        ("", "const xs = [1]; const g = () => { xs.push(1); }; return lengths(xs, g);"),
        ("", "const xs = [1]; const ys = xs; return lengths(xs, () => { ys.push(1); });"),
        (
            "function both(): { xs: number[]; g: () => void } {
               const xs = [1]; return { xs, g: () => { xs.push(1); } };
             }",
            "const { xs, g } = both(); return lengths(xs, g) + lengths(xs, g);",
        ),
        (
            "const handed: number[][] = [];",
            "const xs = [1]; const g = () => { handed.push(xs); xs.push(1); }; g();
             return lengths(handed[0], g);",
        ),
        (
            "class H { xs: number[] = [1]; }",
            "const h = new H(); const g = () => { h.xs.push(1); }; return lengths(h.xs, g);",
        ),
        (
            "",
            "const xs = [1]; const o = () => () => { xs.push(1); }; return lengths(xs, o());",
        ),
        (
            "",
            "const xs = [1]; const a = async () => { await null; xs.push(1); };
             const g = () => { void a(); }; return lengths(xs, g);",
        ),
        (
            "function* steps(q: number[]): Generator<number> { while (true) { q.push(1); yield 1; } }",
            "const xs = [1]; const it = steps(xs); return lengths(xs, () => { it.next(); });",
        ),
    ] {
        assert!(!read_only(decls, body), "{decls}\n{body}");
    }
    // An object is given by its own pointer, counted or not, where a counted array is its box.
    for body in [
        "const p = new P(); const g = () => { p.n++; }; return sums(p, g);",
        "const p = new P(); const q = p; const all = [() => { q.n++; }]; return sums(p, all[0]);",
        "const all = [new P()]; const p = all[0]; const g = () => { p.n++; }; return sums(all[0], g);",
    ] {
        assert!(!read_only("", body), "{body}");
    }
    // The function value lends what it owns to the loop, which calls it again.
    for body in [
        "const p = new P(); let self = (deep: bool): number => 0;
         self = (deep) => {
           if (deep) { p.n++; return 0; }
           return sums(p, () => { self(true); });
         };
         return self(false);",
        "const p = new P(); let up = (): void => {}; const run = () => sums(p, up);
         up = () => { p.n++; }; return run();",
    ] {
        assert!(!read_only("", body), "{body}");
    }
}

//! M2 type definitions: structs, anonymous objects, classes (constructors, inheritance,
//! overrides, dispatch), enums + switch + discriminated unions, generics, interfaces, modules and intrinsics.

mod common;

use common::hir_walk::{adt, calls, def_id, exprs, func};
use common::programs::{err_src, load_src_at, ok_src, repo_root};
use velt_sema::hir::{AdtKind, Callee, Def, ExprKind as E, Intrinsic, PassMode, TyKind, UseMode};

// ───────────────────────────── structs & objects ─────────────────────────────

#[test]
fn struct_literals_fields_and_defaults() {
    let p = ok_src(
        "struct P { x: f64; y: f64 = 2.0; tag?: string; }
         function main() { const p = ({ x: 1.0 } as P); const q: P = { y: 3.0, x: 4.0 }; console.log(p.x, q.y, p.tag ?? \"-\"); }",
    );
    let lits: Vec<usize> = exprs(func(&p, "main"))
        .iter()
        .filter_map(|e| match &e.kind {
            E::AdtLit { fields, .. } => Some(fields.len()),
            _ => None,
        })
        .collect();
    assert_eq!(
        lits,
        vec![3, 3],
        "omitted fields take defaults; order = declaration order"
    );
    assert!(
        !adt(&p, "P").is_copy,
        "an optional string field is not Copy"
    );
}

#[test]
fn struct_literal_errors() {
    let r = err_src("struct P { x: f64; } function main() { const p = ({ } as P); }");
    assert!(r.contains("missing field `x` in `P` literal"), "{r}");
    let r = err_src("struct P { x: f64; } function main() { const p = ({ x: 1.0, z: 2 } as P); }");
    assert!(r.contains("no field `z` on type `P`"), "{r}");
    let r = err_src("class C { } function main() { const c = C { }; }");
    assert!(r.contains("`C` is a class"), "{r}");
    // A name that is no struct gets its own error only, not also the removed-literal one.
    for src in [
        "class C { } function main() { const c = C { }; }",
        "function main() { const n = Nope { x: 1 }; }",
    ] {
        let r = err_src(src);
        assert!(!r.contains("is not Velt"), "{r}");
    }
}

#[test]
fn anonymous_objects_share_a_def_per_shape() {
    let p = ok_src(
        "function main() { const a = { x: 1, s: \"a\" }; const b = { x: 2, s: \"b\" }; const c = { s: \"c\", x: 3 }; console.log(a.x, b.s, c.x); }",
    );
    let anon: Vec<&str> = p
        .defs
        .iter()
        .filter_map(|d| match d {
            Def::Adt(a) if a.kind == AdtKind::Anon => Some(a.name.as_str()),
            _ => None,
        })
        .collect();
    // The prelude's own object types (e.g. `PromiseSettledResult`) are not this program's.
    let own: Vec<&&str> = anon.iter().filter(|n| n.contains("x: f64")).collect();
    assert_eq!(own.len(), 2, "{anon:?}");
}

#[test]
fn adding_a_property_is_an_error_suggesting_map() {
    let r = err_src("function main() { let o = { a: 1 }; o.b = 2; }");
    assert!(r.contains("no field `b`"), "{r}");
    assert!(r.contains("Map"), "{r}");
}

#[test]
fn modifying_methods_and_receivers_are_inferred() {
    let p = ok_src(
        "class C { n: i64 = 0; inc() { this.n += 1; } get(): i64 { return this.n; } }
         function f(c: C) { c.inc(); }
         class K { c: C = new C(); }
         function g(k: K) { k.c.inc(); }
         function h(k: K): i64 { return k.c.get(); }
         function main() { const c = new C(); c.inc(); console.log(c.get()); f(c);
           const k = new K(); g(k); console.log(h(k)); }",
    );
    assert_eq!(func(&p, "C.inc").params[0].mode, PassMode::BorrowMut);
    assert_eq!(func(&p, "C.get").params[0].mode, PassMode::Borrow);
    // Class instances are objects (semantics stage 2): the caller sees the change.
    assert_eq!(func(&p, "f").params[0].mode, PassMode::BorrowMut);
    assert_eq!(func(&p, "g").params[0].mode, PassMode::BorrowMut);
    assert_eq!(func(&p, "h").params[0].mode, PassMode::Borrow);
}

#[test]
fn clone_on_everything() {
    let p = ok_src(
        "class C { n: i64 = 0; } function main() { const c = new C(); const d = c.clone(); const s = \"x\".clone(); console.log(d.n, s, [1].clone().length); }",
    );
    assert!(calls(func(&p, "main"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Clone))));
}

// ───────────────────────────── classes ─────────────────────────────

#[test]
fn constructor_rules() {
    let r = err_src("class C { a: i64; constructor() { } } function main() {}");
    assert!(
        r.contains("field `a` is not initialized by the constructor of `C`"),
        "{r}"
    );
    ok_src("class C { a: i64; constructor(x: bool) { if (x) { this.a = 1; } else { this.a = 2; } } } function main() {}");
    let r = err_src("class C { a: i64; } function main() {}");
    assert!(
        r.contains("field `a` of class `C` has no default value"),
        "{r}"
    );
    ok_src(
        "class A { n: i64; constructor(n: i64) { this.n = n; } }
         class B extends A { constructor() { console.log(1); super(2); } }
         function main() {}",
    );
    let r = err_src(
        "class A { n: i64; constructor(n: i64) { this.n = n; } }
         class B extends A { constructor() { console.log(this.n); super(2); } }
         function main() {}",
    );
    assert!(
        r.contains("'super' must be called before accessing 'this'"),
        "{r}"
    );
    // TypeScript 4.6+: statements may precede `super(...)` also with initialized fields and
    // parameter properties.
    ok_src(
        "class A { n: i64; constructor(n: i64) { this.n = n; } }
         class B extends A { m: i64 = 0; constructor(readonly k: i64) { console.log(1); super(2); } }
         function main() {}",
    );
    ok_src(
        "class A { n: i64; constructor(n: i64) { this.n = n; } }
         class B extends A { constructor(k: i64) { const d = k * 2; super(d); console.log(this.n); } }
         function main() {}",
    );
    let r = err_src("class C { constructor(a: i64) {} } function main() { new C(); }");
    assert!(
        r.contains("takes 1 argument but 0 arguments were supplied"),
        "{r}"
    );
    let r = err_src("class C { readonly a: i64 = 1; f() { this.a = 2; } } function main() {}");
    assert!(r.contains("readonly field"), "{r}");
}

#[test]
fn inherited_constructor_and_fields() {
    let p = ok_src(
        "class A<T> { v: T; constructor(v: T) { this.v = v; } }
         class B extends A<string> { extra: i64 = 1; }
         function main() { const b = new B(\"x\"); console.log(b.v, b.extra); }",
    );
    let b = adt(&p, "B");
    assert_eq!(b.ctor, Some(def_id(&p, "A.constructor")));
    assert_eq!(b.fields.len(), 2);
}

#[test]
fn override_rules() {
    let r = err_src(
        "class A { f(): i64 { return 1; } } class B extends A { f(): i64 { return 2; } } function main() {}",
    );
    assert!(r.contains("redefines a base class method"), "{r}");
    assert!(r.contains("override"), "{r}");
    let r = err_src(
        "class A { } class B extends A { override f(): i64 { return 2; } } function main() {}",
    );
    assert!(r.contains("no base class has a method `f`"), "{r}");
    let r = err_src(
        "class A { f(): i64 { return 1; } } class B extends A { override f(): f64 { return 2.0; } } function main() {}",
    );
    assert!(r.contains("does not have the same signature"), "{r}");
}

#[test]
fn devirtualized_unless_overridden_and_static_class_has_slot() {
    let p = ok_src(
        "class A { f(): i64 { return 1; } g(): i64 { return 2; } }
         class B extends A { override f(): i64 { return 3; } }
         class C extends B { }
         function main() { const a: A = new C(); const b = new B(); console.log(a.f(), a.g(), b.f(), b.g()); }",
    );
    let main = func(&p, "main");
    let cs = calls(main);
    let virt = cs
        .iter()
        .filter(|(c, _)| matches!(c, Callee::Virtual { .. }))
        .count();
    assert_eq!(virt, 2, "a.f() and b.f() dispatch; g() is never overridden");
    assert_eq!(adt(&p, "C").vtable, vec![def_id(&p, "B.f")]);
    let g = def_id(&p, "A.g");
    let (_, args) = cs
        .iter()
        .find(|(c, _)| matches!(c, Callee::Def(d, _) if *d == g))
        .unwrap();
    assert!(matches!(args[0].kind, E::Local(_, UseMode::Borrow)));
    assert!(cs.iter().any(
        |(c, a)| matches!(c, Callee::Def(d, _) if *d == g) && matches!(a[0].kind, E::Upcast(_))
    ));
}

#[test]
fn super_method_calls_are_direct() {
    let p = ok_src(
        "class A { f(): i64 { return 1; } }
         class B extends A { override f(): i64 { return super.f() + 1; } }
         function main() { console.log(new B().f()); }",
    );
    let af = def_id(&p, "A.f");
    assert!(calls(func(&p, "B.f"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Def(d, _) if *d == af)));
}

// ─────────────────────── switch, enums, discriminated unions ───────────────────────

#[test]
fn case_values_compare_like_strict_equality() {
    // A `T | null` case on a `T` discriminant compares (#337), as does the reverse.
    ok_src(
        "function f(s: string, t: string | null, u: string | null): i64 {
           switch (s) { case t: return 1; } switch (u) { case s: return 2; } return 0; }
         function main() {}",
    );
    // A case of another type is reported once.
    let r = err_src(
        "function f(s: string, n: i64): i64 { switch (s) { case n: return 1; } return 0; }
         function main() {}",
    );
    assert_eq!(r.matches("mismatched types").count(), 1, "{r}");
}

#[test]
fn switch_need_not_cover_every_member() {
    // As in TypeScript: the members no case takes skip the `switch`, and the code after it sees
    // the value narrowed to them.
    ok_src(
        "type S = { kind: \"a\"; n: i64 } | { kind: \"b\"; m: i64 } | { kind: \"c\" };
         function f(s: S): i64 { switch (s.kind) { case \"a\": return s.n; case \"c\": return 0; } return s.m; }
         function main() {}",
    );
    ok_src(
        "enum E { A, B } function f(e: E): i64 { switch (e) { case E.A: return 1; } return 0; } function main() {}",
    );
    // Without code after it, a `switch` that may not return is a missing return (TS2366).
    let r = err_src(
        "type S = { kind: \"a\"; n: i64 } | { kind: \"b\" } | { kind: \"c\" };
         function f(s: S): i64 { switch (s.kind) { case \"a\": return s.n; } } function main() {}",
    );
    assert!(
        r.contains("must return a value of type `i64` on every path"),
        "{r}"
    );
    // One that covers every member needs no code after it.
    ok_src(
        "function f(x: \"a\" | \"b\" | null): i64 { switch (x) { case \"a\": case \"b\": return 0; case null: return 1; } } function main() {}",
    );
}

#[test]
fn switch_accepts_duplicate_and_computed_cases() {
    // The first matching case wins; a value that is not a literal compares with `===` also on
    // a discriminant and on `typeof`.
    ok_src(
        "type S = { kind: \"a\" } | { kind: \"b\" };
         function f(s: S, k: string, n: i64): i64 {
           switch (n) { case 1: return 1; case 1: return 2; }
           switch (s.kind) { case \"a\": return 3; case \"a\": return 4; case k: return 5; }
           switch (typeof n) { case k: return 6; }
           return 0;
         }
         function main() {}",
    );
}

#[test]
fn negative_case_values_are_twos_complement() {
    let p = ok_src("function f(n: i8): i64 { switch (n) { case -1: return 1; case -128: return 2; default: return 3; } } function main() {}");
    let lits: Vec<u128> = common::hir_walk::pats(func(&p, "f"))
        .iter()
        .filter_map(|x| match &x.kind {
            velt_sema::hir::PatKind::Lit(velt_sema::hir::Lit::Int(v)) => Some(v.get()),
            _ => None,
        })
        .collect();
    assert_eq!(lits, vec![0xff, 0x80]);
}

#[test]
fn switch_breaks_leave_a_run_once_loop() {
    // Without `break`, the switch is a match; a `break` makes it a labelled one-pass loop.
    let p = ok_src("function f(n: i64): i64 { switch (n) { case 1: return 1; default: return 2; } } function main() {}");
    assert!(!common::hir_walk::has_while(func(&p, "f")));
    let p = ok_src(
        "function f(n: i64): i64 { let r = 0; switch (n) { case 1: r = 1; break; default: r = 2; } return r; } function main() {}",
    );
    assert!(common::hir_walk::has_while(func(&p, "f")));
    let r = err_src("function f(n: i64) { switch (n) { case 1: continue; } } function main() {}");
    assert!(r.contains("`continue` outside of a loop"), "{r}");
}

#[test]
fn enums_cast_and_compare() {
    let p = ok_src("enum C { R, G = 5 } function main() { console.log(C.G as i64, C.R == C.G); }");
    assert!(calls(func(&p, "main"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Same))));
    let r = err_src("enum S { A = \"a\" } function main() { console.log(S.A as i64); }");
    assert!(r.contains("cannot cast"), "{r}");
    ok_src("enum S { A = \"a\" } function main() { const s: string = S.A; console.log(s); }");
}

#[test]
fn object_literals_pick_the_union_member_by_discriminant() {
    let p = ok_src(
        "type S = { kind: \"a\"; n: i64 } | { kind: \"b\"; n: i64 };
         function main() { const s: S = { kind: \"b\", n: 1 }; console.log(s.n); }",
    );
    let variants: Vec<u32> = common::hir_walk::exprs(func(&p, "main"))
        .iter()
        .filter_map(|e| match &e.kind {
            E::Variant { variant, .. } => Some(*variant),
            _ => None,
        })
        .collect();
    assert_eq!(variants.len(), 1);
    let r = err_src(
        "type S = { kind: \"a\" } | { kind: \"b\" }; function main() { const s: S = { kind: \"c\" }; }",
    );
    assert!(r.contains("`\"c\"` is not a valid `kind`"), "{r}");
}

// ───────────────────────────── generics ─────────────────────────────

#[test]
fn generic_functions_infer_and_check_bounds() {
    let p = ok_src(
        "function id<T>(x: T): T { return x; }
         function first<T>(xs: T[]): T | null { return xs.length > 0 ? xs[0].clone() : null; }
         function main() { const n = id(5); const s = id<string>(\"a\"); console.log(n, s, first([1.5]) ?? 0.0); }",
    );
    let id = def_id(&p, "id");
    let tys: Vec<String> = calls(func(&p, "main"))
        .iter()
        .filter_map(|(c, _)| match c {
            Callee::Def(d, ts) if *d == id => Some(format!("{:?}", p.types.kind(ts[0]))),
            _ => None,
        })
        .collect();
    assert_eq!(tys, vec!["Float(F64)", "Str"]);
    let r = err_src(
        "interface N { n(): i64; } function f<T extends N>(x: T): i64 { return x.n(); } function main() { f(5); }",
    );
    assert!(r.contains("the type `f64` does not implement `N`"), "{r}");
    let r = err_src("function f<T>(x: T): i64 { return x.n(); } function main() {}");
    assert!(r.contains("no method named `n` found for type `T`"), "{r}");
    // A type parameter only the result names is `unknown` without an expected type, as
    // TypeScript infers it (#4013).
    ok_src("function mk<T>(): T[] { return []; } function main() { const x = mk(); console.log(x.length); }");
    ok_src("function mk<T>(): T[] { return []; } function main() { const x: i64[] = mk(); console.log(x.length); }");
}

#[test]
fn generic_equality_uses_the_same_intrinsic() {
    // `===` is identity for objects (semantics stage 2): `Intrinsic::Same`. `==` is the same
    // test where the instantiation holds no nothing, else also `null == undefined`:
    // `Intrinsic::LooseEq`, lowered per instantiation.
    let p = ok_src(
        "function same<T>(a: T, b: T): bool { return a === b; }
         function loose<T>(a: T, b: T): bool { return a == b; }
         function main() { console.log(same(1, 2), loose(1, 2)); }",
    );
    assert!(calls(func(&p, "same"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Same))));
    assert!(calls(func(&p, "loose"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::LooseEq))));
}

#[test]
fn interface_and_function_values_compare_by_identity() {
    // #365: `===` on interface and function values is `Intrinsic::Same` (identity, as in JS).
    let p = ok_src(
        "interface N { n(): i64; } class C implements N { n(): i64 { return 1; } }
         function eqN(a: N, b: N): bool { return a === b; }
         function eqF(f: () => i64, g: () => i64): bool { return f !== g; }
         function main() { const c: N = new C(); const f = (): i64 => 1; console.log(eqN(c, c), eqF(f, f)); }",
    );
    for f in ["eqN", "eqF"] {
        assert!(calls(func(&p, f))
            .iter()
            .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Same))));
    }
}

#[test]
fn generic_classes_and_methods() {
    let p = ok_src(
        "class Box<T> { v: T; constructor(v: T) { this.v = v; } map<U>(f: (x: T) => U): Box<U> { return new Box(f(this.v)); } }
         function main() { const b = new Box(2); const c = b.map((x) => `${x}`); console.log(c.v); }",
    );
    let map = def_id(&p, "Box.map");
    let ts = calls(func(&p, "main"))
        .iter()
        .find_map(|(c, _)| match c {
            Callee::Def(d, ts) if *d == map => Some(ts.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(ts.len(), 2, "class type args then the method's own");
    assert!(matches!(p.types.kind(ts[1]), TyKind::Str));
}

// ───────────────────────────── interfaces ─────────────────────────────

#[test]
fn implements_is_checked() {
    let r = err_src("interface I { f(): i64; } class C implements I { } function main() {}");
    assert!(
        r.contains("`C` is missing method `f` required by `I`"),
        "{r}"
    );
    let r = err_src("interface I { f(): i64; } class C implements I { f(): f64 { return 1.0; } } function main() {}");
    assert!(r.contains("different signature"), "{r}");
    let r = err_src("interface I { name: string; } class C implements I { } function main() {}");
    assert!(r.contains("must have a field `name: string`"), "{r}");
    let r = err_src(
        "interface I { f(): i64; } struct S { } function main() { const x: I = ({ } as S); }",
    );
    assert!(r.contains("mismatched types"), "{r}");
}

#[test]
fn interface_values_and_default_methods() {
    let p = ok_src(
        "interface Named { name: string; greet(): string { return `hi ${this.name}`; } }
         class U implements Named { name: string = \"u\"; }
         class A extends U { override greet(): string { return \"admin\"; } }
         function all(xs: Named[]) { for (const x of xs) { console.log(x.greet()); } }
         function main() { const u = new U(); console.log(u.greet()); all([new U(), new A()]); }",
    );
    let greet = def_id(&p, "Named.greet");
    let main = func(&p, "main");
    // `A` overrides the default `greet` that `U` gets from `Named`: `U` gets a vtable slot.
    assert!(calls(main)
        .iter()
        .any(|(c, _)| matches!(c, Callee::Virtual { slot: 0 })));
    // ... holding a synthesized forwarder `U.greet` that calls the default with `Self = U`.
    assert_eq!(adt(&p, "U").vtable, vec![def_id(&p, "U.greet")]);
    assert!(calls(func(&p, "U.greet"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Def(d, _) if *d == greet)));
    assert_eq!(adt(&p, "A").vtable, vec![def_id(&p, "A.greet")]);
    assert!(calls(func(&p, "all"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Dyn { slot: 0, .. })));
    // `new A()` has no impl of its own: upcast to U, then ToDyn with U's impl.
    assert!(exprs(main)
        .iter()
        .any(|e| matches!(&e.kind, E::ToDyn { expr, .. } if matches!(expr.kind, E::Upcast(_)))));
    // `this.name` in the default method calls the field's getter slot (after the 1 method).
    assert!(calls(func(&p, "Named.greet"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::ParamMethod { slot: 1, .. })));
    let iface = match p.def(def_id(&p, "Named")) {
        Def::Interface(i) => i,
        _ => panic!(),
    };
    assert_eq!(iface.methods.len(), 2);
    let u_impl = p
        .impls
        .iter()
        .find(|i| i.iface == def_id(&p, "Named"))
        .unwrap();
    // The impl entry for a method with a vtable slot dispatches virtually.
    assert_eq!(u_impl.methods[0], def_id(&p, "U.<dyn greet>"));
    assert!(calls(func(&p, "U.<dyn greet>"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Virtual { slot: 0 })));
    let getter = func(&p, "U.<name>");
    assert_eq!(u_impl.methods[1], def_id(&p, "U.<name>"));
    assert!(calls(getter)
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::Share))));
}

// ───────────────────────────── modules & intrinsics ─────────────────────────────

#[test]
fn imports_exports_and_intrinsics() {
    let root = repo_root().join("tests/golden/m2/errors/private_import.velt");
    let l = load_src_at(
        &root,
        "import { hidden } from \"./_private\"; function main() {}",
    );
    let (p, d) = l.check();
    assert!(p.is_none());
    assert!(l.render(&d).contains("`hidden` is not exported"));
    // Intrinsics are std's own declarations, not names a program may spell or declare.
    let r = err_src("function main() { const xs: i64[] = __intrinsic_array_with_capacity(4); }");
    assert!(
        r.contains("cannot find `__intrinsic_array_with_capacity` in this scope"),
        "{r}"
    );
    // `intrinsic` is std's decorator, which a program has no name for (nor can it import it:
    // tests/golden/lang/errors/intrinsic_import.velt). The old form, `declare intrinsic
    // function`, is a parse error naming the new one (velt_syntax's tests).
    let r = err_src(
        "@intrinsic declare function arraySwap<T>(xs: T[], i: usize, j: usize): void; function main() { const xs = [1, 2]; arraySwap(xs, 0, 1); }",
    );
    assert!(r.contains("cannot find `intrinsic` in this scope"), "{r}");
    let r = err_src("import { nope } from \"velt/math\"; function main() {}");
    assert!(r.contains("has no member `nope`"), "{r}");
    ok_src("import { clamp as c } from \"velt/math\"; function main() { console.log(c(1, 2, 3), Math.PI); }");
    // A pure call may initialize a module constant (#383); one with effects makes it module
    // state, evaluated once (#802), and so does an array that is not a table.
    ok_src("const X: i64 = 1 + f(); function f(): i64 { return 1; } function main() {}");
    ok_src("const X: i64 = 1 + f(); function f(): i64 { console.log(1); return 1; } function main() { console.log(X); }");
    // An array of number or boolean literals is a table (read-only data).
    ok_src("const X: i64[] = [1, -2, 3 as i64]; function main() { console.log(X[0], X.length); }");
    ok_src("const X: string[] = [\"a\"]; function main() { X.push(\"b\"); }");
    ok_src(
        "struct P { xs: i64[]; } const X: P = ({ xs: [1] } as P); function main() { console.log(X.xs.length); }",
    );
    ok_src("const X: i64[] = [1 + 1]; function main() { console.log(X.length); }");
    // An initializer that may throw makes the constant module state; one whose type is an
    // error reports only that error.
    ok_src("function f(n: i64): i64 { if (n < 0) { throw new Error(\"x\"); } return n; } const D = f(1); function main() { console.log(D); }");
    let r =
        err_src("const BAD: Nope = JSON.parse(\"{bad\"); function main() { console.log(BAD); }");
    assert!(r.contains("cannot find type `Nope`"), "{r}");
    assert!(!r.contains("may throw"), "{r}");
    // A module-level `let` is module state; an imported one is read-only where imported.
    ok_src("let n = 0; function bump() { n += 1; } function main() { bump(); console.log(n); }");
    // A table the program modifies, takes over or passes to a function value is module state
    // instead, the one array Node evaluates once (#1383).
    let slots = |src: &str| ok_src(src).module_state.map_or(0, |m| m.slots.len());
    for main in [
        "X.push(2);",
        "X.fill(0);",
        "const f = (xs: u8[]) => xs.fill(0); f(X);",
        "const v = X!; v.push(2);",
    ] {
        let src = format!("const X: u8[] = [1]; function main() {{ {main} console.log(X); }}");
        assert_eq!(slots(&src), 1, "{main}");
    }
    assert_eq!(
        slots("const X: u8[] = [1]; function main() { console.log(X[0], X.length); }"),
        0
    );
    // So is a `static readonly` field (Node evaluates it once, with its class).
    assert_eq!(
        slots("class C { static readonly X: u8[] = [1]; } function main() { const v = C.X; v.push(2); console.log(C.X); }"),
        1
    );
}

#[test]
fn static_methods() {
    let p = ok_src(
        "class K { static make(): K { return new K(); } n: i64 = 1; }
         function main() { const k = K.make(); console.log(k.n, Math.max(1.0, 2.0)); }",
    );
    assert!(calls(func(&p, "main"))
        .iter()
        .any(|(c, a)| matches!(c, Callee::Def(..)) && a.is_empty()));
    let r = err_src("class K { f(): i64 { return 1; } } function main() { K.f(); }");
    assert!(r.contains("is an instance method"), "{r}");
    let r = err_src(
        "class K { static f(): i64 { return 1; } } function main() { const k = new K(); k.f(); }",
    );
    assert!(r.contains("static method"), "{r}");
}

#[test]
fn default_parameters_are_filled_in() {
    let p = ok_src("function f(a: i64, b: i64 = 7): i64 { return a + b; } function main() { console.log(f(1), [\"a\"].join()); }");
    let f = def_id(&p, "f");
    let (_, args) = calls(func(&p, "main"))
        .into_iter()
        .find(|(c, _)| matches!(c, Callee::Def(d, _) if *d == f))
        .unwrap();
    assert_eq!(args.len(), 2);
    let r =
        err_src("function f(a: i64, b: i64 = 7): i64 { return a + b; } function main() { f(); }");
    assert!(
        r.contains("takes 1 to 2 arguments but 0 arguments were supplied"),
        "{r}"
    );
}

#[test]
fn recursive_value_types_and_generic_overrides() {
    let r = err_src(
        "struct Cons { kind: \"cons\"; head: i64; tail: Cons | Nil; } struct Nil { kind: \"nil\"; } function main() {}",
    );
    assert!(r.contains("recursive type `Cons` has infinite size"), "{r}");
    let r = err_src("struct S { next: S | null; } function main() {}");
    assert!(r.contains("recursive type `S` has infinite size"), "{r}");
    // An interface with only fields is an object type, which lowering boxes when it contains
    // itself (#376), also through a struct or a union.
    ok_src(
        "interface Node { value: i64; next?: Node; } struct Holder { n: Node; } interface Cell { kind: \"cell\"; rest: Cell | Holder; } function main() {}",
    );
    ok_src(
        "class N { next: N | null = null; } struct Leaf { kind: \"leaf\"; } struct Node { kind: \"node\"; kids: (Leaf | Node)[]; } function main() {}",
    );
    let r = err_src(
        "class A { f<T>(x: T): i64 { return 1; } } class B extends A { override f<T>(x: T): i64 { return 2; } } function main() { const a: A = new B(); a.f(1); }",
    );
    assert!(r.contains("would need dynamic dispatch"), "{r}");
}

#[test]
fn printing_rejects_nested_function_values() {
    let r = err_src("struct H { f: (x: i64) => i64; } function main() { const h = ({ f: (x: i64) => x } as H); console.log(h); }");
    assert!(r.contains("cannot print a value of type `H`"), "{r}");
}

#[test]
fn interface_fields_through_values_and_generics() {
    // An interface with a method: interface values dispatch, generics call the impl's getter.
    let p = ok_src(
        "interface Aged { age: i64; older(): i64; }
         class P implements Aged { age: i64 = 3; older(): i64 { return this.age + 1; } }
         function viaDyn(a: Aged): i64 { return a.age; }
         function viaGeneric<T extends Aged>(a: T): i64 { return a.age; }
         function main() { console.log(viaDyn(new P()), viaGeneric(new P())); }",
    );
    assert!(calls(func(&p, "viaDyn"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Dyn { slot: 1, .. })));
    assert!(calls(func(&p, "viaGeneric"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::ParamMethod { slot: 1, .. })));
    // With only fields it is an object type: a class instance is not one, but it satisfies the
    // interface as a bound (structurally, through the same getter).
    let r = err_src(
        "interface Aged { age: i64; }
         class P implements Aged { age: i64 = 3; }
         function viaValue(a: Aged): i64 { return a.age; }
         function main() { console.log(viaValue(new P())); }",
    );
    assert!(
        r.contains("`Aged` has only fields, so it is a data type"),
        "{r}"
    );
    ok_src(
        "interface Aged { age: i64; }
         class P { age: i64 = 3; }
         function viaGeneric<T extends Aged>(a: T): i64 { return a.age; }
         function main() { console.log(viaGeneric(new P()), viaGeneric({ age: 4i64 })); }",
    );
    // A writable field is written through the setter slot after the getters (#1112).
    let p = ok_src(
        "interface Aged { age: i64; } function f<T extends Aged>(a: T) { a.age = 1; }
         function main() { const x = { age: 2i64 }; f(x); console.log(x.age); }",
    );
    assert!(calls(func(&p, "f"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::ParamMethod { slot: 1, .. })));
    let r = err_src(
        "interface Aged { readonly age: i64; } function f<T extends Aged>(a: T) { a.age = 1; } function main() {}",
    );
    assert!(
        r.contains("cannot assign to `age`: it is a readonly field"),
        "{r}"
    );
}

#[test]
fn literal_cases_on_nullable_values_match_the_payload() {
    let p = ok_src(
        "function f(x: i64 | null): i64 { switch (x) { case null: return 0; case 1: case 2: return 1; default: return 3; } } function main() {}",
    );
    let pats = common::hir_walk::pats(func(&p, "f"));
    let somes = pats
        .iter()
        .filter(|x| matches!(x.kind, velt_sema::hir::PatKind::Some(_)))
        .count();
    assert_eq!(somes, 2);
    let r = err_src("function f(x: i64): i64 { switch (x) { case null: return 1; } return 0; } function main() {}");
    assert!(r.contains("never null"), "{r}");
}

#[test]
fn dispose_is_a_drop_hook() {
    let p = ok_src(
        "class Handle { fd: i64; constructor(fd: i64) { this.fd = fd; } [Symbol.dispose]() { console.log(\"close\", this.fd); } }
         class Conn { h: Handle = new Handle(1); [Symbol.dispose]() {} }
         class Tls extends Conn {}
         function main() { const h = new Handle(3); const c = new Tls(); }",
    );
    let h = adt(&p, "Handle");
    assert!(!h.is_copy, "types with dispose are never Copy");
    assert_eq!(h.dispose, Some(def_id(&p, "Handle.[Symbol.dispose]")));
    assert_eq!(
        func(&p, "Handle.[Symbol.dispose]").params[0].mode,
        PassMode::BorrowMut
    );
    assert_eq!(
        adt(&p, "Tls").dispose,
        Some(def_id(&p, "Conn.[Symbol.dispose]")),
        "inherited"
    );
    // An explicit call runs the hook there, as JavaScript calls the method, and the object
    // stays usable (#4920); its class is one the program disposes of explicitly.
    ok_src("class H { fd: i64 = 1; [Symbol.dispose]() {} } function main() { let h = new H(); h[Symbol.dispose](); }");
    let p = ok_src("class H { fd: i64 = 1; [Symbol.dispose]() {} } function main() { const h = new H(); h[Symbol.dispose](); console.log(h.fd); }");
    assert!(p.disposed_explicitly.contains(&def_id(&p, "H")));
    // In a generator too.
    ok_src("class H { fd: i64 = 1; [Symbol.dispose]() {} } function* g(): Generator<i64> { const h = new H(); h[Symbol.dispose](); yield h.fd; } function main() {}");
    // A method merely named `dispose` is an ordinary method, not a drop hook.
    let p = ok_src("class D { dispose() {} } function main() { const d = new D(); d.dispose(); }");
    assert_eq!(adt(&p, "D").dispose, None);
    let r = err_src("class H { fd: i64 = 0; [Symbol.dispose](x: i64) {} } function main() {}");
    assert!(
        r.contains("`[Symbol.dispose]` must not be `async`, take no parameters and return `void`"),
        "{r}"
    );
    // Semantics stage 2: a value with `dispose` is shared (disposed at the last reference).
    ok_src("class H { fd: i64 = 1; [Symbol.dispose]() {} } function main() { const a = new H(); const b = a; console.log(a.fd, b.fd); }");
    // A struct is a value with no lifetime of its own (#641).
    let r = err_src("struct H { fd: i64; [Symbol.dispose]() {} } function main() {}");
    assert!(r.contains("a struct cannot have `[Symbol.dispose]`"), "{r}");
}

#[test]
fn array_literal_takes_the_common_base_class() {
    common::programs::ok_src(
        "class A { n: i64 = 1; } class B extends A { m: i64 = 2; }
         function main() { const xs = [new B(), new A()]; const a: A[] = xs; console.log(a.length); }",
    );
}

#[test]
fn reduce_accumulator_follows_the_elements() {
    common::programs::ok_src(
        "function main() { const lens = [\"ab\"].map((w) => w.length);
           const n: number = lens.reduce((a, b) => a + b, 0); console.log(n); }",
    );
}

/// A float initial value makes a float accumulator: the callback's integer index (or integer
/// elements) don't fix it to `i64` (difftest corpus `lang_shapes_switch`).
#[test]
fn reduce_with_a_float_initial_value_accumulates_floats() {
    common::programs::ok_src(
        "class S { w: f64 = 1.5; }
         function main() {
           const ss = [new S(), new S()];
           const a = ss.reduce((acc, s) => acc + s.w, 0.0);
           const ns = [1, 2];
           const b = ns.reduce((acc, n) => acc + 0.5, 0.5);
           const c: f64 = a + b;
           const d = ss.reduce((acc, s) => acc + 1, 0);
           const e: number = d;
           console.log(`${c}`, e); }",
    );
}

#[test]
fn assignment_expressions_have_the_assigned_value() {
    common::programs::ok_src(
        "function next(): string | null { return null; }
         function main() { let line: string | null = null; let n = 0;
           while ((line = next()) != null) { n += line.length; }
           let x = 0; const y = (x = 5) + 1; console.log(n, x, y); }",
    );
}

#[test]
fn literal_unions_use_their_base_members() {
    common::programs::ok_src(
        "type Lvl = \"lo\" | \"mid\";
         function main() { const l: Lvl = \"mid\"; const n = l.length;
           const ls: Lvl[] = [l]; console.log(n, l.toUpperCase(), ls.join(\",\")); }",
    );
}

#[test]
fn bitwise_operators_convert_floats_like_to_int32() {
    common::programs::ok_src(
        "function main() { const a = 41; const q = (a / 13) | 0; const n: number = q + 1; console.log(n); }",
    );
}

#[test]
fn generic_alias_shows_its_parameter_names() {
    let r = err_src(
        r#"type Outcome<T, E> = { status: "ok"; value: T } | { status: "failed"; error: E };
function describe<T, E>(o: Outcome<T, E>): string { return o.missing; }
function main() { }"#,
    );
    assert!(
        r.contains(r#"{ status: "failed"; error: E } | { status: "ok"; value: T }"#),
        "{r}"
    );
    let r = err_src(
        r#"type Outcome<T, E> = { status: "ok"; value: T } | { status: "failed"; error: E };
function describe<A, B>(o: Outcome<B, A>): string { return o.missing; }
function main() { }"#,
    );
    assert!(
        r.contains(r#"{ status: "failed"; error: A } | { status: "ok"; value: B }"#),
        "{r}"
    );
}

#[test]
fn super_runs_exactly_once_before_this() {
    let base = "class A { n: i64; constructor(n: i64) { this.n = n; } }";
    for (ctor, want) in [
        (
            "constructor(c: bool) { if (c) { super(1); } }",
            "must run exactly once on every path",
        ),
        (
            "constructor() { for (const i of [1]) { super(i); } }",
            "must run exactly once on every path",
        ),
        (
            "constructor() { const f = () => super(1); f(); }",
            "cannot be called inside a closure",
        ),
        (
            "constructor() { super(1); super(2); }",
            "is called once, as a statement",
        ),
        (
            "constructor() { super(this.n); }",
            "'super' must be called before accessing 'this'",
        ),
        (
            "constructor() { const k = this.n; super(k); }",
            "'super' must be called before accessing 'this'",
        ),
        (
            "constructor(c: bool) { if (c) { return; } super(1); }",
            "cannot `return` before it calls `super(...)`",
        ),
        ("constructor() {}", "add `super(n);` as the first statement"),
    ] {
        let r = err_src(&format!(
            "{base} class B extends A {{ {ctor} }} function main() {{}}"
        ));
        assert!(r.contains(want), "{ctor}: {r}");
    }
    let r = err_src(
        "class A { n: i64 = 0; } class B extends A { constructor() {} } function main() {}",
    );
    assert!(r.contains("add `super();` as the first statement"), "{r}");
    ok_src(&format!(
        "{base} class B extends A {{ constructor(n: i64) {{ if (n < 0) {{ throw new Error(\"n\"); }} const m = n * 2; super(m); }} }} function main() {{}}"
    ));
    ok_src(&format!(
        "{base} class B extends A {{ constructor(readonly k: i64) {{ const j = k; super(j); }} }} function main() {{}}"
    ));
    // Once in each branch of an `if` / `else`, as TypeScript accepts it.
    ok_src(&format!(
        "{base} class B extends A {{ m: i64 = 1; constructor(c: bool) {{ if (c) {{ super(1); }} else if (!c) {{ super(2); }} else {{ super(3); }} this.m += 1; }} }} function main() {{}}"
    ));
    let r = err_src(&format!(
        "{base} class B extends A {{ constructor(public t: string, c: bool) {{ if (c) {{ super(1); }} else {{ super(2); }} }} }} function main() {{}}"
    ));
    assert_eq!(r.matches("error").count(), 1, "{r}");
    assert!(r.contains("`t` is a parameter property of `B`"), "{r}");
}

#[test]
fn as_types_a_literal_in_the_asserted_context() {
    ok_src("function main() { const xs = [[\"a\", 1]] as [string, u8][]; console.log(xs[0][1]); }");
    ok_src("function main() { const xs = [] as string[]; console.log(xs.length); }");
    let r = err_src("function main() { const xs = [[\"a\", \"b\"]] as [string, u8][]; }");
    assert!(r.contains("mismatched types"), "{r}");
    let r = err_src("class A {} class B {} function main() { const b = new A() as B; }");
    assert!(r.contains("cannot cast `A` as `B`"), "{r}");
}

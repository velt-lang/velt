//! C structs (`declare c struct`, docs/internals/design/c-ffi.md "C structs"): fields in C's
//! order of types C has, and nothing else; in Velt a value, copied and never counted, whose
//! fields are read-only and which compares by content.

mod common;

use common::programs::{err_src, ok_src};
use velt_sema::hir::UseMode;

const GEOMETRY: &str = "declare c struct CGPoint { x: f64; y: f64; }
declare c struct CGSize { width: f64; height: f64; }
declare c struct CGRect { origin: CGPoint; size: CGSize; }";

#[test]
fn c_structs_are_values_built_from_literals() {
    ok_src(&format!(
        "{GEOMETRY}
         declare c struct Mixed {{ a: u8; b: i32; ok: bool; n: isize; r: CGRect; }}
         function moved(r: CGRect, dx: f64): CGRect {{
           return {{ origin: {{ x: r.origin.x + dx, y: r.origin.y }}, size: r.size }};
         }}
         function main() {{
           const r: CGRect = {{ origin: {{ x: 1, y: 2 }}, size: {{ width: 3, height: 4 }} }};
           const s = r;
           const t = moved(s, 10);
           const u = {{ ...t, size: {{ width: 0, height: 0 }} }} as CGRect;
           const rs: CGRect[] = [r, t, u];
           const m: Mixed = {{ a: 7, b: -3, ok: true, n: 0, r: u }};
           console.log(r.size.width, s.origin.x, rs.length, m.r.origin.x);
         }}"
    ));
}

#[test]
fn a_c_struct_is_copy() {
    // Every read of a Copy value copies it: no move, no borrow, nothing counted.
    let p = ok_src(&format!(
        "{GEOMETRY}
         function take(r: CGRect): f64 {{ return r.size.width; }}
         function main() {{
           const r: CGRect = {{ origin: {{ x: 1, y: 2 }}, size: {{ width: 3, height: 4 }} }};
           const s = r;
           const rs: CGRect[] = [r, s];
           console.log(take(r), take(s), rs.length);
         }}"
    ));
    let main = common::fn_named(&p, "main");
    for name in ["r", "s"] {
        let modes = common::hir_walk::uses_of(main, name);
        assert!(
            !modes.is_empty() && modes.iter().all(|m| *m == UseMode::Copy),
            "`{name}`: {modes:?}"
        );
    }
}

#[test]
fn a_c_struct_has_fields_only() {
    let e = err_src(
        "interface Q {}
         declare c struct Bad<T> implements Q {
           o?: i32; d: i32 = 3; static k: i32 = 1; private z: i32;
           m(): void {}
         }
         function main() {}",
    );
    for what in [
        "C struct `Bad` can't have type parameters",
        "C struct `Bad` can't have `implements`",
        "C struct `Bad` can't have methods",
        "C struct `Bad` can't have optional fields",
        "C struct `Bad` can't have field defaults",
        "C struct `Bad` can't have static fields",
        "C struct `Bad` can't have private fields",
    ] {
        assert!(e.contains(what), "missing `{what}`:\n{e}");
    }
}

#[test]
fn a_c_struct_has_fields_of_types_c_has() {
    let e = err_src(
        "declare c struct Bad { s: string; n: number[]; t: [i32, f32]; h: f16; o: i32 | null; ok: i32; }
         function main() {}",
    );
    for field in ["`s`", "`n`", "`t`", "`h`", "`o`"] {
        assert!(
            e.contains(&format!("field {field} of C struct `Bad` has type")),
            "missing {field}:\n{e}"
        );
    }
    assert!(!e.contains("field `ok`"), "{e}");
    assert!(e.contains("other C structs"), "{e}");
}

/// A tuple's storage isn't fixed to C's: lowering counts a tuple type that the program writes
/// in place and copies (boxing/tuples.rs), anywhere in the program, which would make the field
/// a pointer, and an element write would get past the read-only fields. C arrays wait for
/// `T[N]`: a C array field, one written through an element after a copy, and arrays of
/// structs and of arrays are refused at the field.
#[test]
fn c_arrays_wait_for_fixed_size_arrays() {
    let e = err_src(&format!(
        "{GEOMETRY}
         declare c struct R {{ m: [f32, f32, f32]; b: u8; }}
         declare c struct T {{ ps: [CGPoint, CGPoint]; m: [[u8, u8], [u8, u8]]; }}
         const r0: R = {{ m: [1, 2, 3], b: 4 }};
         function unrelated(): f32 {{ let t: [f32, f32, f32] = [1, 2, 3]; let u = t; u[0] = 9; return u[0]; }}
         function main() {{ const a: R = r0; const b = a; a.m[0] = 9; console.log(a.m[0], b.m[0], unrelated()); }}"
    ));
    for field in [
        "`m` of C struct `R`",
        "`ps` of C struct `T`",
        "`m` of C struct `T`",
    ] {
        assert!(
            e.contains(&format!("field {field} is a C array")),
            "missing {field}:\n{e}"
        );
    }
    assert!(e.contains("fixed-size arrays (`T[N]`"), "{e}");
}

/// A field whose type is already an error, or holds one, is reported once.
#[test]
fn an_unknown_field_type_is_reported_once() {
    let e = err_src(
        "declare c struct X { a: [Nope, Nope]; b: Nope; d: Map<Nope, i32>; e: Nope[] | null; } function main() {}",
    );
    assert!(!e.contains("which C doesn't have"), "{e}");
    assert!(!e.contains("is a C array"), "{e}");
    assert!(e.contains("Nope"), "{e}");
}

/// C has enums and opaque types, but neither crosses by value as Velt has them: a Velt enum is
/// an `i64` where C's is usually an `int`, and a `declare c type` exists only behind a pointer.
#[test]
fn enums_and_c_types_by_value_say_what_to_declare() {
    let e = err_src(
        "enum En { A, B }
         declare c type H;
         declare c struct X { e: En; h: H; }
         function main() {}",
    );
    assert!(e.contains("field `e` of C struct `X` has type `En`"), "{e}");
    assert!(
        e.contains("declare the field as the C enum's integer type (`i32`)"),
        "{e}"
    );
    assert!(e.contains("field `h` of C struct `X` has type `H`"), "{e}");
    assert!(e.contains("declare the field `Ptr<T>`"), "{e}");
}

/// A pointer field is C's pointer: `Ptr<T>` and `Ptr<T> | null` are one word, `NULL` as `null`
/// (#3094). `Ptr<T> | null | undefined` is two, and an array of pointers waits for `T[N]`.
#[test]
fn pointer_fields_are_c_pointers() {
    let e = std_diagnostics(
        "import { Ptr } from \"velt/ffi\";
         declare c struct Node { value: i32; next: Ptr<Node> | null; first: Ptr<u8>; ps: [Ptr<u8>, Ptr<u8>]; u: Ptr<u8> | null | undefined; }
         function main() {}",
    );
    for field in ["`next`", "`first`", "`value`"] {
        assert!(
            !e.contains(&format!("field {field} of C struct `Node`")),
            "{field} refused:\n{e}"
        );
    }
    assert!(
        e.contains("field `ps` of C struct `Node` is a C array"),
        "{e}"
    );
    assert!(
        e.contains("field `u` of C struct `Node` has type `Ptr<u8> | null | undefined`"),
        "{e}"
    );
    assert!(e.contains("no room for `undefined` too"), "{e}");
}

/// `src` checked as std code (which may use velt/ffi's raw API); the rendered diagnostics.
fn std_diagnostics(src: &str) -> String {
    let mut l = common::programs::load_src(src);
    let root = l.root;
    l.modules[root].is_std = true;
    let (_, d) = l.check();
    l.render(&d)
}

#[test]
fn a_c_struct_is_never_empty_or_recursive() {
    let e = err_src("declare c struct Empty {} function main() {}");
    assert!(e.contains("C struct `Empty` has no fields"), "{e}");
    assert!(e.contains("`declare c type`"), "{e}");
    let e = err_src("declare c struct Rec { r: Rec; } function main() {}");
    assert!(e.contains("recursive type `Rec` has infinite size"), "{e}");
    assert!(e.contains("a C struct can't hold itself"), "{e}");
    assert!(e.contains("`Ptr<T> | null` field"), "{e}");
}

#[test]
fn a_c_structs_fields_are_read_only() {
    let e = err_src(&format!(
        "{GEOMETRY}
         function main() {{ const p: CGPoint = {{ x: 1, y: 2 }}; p.x = 3; console.log(p.x); }}"
    ));
    assert!(
        e.contains("cannot assign to `x`: it is a readonly field"),
        "{e}"
    );
    assert!(e.contains("make a changed copy (`{ ...v, x: … }`)"), "{e}");
}

/// Every write reached through a C struct's fields is refused, whatever holds the struct and
/// whatever operator writes.
#[test]
fn writes_through_nested_c_structs_are_refused() {
    let e = err_src(&format!(
        "{GEOMETRY}
         const r0: CGRect = {{ origin: {{ x: 1, y: 2 }}, size: {{ width: 3, height: 4 }} }};
         function main() {{
           const a: CGRect = r0;
           let b = a;
           const xs: CGRect[] = [a];
           a.origin.x = 9;
           b.origin.y += 1;
           r0.size.width = 3;
           xs[0].origin.x = 9;
           xs[0].size.height++;
           b.size = {{ width: 0, height: 0 }};
           console.log(a.origin.x, b.origin.x);
         }}"
    ));
    let n = e.matches("it is a readonly field").count();
    assert_eq!(n, 6, "{e}");
    assert_eq!(e.matches("make a changed copy").count(), 6, "{e}");
}

/// A C struct has no identity, so `==` compares its content in lowering (velt_vir same.rs),
/// through options and tuples too; sema accepts it (the results: veltc tests/c_structs.rs).
#[test]
fn c_structs_compare_by_content() {
    ok_src(&format!(
        "{GEOMETRY}
         function pick(p: CGPoint): CGPoint | null {{ return p.x > 0 ? p : null; }}
         function main() {{
           const p: CGPoint = {{ x: 1, y: 2 }};
           const t: [CGPoint, i32] = [p, 1];
           console.log(p == p, p !== p, pick(p) == pick(p), t == t, pick(p) == null);
         }}"
    ));
}

#[test]
fn a_c_struct_is_not_made_with_new() {
    let e = err_src(&format!(
        "{GEOMETRY}
         function main() {{ const p = new CGPoint(); console.log(p.x); }}"
    ));
    assert!(e.contains("`CGPoint` is a struct, not a class"), "{e}");
}

const PTR_MEMORY: &str = "import { Ptr } from \"velt/ffi\";
declare c type H;
declare c struct Inner { tag: i8; data: Ptr<u8>; }
declare c struct Node { x: f32; next: Ptr<Node> | null; inner: Inner; }
declare c struct Plain { x: f64; y: i32; }
function first<T>(p: Ptr<T>): T {
  // SAFETY: a test of the checks only; never run.
  return unsafe { Ptr.read(p, 0) };
}
function main() {}";

/// `src` checked as std code with `opts`; the rendered diagnostics.
fn std_diagnostics_with(src: &str, opts: velt_sema::CheckOptions) -> String {
    let mut l = common::programs::load_src(src);
    let root = l.root;
    l.modules[root].is_std = true;
    let (_, d) = velt_sema::check_with(&l.modules, l.root, opts);
    l.render(&d)
}

/// The elements `lendArray` gives C are numbers or structs of them, whatever the generic code
/// between says: C could write bytes that are no `bool`, pointer or string.
#[test]
fn an_array_lent_to_c_holds_numbers() {
    let lend = |t: &str| {
        std_diagnostics(&format!(
            "import {{ lendArray, lendArrayReadonly, Ptr }} from \"velt/ffi\";
             struct V {{ x: f32; y: f64; }}
             struct Body {{ at: V; id: u32; }}
             struct Pair<T> {{ a: T; b: T; }}
             struct Named {{ at: V; name: string; }}
             struct Maybe {{ x?: f32; }}
             class C {{ x: f32 = 0; }}
             declare c struct P {{ a: i32; }}
             function save<T>(xs: readonly T[]): void {{
               // SAFETY: a test of the checks only; never run.
               unsafe {{ lendArrayReadonly(xs, (_, n) => n) }};
             }}
             function load<T>(xs: T[]): void {{
               // SAFETY: a test of the checks only; never run.
               unsafe {{ lendArray(xs, (_, n) => n) }};
             }}
             export function use(xs: {t}[]): void {{ save(xs); load(xs); }}
             function main() {{}}"
        ))
    };
    for t in ["u8", "f16", "f64", "Body", "Pair<f32>", "Pair<V>", "P"] {
        let e = lend(t);
        assert!(!e.contains("error"), "{t}: {e}");
    }
    for (t, why) in [
        ("string", "a `string` is no number"),
        ("boolean", "a `boolean` is no number"),
        ("Ptr<u8>", "a `Ptr<u8>` is no number"),
        ("Named", "in its field `name`, a `string` is no number"),
        (
            "Pair<boolean>",
            "in its field `a`, a `boolean` is no number",
        ),
        (
            "Maybe",
            "in its field `x`, a `f32 | undefined` is no number",
        ),
        ("C", "a `C` is no `struct`"),
        ("u8[]", "a `u8[]` is no number"),
    ] {
        let e = lend(t);
        let msg = format!("an array of `{t}` can't be lent to C as bytes");
        assert_eq!(e.matches(&msg).count(), 2, "{t}: {e}");
        assert!(e.contains(why), "{t}: {e}");
    }
}

/// `Ptr.read` and `Ptr.write` move a number, `bool`, a C pointer or a C struct (#3094), also
/// through a type parameter.
#[test]
fn ptr_read_and_write_move_what_c_lays_out() {
    let e = std_diagnostics(&format!(
        "{PTR_MEMORY}
         export function use(n: Ptr<Node>, b: Ptr<u8>, pp: Ptr<Ptr<u8> | null>) {{
           // SAFETY: never run.
           const v = unsafe {{ Ptr.read(n, 1) }};
           // SAFETY: never run.
           unsafe {{ Ptr.write(n, 2, {{ ...v, next: n }}) }};
           // SAFETY: never run.
           console.log(unsafe {{ Ptr.read(b, 3) }}, unsafe {{ Ptr.read(pp, 0) }}, first(n).x);
         }}"
    ));
    assert!(!e.contains("error"), "{e}");
}

/// `void` and a `declare c type` have no bytes Velt knows, whether written at the call or
/// reached through a type parameter (reported where it is instantiated).
#[test]
fn ptr_read_refuses_void_and_opaque_types() {
    let e = std_diagnostics(&format!(
        "{PTR_MEMORY}
         export function use(v: Ptr<void>, h: Ptr<H>) {{
           // SAFETY: never run.
           unsafe {{ Ptr.read(v, 0) }};
           // SAFETY: never run.
           unsafe {{ Ptr.write(h, 0, Ptr.read(h, 0)) }};
           first(v);
         }}"
    ));
    assert!(
        e.matches("`Ptr.read` and `Ptr.write` can't move a `void`")
            .count()
            == 2,
        "{e}"
    );
    assert!(e.contains("can't move a `H`"), "{e}");
    assert!(e.contains("read them through a `Ptr<u8>`"), "{e}");
    assert!(e.contains("a `declare c type` is opaque"), "{e}");
}

/// On wasm32, C's pointers, `size_t` and `ssize_t` are 4 bytes and Velt's 8: what holds one isn't
/// C's memory there. A struct of other fields is.
#[test]
fn ptr_read_of_word_sized_fields_is_refused_on_wasm32() {
    let src = format!(
        "{PTR_MEMORY}
         export function use(n: Ptr<Node>, p: Ptr<Plain>, z: Ptr<usize>) {{
           // SAFETY: never run.
           console.log(unsafe {{ Ptr.read(n, 0) }}.x, unsafe {{ Ptr.read(p, 0) }}.x, unsafe {{ Ptr.read(z, 0) }});
         }}"
    );
    let wasm32 = velt_sema::CheckOptions {
        wasm32: true,
        ..Default::default()
    };
    let e = std_diagnostics_with(&src, wasm32);
    assert!(
        e.contains("`Ptr.read` and `Ptr.write` of a `Node` aren't available on wasm32"),
        "{e}"
    );
    assert!(e.contains("of a `usize` aren't available on wasm32"), "{e}");
    assert!(!e.contains("`Plain`"), "{e}");
    assert!(!std_diagnostics(&src).contains("error"));
}

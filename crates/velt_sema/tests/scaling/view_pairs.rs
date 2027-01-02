//! The pairs of an object type converted to `any` and a type an `any` is given or cast to that are looked
//! at for a view (`velt_sema` `view_refusal.rs`, #7611): each type meets the objects with the fields it
//! requires, not every object of the program. With 800 types nine tenths of a check went to the others.

use super::common::programs::{load_src, ok_src};
use super::{assert_linear_counted, check_work};

/// `n` types, each with a class and a literal of its shape held as `any` that become one by `to`.
fn types(n: usize, field: &str, to: impl Fn(usize) -> String) -> String {
    let mut out = String::from("const keep: any[] = [];\n");
    for i in 0..n {
        out += &format!(
            "type W{i} = {{ a{i}{field}; n: number }};\n\
             class C{i} {{ a{i} = 'x'; n = {i}; }}\n\
             function f{i}(x: any): string {{ {} keep.push(x); return String(w.a{i}); }}\n\
             function g{i}(): void {{ const c = new C{i}(); f{i}(c); console.log(c.a{i}); const l: any = \
             {{ a{i}: 'l', n: 1 }}; f{i}(l); console.log(JSON.stringify(l)); }}\n",
            to(i)
        );
    }
    out += "function main() {";
    for i in 0..n {
        out += &format!(" g{i}();");
    }
    out + " }\n"
}

fn linear(program: impl Fn(usize) -> String) {
    let pairs = || [check_work().view_pairs];
    let load = |n| load_src(&program(n));
    assert_linear_counted(&[25, 50, 100], load, ["view_pairs"], pairs, 1.5);
}

#[test]
fn a_type_cast_to_meets_the_objects_with_its_fields() {
    let cast = |i| format!("const w = x as W{i}; w.a{i} = null;");
    linear(|n| types(n, ": string | null", cast));
}

/// (A field written at the type could be added to any object: the other one is.)
#[test]
fn a_type_given_to_meets_the_objects_with_its_fields() {
    let given = |i| format!("const w: W{i} = x; w.n = 2;");
    linear(|n| types(n, ": string | null", given));
}

/// (Cast to: given to without a cast, any object may become one and is looked at.)
#[test]
fn a_type_that_requires_no_field_of_its_own_meets_those_that_share_one() {
    let program = |n: usize| {
        let cast = |i| format!("const w = x as W{i}; console.log(w.a{i});");
        (0..n).fold(types(n, "?: string", cast), |src, i| {
            src.replace(
                &format!("type W{i} = {{ a{i}?: string; n: number }}"),
                &format!("type W{i} = {{ a{i}?: string; b{i}?: number }}"),
            )
        })
    };
    linear(program);
}

/// A chain of `n` types, seen by three classes whose `next` holds anything: any of the three. None is a
/// view at the last type, whose field is deleted, so none is at the others. Each pair is judged once, not
/// at each way to it, of which there are three times as many with each type (#7852).
#[test]
fn what_a_field_that_holds_anything_may_be_is_judged_once() {
    let program = |n: usize| {
        let mut out = String::from("type N0 = { next: any; v: number; d?: number };\n");
        for i in 1..=n {
            let to = i - 1;
            out += &format!("type N{i} = {{ next: N{to}; v: number }};\n");
        }
        for i in 0..3 {
            out += &format!("class C{i} {{ next: any = null; v = {i}; d = 1; c{i} = 1; }}\n");
        }
        out + &format!(
            "function f(x: any): void {{ const w = x as N{n}; w.v = 2; console.log(x.v); }}\n\
             function last(x: any): void {{ const w = x as N0; delete w.d; console.log(x.d); }}\n\
             function main() {{ f(new C0()); f(new C1()); f(new C2()); last({{ next: 1, v: 1, d: 1 }}); }}\n"
        )
    };
    let pairs = || [check_work().view_pairs];
    let load = |n| load_src(&program(n));
    assert_linear_counted(&[3, 6, 12], load, ["view_pairs"], pairs, 1.5);
}

/// Casts of objects that got a field the type requires at another cast: whether the program may see such
/// an object again asks what its generic code casts to, a walk over the whole program. It is made a few
/// times for the check, not once for each type (it was most of a reload in a large app).
#[test]
fn casts_that_add_a_field_ask_once_what_generic_code_casts_to() {
    let _guard = super::serial();
    let walks = |n: usize| {
        let mut src = String::from(
            "function cast<T>(x: unknown): T { return x as T; }\n\
             type One = { one: number };\n\
             const o: any = { one: 1, two: 2 };\n\
             console.log(cast<One>(o).one);\n",
        );
        for i in 0..n {
            src += &format!(
                "type W{i} = {{ a{i}: string; n: number }};\n\
                 function add{i}(x: unknown): void {{ (x as {{ a{i}?: string }}).a{i} = 's'; }}\n\
                 function use{i}(x: unknown): void {{ const w = x as W{i}; w.n = 2; console.log(w.a{i}); }}\n\
                 const l{i} = {{ n: {i}, z{i}: 1 }}; add{i}(l{i}); use{i}(l{i}); console.log(l{i}.n);\n"
            );
        }
        let before = check_work().generic_cast_walks;
        ok_src(&src);
        check_work().generic_cast_walks - before
    };
    let (few, many) = (walks(5), walks(40));
    assert!(few > 0, "nothing asked");
    assert!(many <= few + 2, "{few} walks for 5 types, {many} for 40");
}

/// The sources, the lists and who sees a cast's object ask which types are held as `any`, a walk over the
/// whole program: one look at the views makes it once.
#[test]
fn a_look_at_the_views_asks_once_what_is_held_as_any() {
    let _guard = super::serial();
    let before = check_work();
    ok_src(
        "type L = { length: number; k?: number };\n\
         type W = { a: string; n: number };\n\
         function view<T>(t: T): void { const x: any = { t }; const l = x as { t: T; u?: number }; l.u = 1; console.log(x.u); }\n\
         function list(a: any): void { const l = a as L; console.log(l.length, l); }\n\
         function add(x: unknown): void { (x as { a?: string }).a = 's'; }\n\
         function use(x: unknown): void { const w = x as W; w.n = 2; console.log(w.a); }\n\
         const o = { n: 1, z: 1 }; add(o); use(o); list([1]); view(1); view('s'); console.log(o.n);\n",
    );
    let after = check_work();
    let looks = after.view_looks - before.view_looks;
    let walks = after.look_held_walks - before.look_held_walks;
    assert!(walks > 0, "nothing asked");
    assert!(walks <= looks, "{walks} walks in {looks} looks");
}

/// `n` classes that implement an interface, each with one that extends it, and a cast of a value of the
/// interface.
fn implementers(n: usize) -> String {
    let mut out = String::from("interface Ctx { name: string; run(): number }\n");
    for i in 0..n {
        out += &format!(
            "class B{i} implements Ctx {{ name = \"b\"; run() {{ return {i}; }} }}\n\
             class C{i} extends B{i} {{ wide = {i}; }}\n"
        );
    }
    out + "const c: Ctx = new C0();\n\
           (c as unknown as { tag?: string }).tag = \"t\";\n\
           console.log((c as unknown as { tag?: string }).tag);\n"
}

/// The definitions looked at for each class more: some for each walk over all of them, of which there are
/// as many however many classes there are.
/// (Of a cast of an interface's value, `view_classes.rs` `iface_objects`.)
#[test]
fn the_classes_that_extend_those_are_found_in_one_walk() {
    let _serial = super::serial();
    let steps = || [check_work().class_steps];
    let [few, more] =
        [50, 100].map(|n| super::counted_work(&load_src(&implementers(n)), &steps)[0]);
    assert!(few > 0, "nothing was looked at");
    let each = (more - few) / 50;
    // One walk for each class is more than all of std's definitions (over 10,000).
    assert!(
        each < 1_000,
        "{each} definitions for each class more ({few}, {more})"
    );
}

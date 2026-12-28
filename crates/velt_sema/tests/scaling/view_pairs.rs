//! The pairs of an object type converted to `any` and a type an `any` is given or cast to that are looked
//! at for a view (`velt_sema` `view_refusal.rs`, #7611): each type meets the objects with the fields it
//! requires, not every object of the program. With 800 types nine tenths of a check went to the others.

use super::common::programs::load_src;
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

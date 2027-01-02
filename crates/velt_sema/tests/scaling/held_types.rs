//! What a type can hold, asked for each pair of an object type converted to `any` and a type an
//! `any` is cast to (`velt_sema` `view_refusal.rs`, #5221): in a program that freezes an object,
//! neither may hold a frozen one. Walking each type once per pair it is in took a program of
//! thousands of types more than 15 minutes.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work, counted_work, serial};

/// `n` object types, each holding the one before, all of them converted to `any`, and `n` casts of
/// an `any` to types of their own that hold each other the same way.
fn casts(n: usize) -> String {
    let mut out = String::from("const frozen = Object.freeze({ z: 1 });\n");
    for i in 0..n {
        let (source, view) = match i {
            0 => ("string".to_string(), "string".to_string()),
            _ => (format!("S{}", i - 1), format!("V{}", i - 1)),
        };
        out += &format!(
            "interface S{i} {{ s{i}: number; in{i}: {source} | null; }}\n\
             interface V{i} {{ v{i}?: number; of{i}?: {view}; }}\n\
             function cast{i}(x: any): number {{\n  const v = x as V{i};\n  v.v{i} = {i};\n  \
             return v.v{i} ?? 0;\n}}\n"
        );
    }
    out += "function main() {\n  let sum = frozen.z;\n";
    for i in 0..n {
        out += &format!(
            "  const s{i}: S{i} = {{ s{i}: {i}, in{i}: null }};\n  sum += cast{i}(s{i});\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

#[test]
fn what_types_of_views_hold_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let program = |n| load_src(&casts(n));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}

/// [`casts`] in a program that holds a record of `any`, which may be cast to each of the types: what
/// its parts may be is looked at once for all of them (`Ctx::held_below`).
#[test]
fn what_types_of_records_hold_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let record = "const record: Record<string, any> = { v0: 1 };\n  let sum = cast0(record);";
    let program = |n| load_src(&casts(n).replace("let sum = frozen.z;", record));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}

/// [`casts`] with each object given to a function's parameter without a cast, and an array of them
/// in a field (`velt_sema` `Ctx::given_pairs`, #5908).
fn given(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let within = match i {
            0 => "string".to_string(),
            _ => format!("G{}", i - 1),
        };
        out += &format!(
            "interface G{i} {{ g{i}: number; in{i}?: {within}; rows{i}?: {within}[]; }}\n\
             function take{i}(x: G{i}): void {{ x.g{i} = {i}; }}\n"
        );
    }
    out += "function main() {\n";
    for i in 0..n {
        out += &format!(
            "  const o{i}: any = {{ g{i}: 0, more{i}: 1 }};\n  take{i}(o{i});\n  console.log(o{i}.g{i});\n"
        );
    }
    out + "}\n"
}

#[test]
fn what_types_given_without_a_cast_hold_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let program = |n| load_src(&given(n));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}

/// `n` object types with a field that holds anything, each cast to a type whose field holds an
/// object, and written there.
fn open_fields(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        out += &format!(
            "interface O{i} {{ o{i}: number; any{i}: any; }}\n\
             interface W{i} {{ o{i}: number; any{i}: {{ w{i}: number }}; }}\n\
             function open{i}(x: any): number {{\n  const v = x as W{i};\n  v.o{i} = {i};\n  \
             return v.any{i}.w{i};\n}}\n"
        );
    }
    out += "function main() {\n  let sum = 0;\n";
    for i in 0..n {
        out += &format!(
            "  const s{i}: O{i} = {{ o{i}: 0, any{i}: {{ w{i}: {i} }} }};\n  sum += open{i}(s{i}) + s{i}.o{i};\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

/// The list of the objects held as `any` may take a walk over the whole program: one for each field
/// that holds anything kept a page of sigx, which main built in two minutes, in the check for more
/// than seven.
#[test]
fn the_objects_held_as_any_are_listed_once_for_all_fields() {
    let _serial = serial();
    let lists = |n: usize| {
        let loaded = load_src(&open_fields(n));
        let start = check_work().source_lists;
        let (program, diags) = loaded.check();
        assert!(program.is_some(), "{}", loaded.render(&diags));
        check_work().source_lists - start
    };
    let (small, large) = (lists(5), lists(40));
    assert!(small > 0);
    assert_eq!(small, large, "lists made at 5 and at 40 fields");
}

/// `n` object types, each with a function and the one before, all of them converted to `any`, in a
/// program that stores a function held as `any` as a type and widens that.
fn boxed_functions(n: usize) -> String {
    let mut out = String::from("function box<T>(x: T): any {\n  return x;\n}\n");
    for i in 0..n {
        let within = match i {
            0 => "string".to_string(),
            _ => format!("B{}", i - 1),
        };
        out += &format!("interface B{i} {{ f{i}: (a: B{i}) => void; in{i}: {within} | null; }}\n");
    }
    out += "function main() {\n  const a: any = box(() => 9);\n  const f = a as () => number;\n  \
            const g: (x: number) => number = f;\n  let sum = g(5);\n";
    for i in 0..n {
        out += &format!(
            "  const b{i}: B{i} = {{ f{i}: () => {{}}, in{i}: null }};\n  sum += box(b{i}) === null ? 1 : 0;\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

/// Which functions the program holds as `any` is asked in each check of the bodies: looking into
/// each type once per type that holds it took a tenth of the check of a page of sigx (#5671).
#[test]
fn functions_held_as_any_are_looked_for_once_a_type() {
    let steps = || [check_work().boxed_types];
    let program = |n| load_src(&boxed_functions(n));
    assert_linear_counted(&[25, 50, 100], program, ["boxed_types"], steps, 1.5);
}

/// An object copied into a type with fewer fields, in a program that writes through `any` and
/// converts `n` object types to `any`, each holding the one before.
fn looks(n: usize) -> String {
    let mut out = String::from(
        "interface Wide { a: number; b: number }\ninterface Part { a: number }\n\
         function part(w: Wide): Part { return w; }\n\
         function write(x: any): void { x.a = 2; }\n",
    );
    for i in 0..n {
        let within = match i {
            0 => "string".to_string(),
            _ => format!("L{}", i - 1),
        };
        out += &format!("interface L{i} {{ l{i}: number; in{i}: {within} | null; }}\n");
    }
    out += "function main() {\n  console.log(part({ a: 1, b: 2 }).a);\n";
    for i in 0..n {
        out += &format!("  const l{i}: L{i} = {{ l{i}: {i}, in{i}: null }};\n  write(l{i});\n");
    }
    out + "}\n"
}

/// Whether what became an `any` may be the copy, or its original, is asked of each of those types
/// (`velt_sema` `object_copies`, `Dynamic::holds`): the walk of what each holds took half a second
/// of every full check of sigx's runtime-core (#5671).
#[test]
fn what_a_look_at_a_copy_holds_is_looked_at_once() {
    let steps = || [check_work().held_types];
    let program = |n| load_src(&looks(n));
    assert_linear_counted(&[25, 50, 100], program, ["held_types"], steps, 1.5);
}

/// `n` object types whose values are copied where another one with fewer fields is expected, `n`
/// classes that hold another and are converted to `any`, and a write through an `any` to a key known
/// only at run time, which may be to any of the copies.
fn copies_beside_any(n: usize) -> String {
    let mut out = String::from("function set(o: any, k: string): void {\n  o[k] = 1;\n}\n");
    for i in 0..n {
        out += &format!(
            "interface Few{i} {{ id: string; f{i}: number; }}\n\
             interface More{i} {{ id: string; f{i}: number; g{i}: string; }}\n\
             function take{i}(x: Few{i}): number {{\n  return x.f{i};\n}}\n\
             class Item{i} {{\n  constructor(public label{i}: string) {{}}\n}}\n\
             class List{i} {{\n  items: Item{i}[] = [];\n  size{i} = 0;\n}}\n"
        );
    }
    out += "function main() {\n  let sum = 0;\n";
    for i in 0..n {
        out += &format!(
            "  const m{i}: More{i} = {{ id: \"m\", f{i}: {i}, g{i}: \"g\" }};\n  \
             sum += take{i}(m{i}) + m{i}.g{i}.length;\n  set(new List{i}(), \"size{i}\");\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

/// What each class holds was walked again for each type that is copied, and each type found
/// compared with it: 8 seconds of the check of a program with thousands of types (#7066).
#[test]
fn what_values_made_dynamic_hold_is_walked_once_for_all_copies() {
    let steps = || [check_work().held_types, check_work().related];
    let program = |n| load_src(&copies_beside_any(n));
    let counts = ["held_types", "related"];
    assert_linear_counted(&[50, 100, 200], program, counts, steps, 1.5);
}

/// `n` classes that hide a field, an instance of each spread into an object literal, and `n` classes that
/// hold another and are converted to `any`: which of the literals the program shows is asked of all it
/// makes dynamic.
fn spreads_beside_any(n: usize) -> String {
    let mut out = String::from("function show(o: any): void {\n  console.log(typeof o);\n}\n");
    for i in 0..n {
        out += &format!(
            "class Node{i} {{\n  private hidden{i} = 1;\n  constructor(public name{i}: string) {{}}\n  \
             sum(): number {{\n    return this.hidden{i};\n  }}\n}}\n\
             class Item{i} {{\n  constructor(public label{i}: string) {{}}\n}}\n\
             class List{i} {{\n  items: Item{i}[] = [];\n  size{i} = 0;\n}}\n"
        );
    }
    out += "function main() {\n  let sum = 0;\n";
    for i in 0..n {
        out += &format!(
            "  const n{i} = new Node{i}(\"n\");\n  const c{i} = {{ ...n{i}, more{i}: 2 }};\n  \
             sum += c{i}.more{i} + n{i}.sum();\n  show(new List{i}());\n"
        );
    }
    out + "  console.log(sum);\n}\n"
}

/// What each class holds was walked again for each type a class instance is spread into (#6860).
#[test]
fn what_values_made_dynamic_hold_is_walked_once_for_all_spreads() {
    let steps = || [check_work().held_types, check_work().related];
    let program = |n| load_src(&spreads_beside_any(n));
    let counts = ["held_types", "related"];
    assert_linear_counted(&[50, 100, 200], program, counts, steps, 1.5);
}

/// `n` interfaces, each implemented by a class of its own and held by another that is printed.
fn holders(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        out += &format!(
            "interface Rule{i} {{ apply(n: number): number }}\n\
             class Fixed{i} implements Rule{i} {{\n  constructor(public by: number) {{}}\n  \
             apply(n: number): number {{ return n + this.by; }}\n}}\n\
             class Price{i} {{\n  constructor(public rule: Rule{i}) {{}}\n}}\n"
        );
    }
    out += "function main() {\n";
    for i in 0..n {
        out += &format!(
            "  const any{i}: any = new Fixed{i}({i});\n  console.log(any{i}, new Price{i}(new Fixed{i}({i})));\n"
        );
    }
    out + "}\n"
}

/// What a printed interface value may hold, asked to tell whether a printed object may hold itself
/// (`velt_sema` `body/lazy_std/live_circular.rs`): for each interface, every type put into an `any`
/// was compared with every implementation of the program.
#[test]
fn what_an_interface_holds_is_looked_up() {
    let steps = || [check_work().printed_steps];
    let load = |n| load_src(&holders(n));
    assert_linear_counted(&[20, 40, 80], load, ["steps"], steps, 1.5);
    let _serial = serial();
    assert!(
        counted_work(&load(20), &steps)[0] >= 20,
        "nothing is looked up"
    );
}

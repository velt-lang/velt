//! The hooks that make a record of an `any` (`lazy_std::RECORD_HOOKS`) are checked only for a program
//! that may convert to one (lang_lazy_std.rs has the rest of the code checked on demand).

mod common;

use common::hir_walk::def_id;
use common::programs::ok_src;
use velt_sema::hir::{Def, Program};

/// The names of the unchecked functions of `p`.
fn unchecked(p: &Program) -> Vec<String> {
    let name = |d: &velt_sema::hir::DefId| match p.def(*d) {
        Def::Fn(f) => Some(f.name.clone()),
        _ => None,
    };
    p.unchecked.iter().filter_map(name).collect()
}

fn has_body(p: &Program, f: &str) -> bool {
    matches!(p.def(def_id(p, f)), Def::Fn(f) if f.body.block.value.is_some() || !f.body.block.stmts.is_empty())
}

/// The record conversion hooks (`velt_sema` `lazy_std::RECORD_HOOKS`), loaded as the global a
/// program mentioning `Record` loads.
const RECORD_HOOKS: [&str; 2] = [
    "std/lang/hooks/any_record::anyToRecordAny",
    "std/lang/hooks/any_record::anyToRecord",
];

#[test]
fn the_record_hooks_are_checked_only_for_a_program_that_may_convert_to_a_record() {
    let load = "";
    // A record, and no `any` in the program's code: nothing converts to it.
    let p = ok_src(&format!(
        "{load}function main() {{\n  const r: Record<string, number> = {{ a: 1 }};\n  console.log(r.a);\n}}\n"
    ));
    let names = unchecked(&p);
    for h in RECORD_HOOKS {
        assert!(names.contains(&h.to_string()), "{h} is checked: {names:?}");
    }
    // A record and an `any` that has nothing to do with it, and a record of numbers put into
    // an `any`: still nothing converts to a record.
    let p = ok_src(&format!(
        "{load}function main() {{\n  const r: Record<string, number> = {{ a: 1 }};\n  const x: any = 5;\n  const y: any = r;\n  console.log(r.a, x, y);\n}}\n"
    ));
    let names = unchecked(&p);
    for h in RECORD_HOOKS {
        assert!(
            names.contains(&h.to_string()),
            "{h} is checked with an unrelated any"
        );
    }
    // A type parameter's value in an `any`, in a program that has types with records in them
    // but gives none for the parameter: `new Response` alone has one in its options.
    for body in [
        "const r: Record<string, number> = { a: 1 };\n  log(5);\n  console.log(r.a, new Response(\"a\").status);\n}\nfunction log<T>(x: T) {\n  console.error(\"failed:\", x);",
        // An interface given one that has no default method.
        "const r: Record<string, number> = { a: 1 };\n  log(r.a);\n  console.log(new Held().get().a);\n}\nfunction log<T>(x: T) {\n  console.error(\"failed:\", x);\n}\ninterface Store<T> {\n  get(): T;\n}\nclass Held implements Store<Record<string, number>> {\n  get(): Record<string, number> {\n    return { a: 1 };\n  }",
        "const r: Record<string, number> = { a: 1 };\n  console.log(new Leaf().load(r.a));\n}\nclass Repo<T> {\n  load(x: any): T {\n    return x;\n  }\n}\nclass Leaf extends Repo<number> {",
    ] {
        let names = unchecked(&ok_src(&format!("function main() {{\n  {body}\n}}\n")));
        for h in RECORD_HOOKS {
            assert!(names.contains(&h.to_string()), "{h} is checked: {body}");
        }
    }
    // `any` converted to a record, explicitly; through a member written through `any` (the
    // glue converts it to the field's type); to an object type holding a record.
    for body in [
        "const x: any = { a: 1 };\n  const r = x as Record<string, any>;\n  console.log(r.a);",
        "const n: { props: Record<string, any> } = { props: {} };\n  const h: any = n;\n  h.props = { id: 1 };\n  console.log(n.props.id);",
        "const x: any = { props: { a: 1 } };\n  const n = x as { props: Record<string, number> };\n  console.log(n.props.a);",
        "const n = conv<Record<string, number>>({ a: 1 });\n  console.log(n.a);\n}\nfunction conv<T>(x: any): T {\n  return x;",
        // The type a class gives the one it extends, whose method is called through an interface.
        "const l: Loader = new Leaf();\n  l.load({ a: 1 });\n}\ninterface Loader {\n  load(x: any): void;\n}\nclass Repo<T> {\n  load(x: any): void {\n    keep<T>(x);\n  }\n}\nfunction keep<U>(x: any): U {\n  return x;\n}\nclass Mid<U> extends Repo<{ data: U }> {}\nclass Leaf extends Mid<Record<string, number>> implements Loader {",
        // The type a class gives the interface it implements, whose default method runs with it,
        // called through the interface or a bound (#7134).
        "const s: Store<Record<string, number>> = new Held();\n  console.log(s.get().a);\n}\ninterface Store<T> {\n  raw(): any;\n  get(): T {\n    return this.raw() as T;\n  }\n}\nclass Held implements Store<Record<string, number>> {\n  raw(): any {\n    return { a: 1 };\n  }",
        "console.log(first(new Held()));\n}\nfunction first<S extends Store<Record<string, number>>>(s: S): number {\n  return s.get().a;\n}\ninterface Store<T> {\n  raw(): any;\n  get(): T {\n    return this.raw() as T;\n  }\n}\nclass Held implements Store<Record<string, number>> {\n  raw(): any {\n    return { a: 1 };\n  }",
        // A type whose method takes a record, called through the `any`.
        "console.log(call(new Held()));\n}\nclass Held {\n  put(m: Record<string, number>): number {\n    return m.n;\n  }\n}\nfunction call<T>(x: T): any {\n  const a: any = x;\n  return a.put({ n: 6 });",
        // One only a class that extends the type argument has, or one that implements it; one
        // of a class that extends the one whose `this` goes into the `any`, generic or not.
        "const d: Animal = new Dog();\n  box(d).env = { b: \"2\" };\n}\nfunction box<T>(x: T): any {\n  return x;\n}\nclass Animal {\n  name = \"x\";\n}\nclass Dog extends Animal {\n  env: Record<string, string> = { a: \"1\" };",
        "const d: Named = new Dog();\n  box(d).env = { b: \"2\" };\n}\nfunction box<T>(x: T): any {\n  return x;\n}\ninterface Named {\n  name(): string;\n}\nclass Dog implements Named {\n  env: Record<string, string> = { a: \"1\" };\n  name(): string {\n    return \"d\";\n  }",
        "new Conf(3).raw().env = { b: \"2\" };\n}\nclass Base<T> {\n  constructor(public v: T) {}\n  raw(): any {\n    return this;\n  }\n}\nclass Conf extends Base<number> {\n  env: Record<string, string> = { a: \"1\" };",
        "new Conf().raw().env = { b: \"2\" };\n}\nclass Base {\n  raw(): any {\n    return this;\n  }\n}\nclass Conf extends Base {\n  env: Record<string, string> = { a: \"1\" };",
        // A class found to hold no record before (`no_string_record`), then a type holding it
        // and a record.
        "console.log(new Inner().n);\n  const x: any = { inner: new Inner(), props: { a: 1 } };\n  const n = x as { inner: Inner, props: Record<string, number> };\n  console.log(n.props.a);\n}\nclass Inner {\n  n: number = 1;",
    ] {
        let p = ok_src(&format!("{load}function main() {{\n  {body}\n}}\n"));
        let names = unchecked(&p);
        for h in RECORD_HOOKS {
            assert!(!names.contains(&h.to_string()), "{h} is unchecked: {body}");
            assert!(has_body(&p, h), "{h}: {body}");
        }
    }
}

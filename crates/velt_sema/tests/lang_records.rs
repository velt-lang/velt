//! `Record<K, V>` (docs/internals/design/record.md): key types are checked where the type is
//! resolved and per instantiation of generics; a type-parameter key is treated conservatively;
//! `r.name` on an enum-keyed record passes the enum member with that value.

mod common;

use common::hir_walk::{calls, func};
use common::programs::{err_src, ok_src};
use velt_sema::hir::{Callee, Def, ExprKind};

const RES: &str = "enum Res { Cpu = \"cpu\", Mem = \"mem\" }";

#[test]
fn enum_key_names_pass_the_member_with_that_value() {
    let p = ok_src(&format!(
        "{RES} function main() {{ const r = JSON.parse<Record<Res, i64>>(\"{{}}\");
           r.mem = 1; r.cpu += 1; console.log(r.mem); }}"
    ));
    let mut keyed = 0;
    for (c, args) in calls(func(&p, "main")) {
        let Callee::Def(d, _) = c else { continue };
        let Def::Fn(f) = p.def(*d) else { continue };
        if f.name
            .ends_with(concat!("Record.", velt_common::std_key!(record_at)))
            || f.name
                .ends_with(concat!("Record.", velt_common::std_key!(record_set)))
        {
            assert!(
                matches!(args[1].kind, ExprKind::Variant { .. }),
                "{}: {:?}",
                f.name,
                args[1].kind
            );
            keyed += 1;
        }
    }
    assert_eq!(keyed, 4);
}

#[test]
fn enum_key_names_must_be_values() {
    let e = err_src(&format!(
        "{RES} function main() {{ const r = JSON.parse<Record<Res, i64>>(\"{{}}\");
           console.log(r.Mem); }}"
    ));
    assert!(e.contains("`Res` has no key \"Mem\""), "{e}");
}

#[test]
fn written_key_types_are_checked_where_resolved() {
    for t in ["boolean", "i64", "f64[]"] {
        let e = err_src(&format!(
            "function f(r: Record<{t}, i64>) {{}} function main() {{}}"
        ));
        assert!(
            e.contains(&format!("`{t}` cannot be a `Record` key")),
            "{e}"
        );
    }
    // `bool` is the same type, printed with TypeScript's name.
    let e = err_src("function f(r: Record<bool, i64>) {} function main() {}");
    assert!(e.contains("`boolean` cannot be a `Record` key"), "{e}");
    let e = err_src("function main() { JSON.parse<Record<i64, string>>(\"{}\"); }");
    assert!(e.contains("`i64` cannot be a `Record` key"), "{e}");
}

#[test]
fn generic_keys_are_checked_per_instantiation() {
    let src = "function dec<K>(s: string): Record<K, i64> { return JSON.parse<Record<K, i64>>(s); }
       function via<T>(): number { return Object.keys(dec<T>(\"{}\")).length; }
       class Box<K> { r: Record<K, i64> = dec<K>(\"{}\"); }";
    ok_src(&format!(
        "{src} {RES} function main() {{ via<string>(); via<Res>(); new Box<\"a\" | \"b\">(); }}"
    ));
    let e = err_src(&format!("{src} function main() {{ via<f64>(); }}"));
    assert!(e.contains("`f64` cannot be a `Record` key"), "{e}");
    assert!(e.contains("required because `dec` uses it"), "{e}");
    let e = err_src(&format!("{src} function main() {{ new Box<bool>(); }}"));
    assert!(e.contains("`boolean` cannot be a `Record` key"), "{e}");
}

#[test]
fn type_parameter_keys_cannot_start_empty_or_shrink() {
    for body in [
        "function mk<K>(): Record<K, i64> { return {}; }",
        "function mk<K>(): Record<K, i64> { return new Record<K, i64>(); }",
        "function drop<K>(r: Record<K, i64>, k: K) { delete r[k]; }",
    ] {
        let e = err_src(&format!("{body} function main() {{}}"));
        assert!(e.contains("the key type `K` is a type parameter"), "{e}");
    }
    ok_src(
        "function copy<K>(r: Record<K, i64>): Record<K, i64> { return { ...r }; }
         function get<K>(r: Record<K, i64>, k: K): i64 | undefined { return r[k]; }
         function main() {}",
    );
}

#[test]
fn record_internals_are_not_methods() {
    let e = err_src(
        "function main() { const r: Record<\"a\" | \"b\", i64> = { a: 1, b: 2 };
           r.__delete(\"a\"); }",
    );
    assert!(e.contains("a record has no methods of its own"), "{e}");
    assert!(!e.contains("__"), "{e}");
    assert!(e.contains("delete r[k]"), "{e}");
}

/// The number of shaped record literals `main` builds (`recordShapedNew` calls).
fn shaped_literals(body: &str) -> usize {
    let p = ok_src(&format!(
        "type R = Record<string, i64>;\nfunction main() {{ {body} }}"
    ));
    let shaped = |c: &&Callee| matches!(c, Callee::Def(d, _) if matches!(p.def(*d), Def::Fn(f) if f.name.ends_with("recordShapedNew")));
    calls(func(&p, "main"))
        .iter()
        .filter(|(c, _)| shaped(c))
        .count()
}

#[test]
fn a_literal_whose_variable_gets_other_keys_keeps_its_map() {
    // Written only by its own keys: shaped.
    assert_eq!(
        shaped_literals(
            "const r: R = { a: 1, b: 2, c: 0 }; r.a = 3; r[\"b\"] = 4; console.log(r.a);"
        ),
        1
    );
    // One or two keys: shaped too (a callee that adds a key appends it to the record's own
    // shape, std/lang/hooks/record_shaped.velt); an empty literal keeps its map.
    assert_eq!(
        shaped_literals("const r: R = { a: 1, b: 2 }; console.log(r.a);"),
        1
    );
    assert_eq!(
        shaped_literals("const r: R = { a: 1 }; console.log(r.a);"),
        1
    );
    assert_eq!(shaped_literals("const r: R = {}; console.log(r.a);"), 0);
    for grow in [
        "r.d = 3;",
        "r[\"d\"] = 3;",
        "r.d ??= 3;",
        "delete r.a;",
        "const k = \"a\"; r[k] = 3;",
        "Object.assign(r, JSON.parse<R>(\"{}\"));",
        "const f = () => { r.d = 3; }; f();",
    ] {
        let n = shaped_literals(&format!(
            "const r: R = {{ a: 1, b: 2, c: 0 }}; {grow} console.log(r.a);"
        ));
        assert_eq!(n, 0, "{grow}");
    }
}

/// A record of a type that isn't there gives that type's error where another record is expected,
/// not a stack overflow (#5860).
#[test]
fn a_record_of_a_missing_type_reports_the_type() {
    let take = "function take(values: Record<string, f64>): void {}";
    for (decl, ty) in [
        ("", "Record<string, Missing>"),
        ("", "Record<string, Missing[]>"),
        ("", "Record<string, Missing | null>"),
        ("", "Record<string, Record<string, Missing>>"),
        ("", "Record<string, Missing> | null"),
        ("type M = Record<string, Missing>;", "M"),
    ] {
        for body in [
            "take(many);",
            "const x: Record<string, f64> = many; take(x);",
            "take({ ...many });",
            "const y = many as Record<string, f64>; take(y);",
        ] {
            let src = format!(
                "{take} {decl} function f(many: {ty}): void {{ {body} }} function main() {{}}"
            );
            let errors = err_src(&src);
            let missing = "cannot find type `Missing` in this scope";
            assert_eq!(errors.matches(missing).count(), 1, "{src}: {errors}");
        }
    }
    // Nothing follows from the one that is there.
    let to = "function take(values: Record<string, Missing>): void {}
        function f(many: Record<string, f64>): void { take(many); } function main() {}";
    let errors = err_src(to);
    assert_eq!(errors.matches("error:").count(), 1, "{errors}");
}

/// A program that writes a `Meta` through `any` after giving a copy of it as a
/// `Record<string, string | boolean | undefined>` straight to `f`, whose parameter `obj` is used
/// by `body`: the copy is accepted only when `f` only reads it.
fn copy_given_to(body: &str) -> String {
    format!(
        "interface Meta {{ name?: string; [key: string]: string | undefined; }}
         function f(obj: Record<string, string | boolean | undefined>): string {{ {body} }}
         function main() {{
             const ctx: any = {{ metas: [] }};
             const m: Meta = {{ name: \"a\", content: \"b\" }};
             ctx.metas.push(m);
             console.log(f(m), m.name);
             ctx.metas[0].name = \"c\";
         }}"
    )
}

#[test]
fn a_record_copy_given_to_a_callee_that_only_reads_it_is_accepted() {
    // Each of these reads goes through std's `Record`, whose map is made at its first write: the
    // reads test it for `null` (a read of the record), then read it narrowed.
    for body in [
        "let s = \"\"; for (const k in obj) s += k; return s;",
        "return Object.entries(obj).map(([k, v]) => k + \"=\" + String(v)).join(\" \");",
        "return Object.keys(obj).join(\",\");",
        "return Object.values(obj).join(\",\");",
        "return String(obj[\"name\"] ?? \"none\");",
        "return (\"name\" in obj) ? \"has\" : \"not\";",
        "const k: string = \"na\" + \"me\"; return String(k in obj);",
        "return String(Object.hasOwn(obj, \"name\"));",
    ] {
        ok_src(&copy_given_to(body));
    }
}

/// A write of a value the record can hold reaches it (a view, `lang_record_call_writes`); of another
/// it is refused.
#[test]
fn a_record_given_to_a_callee_that_writes_another_kind_into_it_is_refused() {
    ok_src(&copy_given_to("obj[\"name\"] = \"b\"; return \"\";"));
    let e = err_src(&copy_given_to("obj[\"name\"] = true; return \"\";"));
    assert!(e.contains("which a `Meta` cannot hold"), "{e}");
}

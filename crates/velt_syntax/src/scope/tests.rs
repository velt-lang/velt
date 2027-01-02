use super::{free_in_expr, free_values, own_name_of, taken_from_around};
use crate::parse_ts_file;
use velt_common::FileId;

/// The byte offsets of the free references to `__DEV__` in `src`.
fn free(src: &str) -> Vec<u32> {
    let (module, diags) = parse_ts_file(FileId(0), src);
    assert!(diags.is_empty(), "{diags:?}");
    free_values(&module, &|n| n == "__DEV__")
        .iter()
        .map(|id| id.span.lo)
        .collect()
}

fn at(src: &str, needle: &str) -> u32 {
    src.find(needle).expect("needle") as u32
}

#[test]
fn declarations_in_scope_hide_the_name() {
    let src = "function f(__DEV__: boolean): boolean { return __DEV__; }\n\
                   function g(): boolean { const __DEV__ = true; return __DEV__; }\n\
                   function h(): void { for (const __DEV__ of [1, 2]) { console.log(__DEV__); } }\n\
                   function k(): void { try { } catch (__DEV__) { console.log(__DEV__); } }\n\
                   function l(): void { for (let __DEV__ = 0; __DEV__ < 1; __DEV__++) {} }\n\
                   const m = (__DEV__: number): number => __DEV__;\n\
                   const n = ({ __DEV__ }: { __DEV__: number }): number => __DEV__;\n\
                   function o(): void { { function __DEV__(): void {} } }\n";
    assert_eq!(free(src), Vec::<u32>::new());
}

#[test]
fn free_uses_are_found_in_every_position() {
    let src = "const a = __DEV__;\nconst o = { __DEV__ };\n\
                   function f(x: boolean = __DEV__): boolean { if (x) { return !__DEV__; } return x; }\n\
                   class C { v: boolean = __DEV__; }\n";
    let lo = |n: usize| {
        src.match_indices("__DEV__")
            .nth(n)
            .map(|(i, _)| i as u32)
            .unwrap()
    };
    assert_eq!(free(src), [lo(0), lo(1), lo(2), lo(3), lo(4)]);
}

#[test]
fn type_queries_refer_as_expressions_do() {
    // #1091 re-check: `typeof __DEV__` in a type names the constant.
    let src = "const v: typeof __DEV__ = true;\n\
                   function f(x: typeof __DEV__): typeof __DEV__ { return x; }\n\
                   function g(__DEV__: string): void { const s: typeof __DEV__ = __DEV__; }\n\
                   type T = { a: typeof __DEV__ };\n";
    let lo = |n: usize| {
        src.match_indices("__DEV__")
            .nth(n)
            .map(|(i, _)| i as u32)
            .unwrap()
    };
    assert_eq!(free(src), [lo(0), lo(1), lo(2), lo(6)]);
}

#[test]
fn type_queries_in_type_level_forms_are_found() {
    // Conditional, mapped and template literal types (#934): `infer X` and a mapped type's
    // key bind type names, not values.
    let src = "type A<T> = T extends typeof __DEV__ ? T : never;
                   type B<T> = T extends { v: infer X } ? [X, typeof __DEV__] : typeof __DEV__;
                   type C = { [K in \"a\" as `p${K}`]: typeof __DEV__ };
                   type D = `x${typeof __DEV__}`;
";
    let lo = |n: usize| {
        src.match_indices("__DEV__")
            .nth(n)
            .map(|(i, _)| i as u32)
            .unwrap()
    };
    assert_eq!(free(src), [lo(0), lo(1), lo(2), lo(3), lo(4)]);
}

#[test]
fn imports_and_top_level_declarations_bind_the_whole_module() {
    let src =
        "import { __DEV__ } from \"./e\";\nexport function f(): boolean { return __DEV__; }\n";
    assert_eq!(free(src), Vec::<u32>::new());
    let src =
        "export function f(): boolean { return __DEV__; }\nexport function __DEV__(): void {}\n";
    assert_eq!(free(src), Vec::<u32>::new());
    // A sibling scope's declaration does not hide it.
    let src =
        "function f(): void { const __DEV__ = 1; }\nfunction g(): boolean { return __DEV__; }\n";
    assert_eq!(free(src), [at(src, "__DEV__; }")]);
}

/// An arrow's free names: what it uses from around it, not its parameters or the locals
/// it or an arrow nested in it declares, wherever they are used before their declaration
/// in a sibling block.
#[test]
fn free_names_of_an_arrow() {
    let src = "const f = (x) => { const u = a; { const b = 1; } \
                   const g = (y) => { const v = b + y + u; return { c, d: v }; }; return x; };\n";
    let (module, diags) = parse_ts_file(FileId(0), src);
    assert!(diags.is_empty(), "{diags:?}");
    let crate::ast::ItemKind::Var(v) = &module.items[0].kind else {
        panic!("not a const: {:?}", module.items[0]);
    };
    let arrow = v.init.as_ref().expect("an initializer");
    let names: Vec<&str> = free_in_expr(arrow).iter().map(|id| &id.name[..]).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn the_editor_asks_also_about_keys_and_type_arguments_of_new() {
    let source = "const k = 'x'; function f(k: string) { return { [k]: 1 }; }
const v = new Set<typeof k>();";
    let (module, diags) = parse_ts_file(FileId(0), source);
    assert!(diags.is_empty(), "{diags:?}");
    let (uses, _) = super::uses(&module);
    let at = |s: &str| source.find(s).unwrap() as u32;
    let places: Vec<_> = uses
        .iter()
        .filter_map(|(id, d)| Some((id.span.lo, d.as_ref()?.span.lo)))
        .collect();
    assert_eq!(places, [(at("k]"), at("k:")), (at("k>"), at("k ="))]);
    // The editor's extra lookups do not add free names to a build.
    assert!(free("const x = { [__DEV__]: 1 }; new Set<typeof __DEV__>();").is_empty());
}

/// The variables that nested declarations use from around them, each with those declarations.
#[test]
fn variables_taken_by_nested_declarations() {
    let taken = |body: &str| -> Vec<String> {
        let src = format!("const a = 0;\nfunction outer(a: number) {{ {body} }}\n");
        let (module, diags) = parse_ts_file(FileId(0), &src);
        assert!(diags.is_empty(), "{diags:?}");
        let list = taken_from_around(&module);
        (list.iter())
            .map(|t| {
                let by: Vec<&str> = t.by.iter().map(|id| &id.name[..]).collect();
                format!("{} {}", t.name, by.join("."))
            })
            .collect()
    };
    for (body, uses) in [
        ("function f() { return a; }", &["a f"][..]),
        (
            "class C { x = a; constructor() { a; } m() { return { a }; } }",
            &["a C", "a C", "a C"],
        ),
        (
            "function f() { class C { m(n = a) { return n; } } }",
            &["a f.C"],
        ),
        (
            "function f() { const b = 1; class C { m() { return b; } } }",
            &["b C"],
        ),
        (
            "const b = 1; if (a) { function f<T>(x: T) { return () => b; } }",
            &["b f"],
        ),
        (
            "for (const b of [1]) { function f() { return b; } }",
            &["b f"],
        ),
        ("try {} catch (b) { function f() { return b; } }", &["b f"]),
        ("const C = a; function f() { return new C(); }", &["C f"]),
        ("class C { m() { return { [a]: 1 }; } }", &["a C"]),
        (
            "class C { [a] = 1; static [a] = 2; [a]() {} [Symbol.iterator]() {} }",
            &["a C", "a C", "a C"],
        ),
        ("enum E { b = a }", &["a E"]),
        ("enum E { a = 1, b = a + 1 }", &[]),
        // Not a nested declaration's, a nearer one, a declaration, a neighbour's, the module's.
        ("const f = () => a; return { m() { return a; } };", &[]),
        ("function f(a: number) { return a; }", &[]),
        ("function f() { const a = 1; return a; }", &[]),
        (
            "function b() {} class D {} function f() { b(); return new D(); }",
            &[],
        ),
        ("{ const b = 1; } { function f() { return b; } }", &[]),
        ("function f(x: typeof a) { return outer; }", &[]),
    ] {
        assert_eq!(taken(body), uses, "{body}");
    }
}

/// Where a function expression names itself, and where a nearer declaration has the name.
#[test]
fn own_names_of_function_expressions() {
    let own = |text: &str| -> Option<u32> {
        let (module, diags) = parse_ts_file(FileId(0), &format!("const x = {text};"));
        assert!(diags.is_empty(), "{diags:?}");
        let crate::ast::ItemKind::Var(v) = &module.items[0].kind else {
            panic!("not a const: {:?}", module.items[0]);
        };
        match &v.init.as_ref().expect("an initializer").kind {
            crate::ast::ExprKind::Function(f) => own_name_of(f).map(|id| id.span.lo - 10),
            // The parser gives an arrow for one that doesn't.
            _ => None,
        }
    };
    for (text, at) in [
        ("function f(n: number) { return f(n); }", 31),
        ("function f(n: number, d = f) {}", 0),
        ("function f(n: number, d: any = f) {}", 31),
        ("function f() { return { f }; }", 24),
        ("function f() { return () => { class C { x = f; } }; }", 44),
        ("function f(n: typeof f) {}", 21),
        ("function* f() { yield f; }", 22),
        ("function f() { return { [f.name]: 1 }; }", 25),
        ("async function f() { { const f = 1; } f; }", 38),
    ] {
        let (_, diags) = parse_ts_file(FileId(0), &format!("const x = {text};"));
        match at {
            // A default without a written type.
            0 => assert_eq!(diags.len(), 1, "{text}"),
            _ => assert_eq!(own(text), Some(at), "{text}"),
        }
    }
    for text in [
        "function f() { return 1; }",
        "function f(f: number) { return f; }",
        "function f({ f }: any) { return f; }",
        "function f() { const [f] = [1]; return f; }",
        "function f() { try {} catch (f) { f; } }",
        "function f() { for (const f of [1]) f; }",
        "function f() { function f() {} f(); }",
        "function f(o: any) { return o.f; }",
        "function* f(f: number) { yield f; }",
    ] {
        assert_eq!(own(text), None, "{text}");
    }
}

//! What is written for each kind of thing that goes or is written anew. The texts expected were
//! compared with Node 22's own type stripping and with TypeScript 5.9 (`corpus.mjs` does that for
//! any files).

use velt_common::FileId;
use velt_js::{written, How, Tsx, Written};
use velt_syntax::ast::Lit;
use velt_syntax::{parse_with, ParseOptions};

fn write(source: &str, tsx: Tsx) -> Result<Written, Vec<String>> {
    let options = ParseOptions {
        tsx: true,
        for_js: true,
        ..Default::default()
    };
    let parsed = parse_with(FileId(0), source, &options);
    let errors: Vec<_> = parsed.diags.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{source}\n{errors:?}");
    let how = How {
        tsx,
        specifier: &|s| s.replace("./", "/assets/"),
        small: None,
    };
    written(&parsed.module, source, &how).map_err(|ds| ds.into_iter().map(|d| d.message).collect())
}

fn js(source: &str) -> String {
    write(source, Tsx::Calls("ui/jsx-runtime"))
        .expect("JavaScript")
        .text
}

/// Only what is expected stays (white space may be wider than written there), at its place.
#[track_caller]
fn strips(source: &str, expected: &str) {
    let out = js(source);
    let words = |t: &str| -> Vec<String> {
        let lines = t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>());
        lines.map(|l| l.join(" ")).collect()
    };
    assert_eq!(words(&out), words(expected), "{source}\n{out}");
    assert_eq!(out.len(), source.len(), "{source}\n{out}");
    for (was, is) in source.chars().zip(out.chars()) {
        // Only a `;`, a `(` or a `)` may stand where something else did.
        assert!(is == was || " ;()".contains(is), "{source}\n{out}");
    }
}

#[test]
fn annotations_go_and_what_stays_keeps_its_place() {
    strips("let a: number = 1, b!: string;", "let a  = 1, b ;");
    strips(
        "const { p = (q: string) => q }: { p: any } = o;",
        "const { p = (q ) => q }  = o;",
    );
    strips(
        "function f<T extends { a: (x: 1) => 2 }>(x?: T, ...r: T[]): x is string { return x!; }",
        "function f (x , ...r )  { return x ; }",
    );
    strips(
        "g(a as any as B, b satisfies C, new Map<K, V<K>>(), h<A>(1));",
        "g(a , b , new Map (), h (1));",
    );
    strips(
        "try { f(); } catch (e: unknown) { g(e); }",
        "try { f(); } catch (e ) { g(e); }",
    );
    // A `>` of `=>`, a bracket in a string and a comment end nothing.
    strips(
        "const f = (a: \")\" /* ) */, b: () => void): (() => void) => b;",
        "const f = (a  /* ) */, b )  => b;",
    );
}

#[test]
fn a_this_parameter_goes_with_its_type() {
    strips(
        "const o = { m(\n  this: { a: number },\n  { x }: P\n) { return x; }, n(this: any) {} };",
        "const o = { m(\n \n  { x } \n) { return x; }, n( ) {} };",
    );
    strips(
        "function f(this: Map<string, 1>, x: number): void {}",
        "function f(  x )  {}",
    );
}

#[test]
fn a_type_over_lines_joins_nothing_it_kept_apart() {
    // No line break before `=>`, nor after `async` or `return`.
    strips("const f = (a): A<\n  B> => a;", "const f = (a \n ) => a;");
    strips(
        "const f = async <\n  T,>(a) => a;",
        "const f = async ( \n a) => a;",
    );
    // `x as T` ends a statement where `x` would be called by the next line.
    strips("a = x as T\n(b)()", "a = x; \n(b)()");
    strips("a = x as T\n+ 1", "a = x \n+ 1");
    strips("f()\ntype A = 1\n[1].at(0)", "f()\n; \n[1].at(0)");
}

#[test]
fn declarations_of_types_go() {
    strips("type A = 1;\nf();", "\nf();");
    strips("interface A { x: 1 }\nf();", " \nf();");
    strips("declare const A: string;\nf();", " ;\nf();");
    strips("f();\nexport declare const A: B", "f();\n ");
    strips(
        "export default function f(a: 1): 1;\nexport default function f(a: 2): 2;\nexport default function f(a: any) {}",
        " ;\n ;\nexport default function f(a ) {}",
    );
}

/// The statements of a module are one function in the tree, and a declaration between two of them is none of its.
#[test]
fn declarations_between_statements_go() {
    for declares in [
        "declare const d: any;",
        "declare let e: number, f: string;",
        "declare var g: { x: number; y: string };",
        "export declare const h: (x: number) => void;",
        "declare function over(x: number): void;",
        "declare namespace N { type Q = 1; }",
        "declare global { var W: number; }",
        "interface I { x: number }",
        "type T = { y: 1 };",
        "export type U = 1;",
        "import type { Z } from \"./z\";",
    ] {
        for (before, after) in [
            ("const a = 1;", "f(a);"),
            ("f();", "const b = 2;"),
            ("if (x) { f(); }", "x = 1;"),
        ] {
            let out = js(&format!("{before}\n{declares}\n{after}"));
            let lines: Vec<&str> = out.lines().map(str::trim).collect();
            assert!(
                matches!(lines[..], [b, "" | ";", a] if b == before && a == after),
                "{declares}\n{out}"
            );
        }
    }
    // Without a `;`, before a line that would go on with the one before, and what only looks like one.
    strips(
        "const a = 1\ndeclare const d: any\n[a].at(0);",
        "const a = 1\n;\n[a].at(0);",
    );
    strips(
        "f();\n// declare const c: any;\nconst s = \"declare const d: any;\";\ng();",
        "f();\n// declare const c: any;\nconst s = \"declare const d: any;\";\ng();",
    );
}

#[test]
fn classes() {
    strips(
        "export abstract class A<T> extends B<T> implements C, D<T> {}",
        "export  class A  extends B  {}",
    );
    strips(
        "class A {\n  private static readonly a?: B = 1;\n  declare b: 1;\n  c!: 1;\n  readonly = 2;\n}",
        "class A {\n static a  = 1;\n ;\n  c ;\n  readonly = 2;\n}",
    );
    strips(
        "class A { private f(a: 1): 1; private f(a: any): any {} }",
        "class A {  ;  f(a )  {} }",
    );
    strips(
        "class A { x = 1\n  private constructor(a: B) {} }",
        "class A { x = 1\n constructor(a ) {} }",
    );
    strips(
        "const A = class<T> extends B<T> { m?(a: T) {} };",
        "const A = class extends B { m (a ) {} };",
    );
    // A field named so would be a getter.
    strips("class A { get: B\n  x() {} }", "class A { get;\n x() {} }");
    // A `;` where the member before would go on.
    strips(
        "abstract class A {\n  a = b\n  abstract c(): void\n  *d() {} }",
        " class A {\n  a = b\n  ; \n  *d() {} }",
    );
}

#[test]
fn parameter_properties_are_fields_stored_first() {
    assert_eq!(
        js("class A { b = 1; constructor(private readonly a: number) { f(); } }"),
        "class A { a; b = 1; constructor(                 a        ) { this.a = a; f(); } }"
    );
    assert_eq!(
        js("class A extends B { constructor(public a = 1) { f(); super()\n f(); } }"),
        "class A extends B { a; constructor(       a = 1) { f(); super(); this.a = a;\n f(); } }"
    );
}

#[test]
fn enums_find_a_number_s_name_too() {
    assert_eq!(
        js("export enum E {\n  A,\n  B = 4, C,\n  D = \"d\",\n  F = A | B,\n}\nf();"),
        "export var E = {}; E[E[\"A\"] = 0] = \"A\"; E[E[\"B\"] = 4] = \"B\"; \
         E[E[\"C\"] = E[\"B\"] + 1] = \"C\"; E[\"D\"] = \"d\"; E[E[\"F\"] = E.A | E.B] = \"F\";\
         \n\n\n\n\n\nf();"
    );
}

#[test]
fn an_enum_s_texts_and_its_second_part() {
    assert_eq!(
        js("const c = \"c\"; enum E { A = \"a\" + \"b\", B = A, C = (c) }"),
        "const c = \"c\"; var E = {}; E[\"A\"] = \"a\" + \"b\"; E[\"B\"] = E.A; E[\"C\"] = (c);"
    );
    assert_eq!(
        js("export enum E { A }\nexport enum E { B = 1 }\n{ enum E { C } }"),
        "export var E = {}; E[E[\"A\"] = 0] = \"A\";\n E[E[\"B\"] = 1] = \"B\";\n\
         { let E = {}; E[E[\"C\"] = 0] = \"C\"; }"
    );
}

#[test]
fn imports_only_of_types_go() {
    strips(
        "import { A, B } from \"m\";\nexport type { A };\nexport { type B };",
        "\n\n ",
    );
    strips(
        "import A, { type B, C, D as E } from \"m\";\nlet x: C = E;",
        "import {  D as E } from \"m\";\nlet x  = E;",
    );
    strips("import { A } from \"m\";\nlet x: typeof A;", " \nlet x ;");
    strips(
        "import A, * as B from \"m\";\nA();",
        "import A  from \"m\";\nA();",
    );
    strips("import \"m\";", "import \"m\";");
    // A name of its own hides the import; `export` uses one.
    strips("import { a } from \"m\";\nf((a) => a);", " \nf((a) => a);");
    strips(
        "import { a } from \"m\";\ninterface I {}\nexport { a, I };",
        "import { a } from \"m\";\n \nexport { a,   };",
    );
    strips(
        "import { a } from \"m\";\nexport default a;",
        "import { a } from \"m\";\nexport default a;",
    );
}

#[test]
fn specifiers_are_the_caller_s() {
    assert_eq!(
        js("import a from './a';\nexport * from \"b\";\nexport { c } from \"./c\"; a();"),
        "import a from \"/assets/a\";\nexport * from \"b\";\nexport { c } from \"/assets/c\"; a();"
    );
}

#[test]
fn what_only_javascript_has() {
    assert_eq!(
        js("const p = import('./page'), n: bigint = 10n; import(p + \"./x\");"),
        "const p = import(\"/assets/page\"), n         = 10n; import(p + \"./x\");"
    );
    strips(
        "f(class<T> extends B<T> { a!: T }, class C implements D {});",
        "f(class extends B { a }, class C {});",
    );
    strips(
        "f(new (a as any).b[c!](d as E), new (g())!.h);",
        "f(new (a ).b[c ](d ), new (g()) .h);",
    );
    strips(
        "#!/usr/bin/env node\nlet a: 1;",
        "#!/usr/bin/env node\nlet a ;",
    );
}

#[test]
fn import_meta_stands_as_it_is() {
    strips(
        "f(a ? import.meta : b, import.meta.url as string);",
        "f(a ? import.meta : b, import.meta.url );",
    );
}

#[test]
fn a_defined_name_is_its_value() {
    let defines = [
        ("__DEV__", Lit::Bool(false)),
        ("__NAME__", Lit::Str("a\"b".into())),
        (
            "__N__",
            Lit::Int {
                value: 5u128.into(),
                suffix: None,
            },
        ),
    ];
    let defines = defines.map(|(n, l)| (n.to_string(), l)).into();
    let source =
        "f(__DEV__, { __NAME__ }, (__DEV__) => __DEV__, true, null, __N__, __N__.toFixed());";
    let options = ParseOptions {
        defines: Some(&defines),
        ..Default::default()
    };
    let module = parse_with(FileId(0), source, &options).module;
    let how = How {
        tsx: Tsx::Calls(""),
        specifier: &|s| s.to_string(),
        small: None,
    };
    let out = written(&module, source, &how).expect("JavaScript").text;
    let expected =
        "f(false, { __NAME__: \"a\\\"b\" }, (__DEV__) => __DEV__, true, null, 5, (5).toFixed());";
    assert_eq!(out, expected);
}

const PAGE: &str = "import { Row } from \"./row\";
export const Page = (p: P) => <main class=\"a\" id={p.id as string}>
  Hello &amp; {p.name}
  <Row {...p.row} key={1}><b/>{(p.a, p.b)}</Row>
  <><i onClick={() => go(p!)}>{`n ${p.n}`}</i></>
</main>;
";

#[test]
fn tsx_as_calls() {
    let head =
        "import { jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment } from \"ui/jsx-runtime\"; ";
    assert_eq!(
        js(PAGE),
        format!(
            "{head}import {{ Row }} from \"/assets/row\";
export const Page = (p   ) => _jsxs(\"main\", {{ \"class\": \"a\", \"id\": p.id          , \
             children: [\"Hello & \", p.name, _jsxs(Row, {{ ...p.row, children: [_jsx(\"b\", {{}}), \
             (p.a, p.b)] }}, 1), _jsx(_Fragment, {{ children: _jsx(\"i\", {{ \"onClick\": () => go(p ), \
             children: `n ${{p.n}}` }}) }})] }})\n\n\n\n;\n"
        )
    );
}

#[test]
fn tsx_as_shapes() {
    let out = write(PAGE, Tsx::Shapes("ui/block"))
        .expect("JavaScript")
        .text;
    let shape = "const _shape1 = _template([\"main\", { \"class\": \"a\" }, [[\"id\", 0]], \
                 [\"Hello & \", 1, 2, [\"i\", {  }, [[\"onClick\", 3]], [4]]]], [2, 0, 0, 3, 1]); ";
    assert!(out.contains(shape), "{out}");
    let page = "_block(_shape1, [p.id          , p.name, _child(Row, { ..._spread(p.row), \
                children: [_shape0.still, (p.a, p.b)] }, 1), () => go(p ), `n ${p.n}`])";
    assert!(out.contains(page), "{out}");
    assert_eq!(out.lines().count(), PAGE.lines().count());
}

#[test]
fn the_attributes_beside_a_spread_are_one_value() {
    // What stands later wins, a handler too; a model is a value of its own, after it, and a key is none.
    let source = "f(<input key={k} b=\"1\" model={m} {...p as any} onInput={go} c={2} {...q} d/>);";
    let out = write(source, Tsx::Shapes("ui")).expect("JavaScript").text;
    let shape = "_template([\"input\", {  }, [[\"...\", 0], [\"model\", 1]], []], [6, 4], \
                 { 4: _model, 6: _attributes }); ";
    assert!(out.contains(shape), "{out}");
    let values =
        "f(_block(_shape0, [{ \"b\": \"1\", ..._spread(p       ), \"onInput\": go, \"c\": 2, \
                  ..._spread(q), \"d\": true }, m], k));";
    assert!(out.ends_with(values), "{out}");
}

/// On both sides of the spread, and in the order in which they stand.
#[test]
fn a_handler_beside_a_spread_is_taken_and_run_in_its_place() {
    let text = |source: &str| write(source, Tsx::Shapes("ui")).expect("JavaScript").text;
    let out = text("f(<b onClick={h()} {...p()}/>);");
    assert!(
        out.ends_with("[{ \"onClick\": h(), ..._spread(p()) }]));"),
        "{out}"
    );
    let out = text("f(<b {...p()} onClick={h()}/>);");
    assert!(
        out.ends_with("[{ ..._spread(p()), \"onClick\": h() }]));"),
        "{out}"
    );
    let out = text("f(<b onClick={h()} id={i()}/>);");
    assert!(
        out.contains("[[\"onClick\", 0], [\"id\", 1]], []], [3, 2]);"),
        "{out}"
    );
}

#[test]
fn a_style_is_a_kind_of_its_own_when_it_is_an_expression() {
    let text = |source: &str| write(source, Tsx::Shapes("ui")).expect("JavaScript").text;
    let out = text("f(<a style={s} id={i}/>);");
    assert!(
        out.contains("[[\"style\", 0], [\"id\", 1]], []], [5, 2], { 5: _style });"),
        "{out}"
    );
    let out = text("f(<a style=\"color: red\"/>);");
    assert!(
        out.contains("{ \"style\": \"color: red\" }, [], []], []);"),
        "{out}"
    );
}

#[test]
fn only_what_is_called_is_imported() {
    let head = |source: &str| {
        let out = write(source, Tsx::Shapes("ui")).expect("JavaScript").text;
        out.split(" from ").next().unwrap_or_default().to_string()
    };
    let two = "import { block as _block, template as _template }";
    assert_eq!(head("f(<a b={1}/>);"), two);
    // An input's model is given to its template.
    let source = "f(<input model={m}/>);";
    assert!(head(source).contains("model as _model"));
    let out = write(source, Tsx::Shapes("ui")).expect("JavaScript").text;
    assert!(out.contains("[4], { 4: _model })"), "{out}");
}

#[test]
fn what_is_still_imported() {
    let source = "import { a, type B, c as d } from \"m\";\nimport * as n from \"n\";\n\
                  import { T } from \"t\";\nexport { e as f } from \"e\";\nexport * from \"s\";\n\
                  let x: T = a(d, n);";
    let out = write(source, Tsx::Calls("ui")).expect("JavaScript");
    let names = |i: &velt_js::Imported| {
        let names: Vec<&str> = i.names.iter().map(|n| n.0.as_str()).collect();
        format!("{}: {}", i.from, names.join(" "))
    };
    let all: Vec<String> = out.imports.iter().map(names).collect();
    assert_eq!(all, ["m: a c", "n: ", "e: e", "s: "]);
    for (name, span) in out.imports.iter().flat_map(|i| &i.names) {
        assert_eq!(&source[span.lo as usize..span.hi as usize], name);
    }
}

#[test]
fn names_tsx_adds_are_new_ones() {
    let out = js("const _jsx = 1; f(<a/>);");
    assert!(
        out.contains("{ jsx as __jsx }") && out.ends_with("const _jsx = 1; f(__jsx(\"a\", {}));")
    );
}

#[test]
fn the_map_finds_every_name() {
    let out = write(PAGE, Tsx::Calls("ui/jsx-runtime")).expect("JavaScript");
    for name in [
        "Page", "p.name", "p.row", "p.a", "p.b", "go", "p.n}", "p.id",
    ] {
        let at = out.text.find(name).expect(name) as u32;
        let from = out.map.source_of(at).expect(name) as usize;
        assert!(PAGE[from..].starts_with(name), "{name}: {}", &PAGE[from..]);
    }
    let map = out.map.to_json("page.tsx", PAGE, &out.text);
    assert!(
        map.starts_with("{\"version\":3,\"sources\":[\"page.tsx\"],"),
        "{map}"
    );
}

#[test]
fn what_javascript_lacks_is_an_error() {
    for (source, message) in [
        (
            "struct A { x: f64; }",
            "a `struct` has no form in JavaScript",
        ),
        (
            "extend string { f() {} }",
            "an `extend` block has no form in JavaScript",
        ),
        (
            "let a = 5u8;",
            "a number's type suffix has no form in JavaScript",
        ),
        ("@x class A {}", "a decorator has no form in JavaScript"),
    ] {
        let got = write(source, Tsx::Calls("ui/jsx-runtime")).map(|w| w.text);
        assert_eq!(got, Err(vec![message.to_string()]), "{source}");
    }
}

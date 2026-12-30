use super::{gives, renamed};

#[test]
fn a_private_type_belongs_to_one_namespace_block() {
    let src = "type Part = string;
namespace N { type Part = number; export type X = Part; }
namespace N { export type Y = Part; }
const x: N.X = 1;
const y: N.Y = \"y\";
console.log(x, y);";
    gives(
        src,
        &["Part = number", "Part; }"],
        "Count",
        &src.replace(
            "Part = number; export type X = Part",
            "Count = number; export type X = Count",
        ),
    );
    gives(
        src,
        &["Part = string"],
        "Word",
        &src.replace("Part = string", "Word = string")
            .replace("Y = Part", "Y = Word"),
    );
    gives(
        src,
        &["X = Part", "X = 1"],
        "First",
        &src.replace('X', "First"),
    );
}

#[test]
fn an_interface_in_a_global_namespace() {
    let src = "declare global { namespace UI { interface Options { name: string; } } }
const o: UI.Options = { name: \"x\" };
console.log(o.name);";
    gives(
        src,
        &["Options {", "Options ="],
        "Config",
        &src.replace("Options", "Config"),
    );
}

#[test]
fn a_type_name_declared_inside_a_function() {
    let src =
        "function main() { type Value = string; const x: Value = \"hello\"; console.log(x); }";
    gives(
        src,
        &["Value = string", "Value = \""],
        "Word",
        &src.replace("Value", "Word"),
    );
}

#[test]
fn another_type_cannot_take_a_namespace_members_uses() {
    let src = "namespace N { export type A = number; export type B = number; }
const a: N.A = 1; console.log(a);";
    assert!(renamed(&[("rename_types.velt", src)], "A = number", "B").is_err());
}

#[test]
fn a_type_parameter_elsewhere_does_not_hide_the_class() {
    let src = "class R { value = 2; }
function find<T, R>(x: R): R { return x; }
function main() { const n: R = new R(); console.log(n.value); }";
    let after = src
        .replace("class R", "class Row")
        .replace("n: R = new R()", "n: Row = new Row()");
    gives(src, &["R { value", "R = new", "R()"], "Row", &after);
}

#[test]
fn a_type_cannot_capture_another_use_even_when_their_shapes_agree() {
    for src in [
        "type Outer = number; namespace N { type Inner = number; export type Pair = [Inner, Outer]; }
const pair: N.Pair = [1,2]; console.log(pair[0]);",
        "type Outer = number; function main() { type Inner = number; const n: Inner = 1; const k: Outer = 2; console.log(n,k); }",
        "namespace N { export interface Outer { a: number; } export interface Inner { a: number; } }
const x: N.Inner = {a: 1}; console.log(x.a);",
        "namespace N { export interface Inner { a: number; } export interface Outer { a: number; } }
const x: N.Inner = {a: 1}; console.log(x.a);",
    ] {
        let r = renamed(&[("rename_types.velt",src)],"Inner", "Outer");
        assert!(r.is_err(), "{r:?}");
    }
}

#[test]
fn a_namespace_and_a_type_can_share_one_word() {
    let src = "type B = number;
namespace Outer {
    export namespace B { export type T = string; }
    export type Q = B;
    export type R = B.T;
}
const x: Outer.Q = 1;
const y: Outer.R = \"y\";
console.log(x, y);";
    gives(
        src,
        &["B = number", "B;"],
        "Count",
        &src.replace("B = number", "Count = number")
            .replace("Q = B;", "Q = Count;"),
    );
    gives(
        src,
        &["T = string", "T;"],
        "Word",
        &src.replace("T = string", "Word = string")
            .replace("B.T;", "B.Word;"),
    );
}

#[test]
fn members_of_a_global_namespace_in_another_module() {
    let lib = "export type Node = string;
declare global { namespace UI { type Element = Node; } }";
    let app = "import \"./renamed_ui\";
const x: UI.Element = \"a\"; console.log(x);";
    let result = renamed(
        &[("renamed_ui.velt", lib), ("user.velt", app)],
        "Element =",
        "View",
    );
    assert_eq!(
        result,
        Ok(vec![
            lib.replace("Element", "View"),
            app.replace("Element", "View")
        ])
    );
}

#[test]
fn a_member_does_not_change_properties_or_other_namespaces() {
    let src = "namespace A { export type X = string; }
namespace B { export type X = number; }
const a: A.X = \"a\";
const b: B.X = 1;
const o = { X: 2 };
console.log(a, b, o.X);";
    let after = src
        .replace("X = string", "First = string")
        .replace("A.X", "A.First");
    gives(src, &["X = string", "X = \""], "First", &after);
}

#[test]
fn an_import_can_give_a_namespace_another_name() {
    let lib = "export namespace Lib { export type NumberOf = number; }";
    let app = r#"import { Lib as Other } from "./rename_api";
const n: Other.NumberOf = 1; console.log(n);"#;
    let r = renamed(
        &[("rename_api.velt", lib), ("user.velt", app)],
        "NumberOf =",
        "Count",
    );
    assert_eq!(
        r,
        Ok(vec![
            lib.replace("NumberOf", "Count"),
            app.replace("NumberOf", "Count")
        ])
    );
}

#[test]
fn a_type_in_an_unused_alias_must_not_be_left_behind() {
    for src in [
        "namespace G { export type Al = number; export type Lst = Al[]; }
const x: G.Al = 1; console.log(x);",
        "declare global { namespace G { type Al = number; type Lst = Al[]; } }
const x: G.Al = 1; console.log(x);",
        "function f() { type Al = number; const y: Al = 1; type L = Al[]; console.log(y); } f();",
        "namespace G { export type Al = number; export type Lst = Al[]; }",
        "namespace G { export type Al = number; } type Lst = G.Al[];",
        "function f() { type Al = number; type L = Al[]; } f();",
    ] {
        let edit = renamed(&[("rename_types.velt", src)], "Al =", "Zz9");
        if let Ok(files) = edit {
            assert_eq!(files, [src.replace("Al", "Zz9")]);
        }
    }
}

#[test]
fn a_new_name_must_not_capture_a_type_in_an_unused_alias() {
    // The other function makes a use of Zz9 ambiguous by spelling alone.
    // In f the unused L must keep referring to the outer string type.
    let mut given = vec![];
    for (case, h) in [
        (
            "type",
            "function h() { type Zz9 = boolean; const b: Zz9 = true; return b; }",
        ),
        (
            "import",
            "function h() { type Zz9 = boolean; const b: Zz9 = true; return b; }",
        ),
        (
            "class",
            "function h() { class Zz9 { b = true; } return new Zz9().b; }",
        ),
        ("parameter", "function h<Zz9>(b: Zz9) { return b; }"),
    ] {
        let mut files = vec![];
        let outer = if case == "import" {
            files.push(("rename_api.velt", "export type Zz9 = string;"));
            r#"import type { Zz9 } from "./rename_api";"#
        } else {
            "type Zz9 = string;"
        };
        let call = if case == "parameter" {
            "h(true)"
        } else {
            "h()"
        };
        let src = format!(
            r#"{outer}
{h}
function f() {{ type Al = number; const y: Al = 1; type L = Zz9[]; console.log(y); }}
f(); const z: Zz9 = "s"; console.log(z, {call});"#
        );
        files.push(("rename_types.velt", &src));
        if renamed(&files, "Al =", "Zz9").is_ok() {
            given.push(case);
        }
    }
    assert!(given.is_empty(), "changed L in {given:?}");
}

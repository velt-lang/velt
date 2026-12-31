use super::{gives, renamed};

#[test]
fn a_computed_name_and_its_reads() {
    let src = r#"const KEY = "abc";
const o = { [KEY]: 1, KEY: 2, "[KEY]": 3 };
console.log(o[KEY], KEY in o, o.KEY);"#;
    let after = src
        .replace("const KEY", "const other")
        .replace(" [KEY]:", " [other]:")
        .replace("o[KEY]", "o[other]")
        .replace("KEY in", "other in");
    gives(src, &["KEY =", "KEY]:", "KEY],", "KEY in"], "other", &after);
}

#[test]
fn a_text_constant_names_a_method() {
    let src = r#"const KEY = "read";
class Value { [KEY](): number { return 1; } }
console.log(new Value().read());"#;
    gives(
        src,
        &["KEY =", "KEY]()"],
        "token",
        &src.replace("KEY", "token"),
    );
}

#[test]
fn no_capture_by_a_parameter_inside_the_key() {
    let src = r#"const KEY = "abc";
function f(k: string) { const o = { [KEY]: 2 }; console.log(o, k); }
f("z");"#;
    assert!(renamed(&[("rename_types.velt", src)], "KEY =", "k").is_err());
}

#[test]
fn an_alias_expanded_into_a_recursive_type() {
    let src = "type Base = { n: number };
type Tree = Base & { kids: Tree[] };
const x: Tree = { n: 1, kids: [] }; console.log(x.n);";
    gives(
        src,
        &["Base =", "Base &"],
        "Leaf",
        &src.replace("Base", "Leaf"),
    );
}

#[test]
fn type_arguments_of_a_constructor() {
    let src = "function pick(x: number): number { return x; }
class Box<T> { size = 1; }
const s = new Box<typeof pick>(); console.log(s.size);";
    gives(
        src,
        &["pick(", "pick>"],
        "take",
        &src.replace("pick", "take"),
    );
}

#[test]
fn type_arguments_of_a_method() {
    let src = "function pick(x: number): number { return x; }
class Maker { make<T>(x: T): T { return x; } }
const o = new Maker(); console.log(o.make<typeof pick>(pick)(1));";
    gives(
        src,
        &["pick(", "pick>"],
        "take",
        &src.replace("pick", "take"),
    );
}

#[test]
fn an_imported_constant_as_a_key() {
    let lib = "export const KEY = \"abc\";";
    let src = r#"import { KEY as slot } from "./keys_api";
const o = { [slot]: 1 }; console.log(o[slot]);"#;
    for at in ["slot }", "slot]:"] {
        let got = renamed(&[("keys_api.velt", lib), ("user.velt", src)], at, "key");
        assert_eq!(got, Ok(vec![lib.into(), src.replace("slot", "key")]));
    }
}

#[test]
fn no_capture_inside_a_type_argument() {
    let src = "function pick(x: number): number { return x; }
class Box<T> { size = 1; }
function make(other: number) { return new Box<typeof pick>().size + other; }
console.log(make(1));";
    assert!(renamed(&[("rename_types.velt", src)], "pick(", "other").is_err());
}

#[test]
fn a_recursive_type_does_not_change_a_parameter() {
    let src = "type Base = { n: number };
type Tree = Base & { kids: Tree[] };
function f<T>(n: T): T { return n; }
const x: Tree = { n: 1, kids: [] }; console.log(f(x.n));";
    gives(
        src,
        &["Base =", "Base &"],
        "Root",
        &src.replace("Base", "Root"),
    );
}

#[test]
fn the_key_does_not_change_a_quoted_name() {
    let src = r#"const KEY = "abc";
const o = { [KEY]: 1, "[KEY]": 2 };
console.log(o[KEY], o["[KEY]"]);"#;
    assert!(renamed(&[("rename_types.velt", src)], "KEY]\"", "other").is_err());
}

#[test]
fn an_enum_as_the_key_of_an_accessor() {
    let src = r#"enum Key { Size = "size" }
const o = { get [Key . Size]() { return 1; } };
console.log(o.size);"#;
    gives(
        src,
        &["Key {", "Key ."],
        "Label",
        &src.replace("Key", "Label"),
    );
}

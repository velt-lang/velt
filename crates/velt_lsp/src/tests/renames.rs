//! A rename is right or refused: what it changes is applied, and the program is what it was but for the
//! name, without an error.

mod expressions;
mod importers;
mod inner;
mod keys;
mod type_parameters;

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri, Client};
use super::loader::TestLoader;

/// The files' texts after what stands at `needle` in the last of `files` is renamed, or why it isn't.
/// Each file imports those before it.
fn renamed(files: &[(&str, &str)], needle: &str, new: &str) -> Result<Vec<String>, String> {
    let (mut client, uris) = open(files);
    let (doc, src) = (uris.last().unwrap(), files.last().unwrap().1);
    let (line, col) = pos_of(src, needle, 0);
    let mut params = at(doc, line, col);
    params["newName"] = json!(new);
    let answer = client.request_raw("textDocument/rename", params);
    client.shutdown();
    let edit = answer.response_result.map_err(|e| e.message)?;
    let of =
        |(uri, (_, text)): (&Url, &(&str, &str))| applied(text, &edit["changes"][uri.as_str()]);
    let texts: Vec<String> = uris.iter().zip(files).map(of).collect();
    let after: Vec<(&str, &str)> = (files.iter().zip(&texts))
        .map(|((name, _), text)| (*name, text.as_str()))
        .collect();
    let (client, _) = open(&after);
    client.shutdown();
    Ok(texts)
}

/// Opens `files`, none of which has an error.
fn open(files: &[(&str, &str)]) -> (Client, Vec<Url>) {
    let mut client = Client::start();
    let uris: Vec<Url> = files.iter().map(|(name, _)| uri(name)).collect();
    for (uri, (_, text)) in uris.iter().zip(files) {
        client.open(uri, text);
        let said = client.diagnostics(uri);
        let errors: Vec<&Value> = (said["diagnostics"].as_array().unwrap().iter())
            .filter(|d| d["severity"] == 1)
            .collect();
        assert!(errors.is_empty(), "{errors:?}\nin\n{text}");
    }
    (client, uris)
}

fn applied(text: &str, edits: &Value) -> String {
    let offset = |p: &Value| {
        let lines = text.split_inclusive('\n');
        let before: usize = lines
            .take(p["line"].as_u64().unwrap() as usize)
            .map(str::len)
            .sum();
        before + p["character"].as_u64().unwrap() as usize
    };
    let mut edits: Vec<(usize, usize, &str)> = (edits.as_array().into_iter().flatten())
        .map(|e| {
            let range = &e["range"];
            let new = e["newText"].as_str().unwrap();
            (offset(&range["start"]), offset(&range["end"]), new)
        })
        .collect();
    edits.sort_unstable();
    let mut out = text.to_string();
    for (lo, hi, new) in edits.into_iter().rev() {
        out.replace_range(lo..hi, new);
    }
    out
}

/// One file: from each `needle` the rename to `new` gives `after`.
fn gives(src: &str, needles: &[&str], new: &str, after: &str) {
    for needle in needles {
        let texts = renamed(&[("renames_one.velt", src)], needle, new);
        assert_eq!(
            texts.as_deref(),
            Ok(&[after.to_string()][..]),
            "from `{needle}`"
        );
    }
}

fn refused(files: &[(&str, &str)], needle: &str, new: &str, why: &str) {
    match renamed(files, needle, new) {
        Ok(texts) => panic!("not refused, from `{needle}`: {texts:?}"),
        Err(said) => assert!(said.contains(why), "from `{needle}`: {said}"),
    }
}

/// `{ x }` names the property too, which keeps its name: in an object, a pattern, one with a default, a
/// parameter's, a loop's and an assignment's.
#[test]
fn a_shorthand_keeps_its_property() {
    gives(
        "function main() {
  const width = 2;
  const box = { width, height: 1 };
  console.log(box.width, width);
}
",
        &["width = 2", "width, height", "width);"],
        "wide",
        "function main() {
  const wide = 2;
  const box = { width: wide, height: 1 };
  console.log(box.width, wide);
}
",
    );
    gives(
        "function area({ width, height }: { width: number; height: number }): number { return width * height; }
function main() {
  const { width } = { width: 2 };
  console.log(area({ width, height: 3 }));
}
",
        &["width } = {", "width, height: 3"],
        "wide",
        "function area({ width, height }: { width: number; height: number }): number { return width * height; }
function main() {
  const { width: wide } = { width: 2 };
  console.log(area({ width: wide, height: 3 }));
}
",
    );
    gives(
        "function area({ width, height }: { width: number; height: number }): number { return width * height; }
function main() { console.log(area({ width: 2, height: 3 })); }
",
        &["width, height }", "width * height"],
        "wide",
        "function area({ width: wide, height }: { width: number; height: number }): number { return wide * height; }
function main() { console.log(area({ width: 2, height: 3 })); }
",
    );
    gives(
        "function main() {
  const given: { size?: number } = {};
  const { size = 1 } = given;
  for (const { at } of [{ at: size }]) console.log(at);
}
",
        &["size = 1", "size }]"],
        "extent",
        "function main() {
  const given: { size?: number } = {};
  const { size: extent = 1 } = given;
  for (const { at } of [{ at: extent }]) console.log(at);
}
",
    );
    gives(
        "function main() {
  for (const { at } of [{ at: 1 }]) console.log(at);
}
",
        &["at } of", "at);"],
        "place",
        "function main() {
  for (const { at: place } of [{ at: 1 }]) console.log(place);
}
",
    );
}

/// A name another module gives by `export { f as g }` is that module's: here it gets a name of its own.
#[test]
fn a_name_exported_as_another_is_renamed_here_alone() {
    let lib = "function measure(): number { return 1; }\nexport { measure as size };\n";
    let app = "import { size } from \"./renames_lib\";\nfunction main() { console.log(size(), { size }.size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    let after = "import { size as extent } from \"./renames_lib\";\nfunction main() { console.log(extent(), { size: extent }.size()); }\n";
    for needle in ["size }", "size(), "] {
        let texts = renamed(&files, needle, "extent").unwrap();
        assert_eq!(texts, [lib, after], "from `{needle}`");
    }
    // Also through a module that only passes it on.
    let base = "export function measure(): number { return 1; }\n";
    let via = "export { measure as size } from \"./renames_base\";\n";
    let files = [
        ("renames_base.velt", base),
        ("renames_lib.velt", via),
        ("renames_app.velt", app),
    ];
    let texts = renamed(&files, "size(), ", "extent").unwrap();
    assert_eq!(texts, [base, via, after]);
    // Where it is declared, what is exported keeps its name.
    let texts = renamed(&[("renames_lib.velt", lib)], "measure():", "extent").unwrap();
    assert_eq!(
        texts,
        ["function extent(): number { return 1; }\nexport { extent as size };\n"]
    );
}

/// What passes a definition on by its own name goes along: `export { f }`, `export { f } from`,
/// `export * from`, `import * as`.
#[test]
fn a_name_passed_on_is_renamed_everywhere() {
    let files = [
        (
            "renames_base.velt",
            "function measure(): number { return 1; }\nexport { measure };\n",
        ),
        (
            "renames_named.velt",
            "export { measure } from \"./renames_base\";\n",
        ),
        ("renames_all.velt", "export * from \"./renames_named\";\n"),
        (
            "renames_app.velt",
            "import { measure } from \"./renames_all\";
import * as base from \"./renames_base\";
import { measure as other } from \"./renames_named\";
function main() { console.log(measure(), base.measure(), other()); }
",
        ),
    ];
    let after: Vec<String> = files
        .iter()
        .map(|(_, t)| t.replace("measure", "extent"))
        .collect();
    for needle in ["measure }", "measure()", "measure as"] {
        assert_eq!(
            renamed(&files, needle, "extent").as_ref(),
            Ok(&after),
            "from `{needle}`"
        );
    }
}

/// An import's own name is this module's, also where it is spelled as the other module's.
#[test]
fn an_alias_spelled_as_the_original_is_local() {
    let lib = "export function size(): number { return 1; }\n";
    let app = "import { size as size } from \"./renames_lib\";\nfunction main() { console.log(size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    let after = "import { size as extent } from \"./renames_lib\";\nfunction main() { console.log(extent()); }\n";
    for needle in ["size }", "size()"] {
        assert_eq!(
            renamed(&files, needle, "extent").unwrap(),
            [lib, after],
            "from `{needle}`"
        );
    }
    let lib = "export default function size(): number { return 1; }\n";
    let app = "import size from \"./renames_lib\";\nfunction main() { console.log(size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    let after =
        "import extent from \"./renames_lib\";\nfunction main() { console.log(extent()); }\n";
    for needle in ["size from", "size()"] {
        assert_eq!(
            renamed(&files, needle, "extent").unwrap(),
            [lib, after],
            "from `{needle}`"
        );
    }
}

/// An import passed on keeps the name it is exported by.
#[test]
fn a_renamed_import_is_exported_as_before() {
    let lib = "export default function size(): number { return 1; }\n";
    let app = "import size from \"./renames_lib\";\nexport { size };\nfunction main() { console.log(size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    let after = "import extent from \"./renames_lib\";\nexport { extent as size };\nfunction main() { console.log(extent()); }\n";
    assert_eq!(renamed(&files, "size()", "extent").unwrap(), [lib, after]);
}

#[test]
fn a_name_of_a_type_and_a_value_is_refused() {
    let lib = "export type Level = number;\nexport const Level = 1;\n";
    let app = "import { Level as Step } from \"./renames_lib\";\nfunction main() { const n: Step = Step; console.log(n); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    for needle in ["Step }", "Step = Step", "Step; "] {
        refused(&files, needle, "Rung", "more than one thing");
    }
    refused(&files[..1], "Level = number", "Rung", "more than one thing");
}

/// Another's name where the new one would stand, or one that would mean something else after.
#[test]
fn a_name_that_is_taken_is_refused() {
    let src = "const outer = 1;
function helper(): number { return outer; }
function main() {
  const first = 2;
  const show = (inner: number) => inner + first + helper();
  console.log(show(first));
  const later = 3;
  console.log(later);
}
";
    let one = [("renames_one.velt", src)];
    for (needle, new) in [
        ("first = 2", "inner"),
        ("first = 2", "helper"),
        ("first = 2", "later"),
        ("later = 3", "first"),
        ("inner + first", "first"),
        ("outer = 1", "helper"),
        ("helper()", "console"),
        ("outer; }", "main"),
    ] {
        refused(&one, needle, new, "would mean something else");
    }
    refused(&one, "first = 2", "while", "cannot be a name");
    // A name of the module that isn't used where the new one hides it.
    gives(src, &["first = 2"], "outer", &src.replace("first", "outer"));
    // One of another function's.
    gives(
        "function other(): number { const second = 1; return second; }\nfunction main() { const first = other(); console.log(first); }\n",
        &["first ="],
        "second",
        "function other(): number { const second = 1; return second; }\nfunction main() { const second = other(); console.log(second); }\n",
    );
    let lib = "export function size(): number { return 1; }\nexport function extent(): number { return 2; }\n";
    let app = "import { size } from \"./renames_lib\";\nfunction main() { console.log(size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    refused(&files, "size()", "extent", "would mean something else");
}

/// `constructor(readonly width: number)` declares a field as well.
#[test]
fn a_parameter_that_is_a_field_is_refused() {
    let src = "class Box { constructor(readonly width: number) { console.log(width); } }
function main() { console.log(new Box(1).width); }
";
    let one = [("renames_one.velt", src)];
    assert!(renamed(&one, "width);", "wide").is_err());
    assert!(renamed(&one, "width: number", "wide").is_err());
}

/// The parser says what is a name.
#[test]
fn a_word_of_the_language_is_refused() {
    let words = "async await break catch class const continue do else enum export extends false finally for \
                 function if import instanceof interface let new null return struct switch this throw true try \
                 typeof void while yield default _ undefined arguments eval super";
    let src = "function main() { const width = 1; console.log(width, { width }, `${width}`); }\n";
    for word in words.split_whitespace() {
        refused(
            &[("renames_words.velt", src)],
            "width = 1",
            word,
            "cannot be a name",
        );
    }
    for word in ["", "1a", "a b", "a-b", "a.b", "#a", "a/**/"] {
        refused(
            &[("renames_words.velt", src)],
            "width = 1",
            word,
            "cannot be a name",
        );
    }
    for name in ["$", "_a", "a1", "typeOf"] {
        let after = src
            .replace("{ width }", "{ width: width }")
            .replace("width = 1", "@ = 1");
        let after = (after.replace("(width", "(@").replace(": width", ": @"))
            .replace("${width", "${@")
            .replace('@', name);
        gives(src, &["width = 1"], name, &after);
    }
}

/// `ns.f` is the module's name also with something between, and with `?.`.
#[test]
fn a_member_stays_where_the_local_name_changes() {
    let lib = "export function size(): number { return 1; }\n";
    let app = "import { size as size } from \"./renames_lib\";
import * as base from \"./renames_lib\";
function main() {
  console.log(size(), base. /* note */ size(), base
    // and here
    .size(), base . size());
}
";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    let after =
        (app.replace("size as size", "size as extent")).replace("log(size()", "log(extent()");
    assert_eq!(
        renamed(&files, "size(), base", "extent").unwrap(),
        [lib.to_string(), after]
    );
    // And goes along where the function itself is renamed.
    let app = app.replace("{ size as size }", "{ size }");
    let files = [
        ("renames_lib.velt", lib),
        ("renames_app.velt", app.as_str()),
    ];
    let after = files.map(|(_, t)| t.replace("size", "extent"));
    assert_eq!(renamed(&files, "size(), base", "extent").unwrap(), after);
}

/// The shapes a reading found one by one; the one rule refuses what isn't done in full.
#[test]
fn the_name_of_a_namespace_is_taken() {
    let lib = "export function size(): number { return 1; }\n";
    for uses in ["local()", "local(), kit.size()"] {
        let app = format!("import * as kit from \"./renames_lib\";\nimport {{ size as local }} from \"./renames_lib\";\nfunction main() {{ console.log({uses}); }}\n");
        let files = [
            ("renames_lib.velt", lib),
            ("renames_app.velt", app.as_str()),
        ];
        refused(&files, "local()", "kit", "would mean something else");
    }
}

#[test]
fn each_member_is_its_own_namespaces() {
    let lib = "export function size(): number { return 1; }\n";
    let via = "export { size as size } from \"./renames_lib\";\n";
    let app = "import * as base from \"./renames_lib\";
import * as api from \"./renames_via\";
function main() { console.log(base.size(), api.size()); }
";
    let files = [
        ("renames_lib.velt", lib),
        ("renames_via.velt", via),
        ("renames_app.velt", app),
    ];
    let client_at = |needle: &str| {
        let (mut client, uris) = open(&files);
        let (line, col) = pos_of(app, needle, needle.find('.').unwrap() + 1);
        let mut params = at(&uris[2], line, col);
        params["newName"] = json!("extent");
        let edit = client.request_raw("textDocument/rename", params);
        client.shutdown();
        let of = |i: usize, text: &str| {
            let edit = edit
                .response_result
                .as_ref()
                .map_err(|e| e.message.clone())?;
            Ok(applied(text, &edit["changes"][uris[i].as_str()]))
        };
        [of(0, lib), of(1, via), of(2, app)]
    };
    let after: [Result<String, String>; 3] = [
        Ok(lib.replace("size", "extent")),
        Ok(via.replace("{ size as", "{ extent as")),
        Ok(app.replace("base.size", "base.extent")),
    ];
    assert_eq!(client_at("base.size()"), after);
    // `api`'s is another name of it.
    let refused = client_at("api.size()");
    assert!(refused.iter().all(|r| r.is_err()), "{refused:?}");
}

#[test]
fn a_success_changes_the_name_at_the_cursor() {
    let lib = "function measure(): number { return 1; }\nexport { measure as size };\n";
    let app = "import { size as local } from \"./renames_lib\";\nfunction main() { console.log(local()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    refused(&files, "size as", "extent", "another name of `measure`");
}

/// The new name inside: a use that would then be of another, in each kind of scope.
#[test]
fn a_use_is_not_captured() {
    let captured = [
        "function main() { const one = 1; const f = (two: number) => one + two; console.log(f(one)); }\n",
        "function main() { const one = 1; for (const two of [2]) { console.log(one, two); } }\n",
        "function main() { const one = 1; { const two = 2; console.log(one, two); } }\n",
        "function main() { const one = 1; try { console.log(one); } catch (two) { console.log(one, two); } }\n",
        "function main() { const one = 1; const { two } = { two: 2 }; console.log(one, two); }\n",
        "const two = 2;\nfunction main() { const one = 1; console.log(one, two); }\n",
        "function main() { const one = 1; const f = () => { console.log(one); function two() {} two(); }; f(); }\n",
    ];
    for src in captured {
        refused(
            &[("renames_one.velt", src)],
            "one = 1",
            "two",
            "would mean something else",
        );
    }
    // A property, a field and a word in a text are no names in scope.
    let src = "function main() { const one = 1; const o = { two: one }; console.log(o.two, \"two\", one); }\n";
    let after = src.replace("one", "two");
    gives(src, &["one = 1"], "two", &after);
}

/// Two of one name in a scope are an error also where neither is used, and a word that the rule knows
/// nothing of (a label here) refuses the rename.
#[test]
fn what_is_not_a_use_counts_too() {
    let twice = "function main() { const one = 1; const two = 2; }\n";
    refused(
        &[("renames_one.velt", twice)],
        "one = 1",
        "two",
        "would mean something else",
    );
    // A label is no name in scope.
    let label =
        "function main() { const one = 1; two: while (true) { break two; } console.log(one); }\n";
    gives(label, &["one = 1"], "two", &label.replace("one", "two"));
}

/// The check takes these for its own types before it asks the program, and the parser some words.
#[test]
fn the_name_of_a_built_in_type_is_refused() {
    let src = "type Count = number;\nfunction take(v: Count): number { return v; }\nfunction main() { console.log(take(7)); }\n";
    let built_in =
        "i8 i16 i32 i64 isize u8 u16 u32 u64 usize f16 bf16 f32 f64 number bool boolean string \
                    symbol bigint void never null undefined i32x4 u8x16 typeof keyof readonly Array Promise \
                    ReadonlyArray ReturnType Partial Awaited";
    for name in built_in.split_whitespace() {
        refused(
            &[("renames_types.velt", src)],
            "Count = number",
            name,
            "cannot be a name",
        );
    }
    gives(
        src,
        &["Count = number", "Count): number"],
        "Amount",
        &src.replace("Count", "Amount"),
    );
    let class = "class Box { width = 1; }\nfunction main() { console.log(new Box().width); }\n";
    refused(
        &[("renames_types.velt", class)],
        "Box {",
        "boolean",
        "cannot be a name",
    );
}

/// Where a name is a value and a type at once, both have to be what they were: each row has a use of `A`
/// that the renamed `other` would hide, or be hidden by.
#[test]
fn a_name_that_is_a_value_and_a_type_is_both() {
    let class = "class A { tag = 1; }\n";
    let rows = [
        // (A class as a value needs std: `lsp_renames` of veltc.)
        "return new A().tag;",
        "const a: A | null = new A(); return a instanceof A ? other : 0;",
    ];
    for row in rows {
        let src = format!("{class}function pick(other: number): number {{ {row} }}\nfunction main() {{ console.log(pick(1)); }}\n");
        let files = [("renames_both.velt", src.as_str())];
        refused(&files, "other: number", "A", "would mean something else");
    }
    // As a type alone it isn't hidden by a value.
    let src = format!("{class}function pick(other: number): number {{ const a = null as A | null; return a == null ? other : 0; }}\nfunction main() {{ console.log(pick(1)); }}\n");
    gives(&src, &["other: number"], "A", &src.replace("other", "A"));
}

/// A program starts with `main`, whatever calls it.
#[test]
fn the_function_a_program_starts_with_keeps_its_name() {
    let src = "function other() { console.log(1); }\nfunction main() { other(); }\n";
    let files = [("renames_main.velt", src)];
    refused(&files, "main()", "start", "starts with");
    refused(&files, "other() {", "main", "starts with");
    let called = "function main() { console.log(7); }\nexport function again() { main(); }\n";
    let files = [("renames_main.velt", called)];
    refused(&files, "main() {", "start", "starts with");
    refused(&files, "main(); }", "start", "starts with");
    // A script starts with its first statement.
    let script = "function main() { console.log(7); }\nmain();\n";
    gives(
        script,
        &["main() {", "main();"],
        "start",
        &script.replace("main", "start"),
    );
}

/// A program with errors can be renamed in: they are the same ones after it, with the new name in them.
#[test]
fn an_error_that_was_there_stays_one() {
    let src =
        "function main() { const one = 1; const s: string = one; console.log(one, two, s); }\n";
    let mut client = Client::start();
    let doc = uri("renames_errors.velt");
    client.open(&doc, src);
    assert_eq!(
        client.diagnostics(&doc)["diagnostics"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    let (line, col) = pos_of(src, "one = 1", 0);
    let mut params = at(&doc, line, col);
    params["newName"] = json!("three");
    let edit = client.request("textDocument/rename", params.clone());
    let after = applied(src, &edit["changes"][doc.as_str()]);
    assert_eq!(after, src.replace("one", "three"));
    // To the name that is missing: one error less, and another program.
    params["newName"] = json!("two");
    assert!(client
        .request_raw("textDocument/rename", params)
        .response_result
        .is_err());
    client.shutdown();
}

/// The names in a function type and in a tuple's say nothing, and are in no one's way.
#[test]
fn a_name_in_a_function_type_is_no_use() {
    let src = "type Take = (x: number, two?: number) => number;\ntype Pair = [x: number, two: number];\nfunction id(x: number): number { return x; }\nfunction main() { const f: Take = (n) => id(n); const p: Pair = [1, 2]; console.log(f(1), p[0]); }\n";
    let after = src.replace(
        "id(x: number): number { return x;",
        "id(two: number): number { return two;",
    );
    gives(src, &["x: number): number {", "x; }"], "two", &after);
}

/// `#x` is another name than `x`.
#[test]
fn a_private_name_is_another_name() {
    let src = "class Pin { #code: number; constructor(code: number) { this.#code = code; } is(code: number): boolean { return this.#code == code; } }\nfunction main() { console.log(new Pin(7).is(7)); }\n";
    let after = src.replace(
        "constructor(code: number) { this.#code = code;",
        "constructor(given: number) { this.#code = given;",
    );
    gives(
        src,
        &["code: number) { this", "code; } is"],
        "given",
        &after,
    );
}

/// What a function's body declares is in the scope of its parameters, and a `catch`'s of what it caught.
#[test]
fn a_name_of_the_parameters_is_taken_in_the_body() {
    let rows = [
        "function pick(one: number): number { const two = 2; return two; }\nfunction main() { console.log(pick(7)); }\n",
        "function main() { const pick = (one: number) => { const two = 2; return two; }; console.log(pick(7)); }\n",
        "function main() { try { console.log(1); } catch (one) { const two = 2; console.log(two); } }\n",
    ];
    for src in rows {
        let files = [("renames_scope.velt", src)];
        refused(&files, "two = 2", "one", "would mean something else");
        gives(src, &["two = 2"], "three", &src.replace("two", "three"));
    }
    // A block of its own has its own names.
    let src = "function main() { const one = 1; { const two = 2; console.log(two); } console.log(one); }\n";
    gives(src, &["two = 2"], "one", &src.replace("two", "one"));
}

/// A parameter's name in the type predicate that tells of it.
#[test]
fn a_predicate_tells_of_its_parameter() {
    let src = "function isText(value: string | number): value is string { return typeof value == \"string\"; }\nfunction main() { console.log(isText(\"a\")); }\n";
    let after = src.replace("value", "given");
    match renamed(&[("renames_predicate.velt", src)], "value: string", "given") {
        Ok(texts) => assert_eq!(texts, [after]),
        Err(why) => assert!(why.contains("would mean something else"), "{why}"),
    }
}

/// The default of a type parameter is a type like another, in the scope of the ones before it.
#[test]
fn the_default_of_a_type_parameter_is_not_captured() {
    let src = "type Count = number;\ntype Pair<T, U = Count> = [T, U];\nfunction main() { const p: Pair<string> = [\"x\", 7]; console.log(p[1]); }\n";
    let files = [("renames_default.velt", src)];
    refused(&files, "Count = number", "T", "would mean something else");
    gives(
        src,
        &["Count = number", "Count> ="],
        "Amount",
        &src.replace("Count", "Amount"),
    );
}

/// The key's name of an index signature says what the key is, and nothing can use it.
#[test]
fn the_key_of_an_index_signature_is_renamed_alone() {
    let src = "interface Counts { [text: string]: number }
type Lists = { readonly [text: string]: { [at: string]: string }; };
function main() {
  const text: Counts = { a: 1 };
  const lists: Lists = { b: { c: \"d\" } };
  console.log(text.a, lists.b.c);
}
";
    let once = |from: &str, to: &str| src.replacen(from, to, 1);
    gives(
        src,
        &["text: string]: number"],
        "word",
        &once("text: string]: number", "word: string]: number"),
    );
    gives(
        src,
        &["text: string]: {"],
        "word",
        &once("text: string]: {", "word: string]: {"),
    );
    gives(src, &["at: string"], "text", &once("[at", "[text"));
    refused(
        &[("renames_one.velt", src)],
        "at: string",
        "a b",
        "cannot be a name",
    );
}

/// A type named in the signatures of an overloaded function and of a method.
#[test]
fn a_type_in_overloads_is_renamed() {
    let src = "interface Given { s: number }
function make(o: Given): number;
function make(o: string): string;
function make(o: Given | string): number | string { return typeof o === \"string\" ? o : o.s; }
class Maker {
  get(o: Given): number;
  get(o: string): string;
  get(o: Given | string): number | string { return typeof o === \"string\" ? o : o.s; }
}
function main() { console.log(make({ s: 1 }), new Maker().get({ s: 2 })); }
";
    gives(
        src,
        &["Given { s", "Given): number;", "Given | string"],
        "Taken",
        &src.replace("Given", "Taken"),
    );
}

/// `x` of `x is T` is the parameter.
#[test]
fn the_parameter_of_a_predicate_is_renamed() {
    let src = "class Base { a = 1; }
class Sub extends Base { b = 2; }
function isSub(x: Base): x is Sub { return x instanceof Sub; }
function main() {
  const small = (n: Base): n is Sub => n instanceof Sub;
  console.log(isSub(new Sub()), small(new Base()));
}
";
    let after = src.replace("(x:", "(value:").replace(" x i", " value i");
    gives(src, &["x: Base", "x is", "x instanceof"], "value", &after);
    let after = src.replace("(n:", "(value:").replace(" n i", " value i");
    gives(
        src,
        &["n: Base", "n is Sub =>", "n instanceof"],
        "value",
        &after,
    );
}

/// Edits that are wrong, given to the check of the edited program by itself: one place left out, and two
/// names of one type that trade places, which no diagnostic tells of.
#[test]
fn wrong_edits_do_not_pass_the_check() {
    let path = &crate::documents::uri_to_path(&uri("renames_checked.velt"));
    let check = |text: &str| {
        let overlay = [(path.clone(), text.to_string())].into();
        crate::analysis::check(&TestLoader, path, &overlay)
    };
    let src = "function main() { const one = 1; { const two = 2; console.log(one, two); } }\n";
    let before = check(src);
    let edits = |needles: &[&str], new: &str| -> Vec<_> {
        let span = |n: &&str| {
            let lo = src.find(n).expect(n) as u32;
            velt_common::Span::new(before.file(), lo, lo + 3)
        };
        needles.iter().map(|n| (span(n), new.to_string())).collect()
    };
    let passes = |edits: &[_], new: &str| {
        crate::rename::is_right(&before, edits, new, |texts| check(&texts[path]))
    };
    let all = ["one = 1", "one, two"];
    assert_eq!(passes(&edits(&all, "three"), "three"), Ok(()));
    let left_out = passes(&edits(&all[..1], "three"), "three").unwrap_err();
    assert!(
        left_out.contains("would have a new diagnostic"),
        "{left_out}"
    );
    let hidden = passes(&edits(&all, "two"), "two").unwrap_err();
    assert!(hidden.contains("would mean something else"), "{hidden}");
}

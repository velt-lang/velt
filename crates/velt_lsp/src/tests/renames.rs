//! A rename is right or refused: what it changes is applied, and the program is what it was but for the
//! name, without an error.

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri, Client};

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
        ("first = 2", "outer"),
        ("first = 2", "helper"),
        ("first = 2", "later"),
        ("later = 3", "first"),
        ("inner + first", "first"),
        ("outer = 1", "helper"),
        ("helper()", "console"),
        ("outer; }", "main"),
    ] {
        refused(&one, needle, new, "is taken where");
    }
    refused(&one, "first = 2", "while", "not a valid identifier");
    // Not a name of the prelude that nothing here uses, nor one of another function's.
    gives(
        "function other(): number { const second = 1; return second; }\nfunction main() { const first = other(); console.log(first); }\n",
        &["first ="],
        "second",
        "function other(): number { const second = 1; return second; }\nfunction main() { const second = other(); console.log(second); }\n",
    );
    let lib = "export function size(): number { return 1; }\nexport function extent(): number { return 2; }\n";
    let app = "import { size } from \"./renames_lib\";\nfunction main() { console.log(size()); }\n";
    let files = [("renames_lib.velt", lib), ("renames_app.velt", app)];
    refused(&files, "size()", "extent", "exported already");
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

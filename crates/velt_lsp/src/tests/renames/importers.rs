//! A rename that would leave a file behind that imports the name is refused, and names the file.

use lsp_types::Url;
use serde_json::json;

use crate::tests::client::{at, pos_of, uri, Client};

const LIB: &str = "export function make(): number { return 1; }
export const LIMIT = 9;
function own(): number { return 2; }
console.log(own());";
const MAIN: &str = "import { make } from \"./il\";\nconsole.log(make());";

/// Renames what stands at `needle` in the first of the open `files`: how many files are changed, or why
/// none is.
fn asked(files: &[(&str, &str)], needle: &str) -> Result<usize, String> {
    let mut client = Client::start();
    for (name, text) in files {
        client.open(&uri(name), text);
    }
    let answer = ask(&mut client, &uri(files[0].0), files[0].1, needle);
    client.shutdown();
    answer
}

fn ask(client: &mut Client, doc: &Url, text: &str, needle: &str) -> Result<usize, String> {
    let (line, col) = pos_of(text, needle, 0);
    let mut params = at(doc, line, col);
    params["newName"] = json!("fresh");
    let answer = client.request_raw("textDocument/rename", params);
    let edit = answer.response_result.map_err(|e| e.message)?;
    Ok(edit["changes"].as_object().unwrap().len())
}

fn left(answer: Result<usize, String>, name: &str, files: &[&str]) {
    let said = answer.expect_err("a file is left behind");
    assert!(said.starts_with(&format!("`{name}` is exported")), "{said}");
    for file in files {
        assert!(said.contains(file), "{file} in {said}");
    }
}

#[test]
fn an_exported_name_that_another_file_imports() {
    let files = [("il.velt", LIB), ("im.velt", MAIN)];
    left(asked(&files, "make"), "make", &["im.velt"]);
    // Nobody imports these.
    assert_eq!(asked(&files, "LIMIT"), Ok(1));
    assert_eq!(asked(&files, "own"), Ok(1));
}

#[test]
fn one_of_two_importers_asks() {
    let other = "import { make as build } from \"./il\";\nconsole.log(build());";
    let files = [("im.velt", MAIN), ("il.velt", LIB), ("io.velt", other)];
    left(asked(&files, "make"), "make", &["io.velt"]);
    assert_eq!(asked(&files[..2], "make"), Ok(2));
    // Its own name for it is no one else's.
    let files = [("io.velt", other), ("il.velt", LIB), ("im.velt", MAIN)];
    assert_eq!(asked(&files, "build()"), Ok(1));
}

#[test]
fn a_name_that_is_exported_again() {
    let all = ("ir.velt", "export * from \"./il\";");
    let user = (
        "iu.velt",
        "import { make } from \"./ir\";\nconsole.log(make());",
    );
    let lib = ("il.velt", LIB);
    left(asked(&[lib, all, user], "make"), "make", &["iu.velt"]);
    assert_eq!(asked(&[lib, all, user], "LIMIT"), Ok(1));
    let one = ("ir.velt", "export { make as build } from \"./il\";");
    left(asked(&[lib, one], "make"), "make", &["ir.velt"]);
    let whole = (
        "ir.velt",
        "import * as il from \"./il\";\nconsole.log(il.make());",
    );
    left(asked(&[lib, whole], "make"), "make", &["ir.velt"]);
    // Asked where it is imported through the other file.
    let second = (
        "iv.velt",
        "import { make } from \"./ir\";\nconsole.log(make());",
    );
    left(
        asked(&[user, lib, all, second], "make"),
        "make",
        &["iv.velt"],
    );
}

#[test]
fn a_type_of_an_exported_namespace() {
    let lib = (
        "in.velt",
        "export namespace Lib { export type Row = number; }",
    );
    let user = (
        "iw.velt",
        "import { Lib } from \"./in\";\nconst n: Lib.Row = 1;\nconsole.log(n);",
    );
    let other = "import { Lib as L } from \"./in\";\nconst n: L.Row = 2;\nconsole.log(n);";
    assert_eq!(asked(&[lib], "Row"), Ok(1));
    left(asked(&[lib, user], "Row"), "Lib", &["iw.velt"]);
    left(
        asked(&[lib, user, ("ix.velt", other)], "Row"),
        "Lib",
        &["iw.velt", "ix.velt"],
    );
}

#[test]
fn importers_that_are_not_open() {
    let dir = std::env::temp_dir().join(format!("velt-importers-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("deep")).unwrap();
    std::fs::write(dir.join("il.velt"), LIB).unwrap();
    let user = "import { make } from \"../il\";\nconsole.log(make());";
    for k in 0..5 {
        std::fs::write(dir.join(format!("deep/u{k}.velt")), user).unwrap();
    }
    let doc = Url::from_file_path(dir.join("il.velt")).unwrap();
    let root = Url::from_file_path(&dir).unwrap();
    let mut client = Client::start_with(json!({ "capabilities": {}, "rootUri": root }));
    client.open(&doc, LIB);
    let said = ask(&mut client, &doc, LIB, "make");
    left(said, "make", &["u0.velt", "u2.velt", "2 more"]);
    assert_eq!(ask(&mut client, &doc, LIB, "LIMIT"), Ok(1));
    client.shutdown();
    #[cfg(unix)]
    {
        // The workspace's folder is a link to where the file is open: what it reaches isn't left behind.
        let link = dir.with_extension("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        std::fs::remove_dir_all(dir.join("deep")).unwrap();
        let main = "import { make } from \"./il\";\nconsole.log(make());";
        std::fs::write(dir.join("im.velt"), main).unwrap();
        let root = Url::from_file_path(&link).unwrap();
        let mut client = Client::start_with(json!({ "capabilities": {}, "rootUri": root }));
        let doc = Url::from_file_path(dir.join("im.velt")).unwrap();
        client.open(&doc, main);
        assert_eq!(ask(&mut client, &doc, main, "make"), Ok(2));
        client.shutdown();
        let _ = std::fs::remove_file(&link);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

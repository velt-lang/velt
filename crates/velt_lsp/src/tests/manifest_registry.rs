//! `package.velt` with a registry that answers ([`source`] stands in for it): requirement
//! diagnostics, version and package-name completion, dependency hover and the update fix.

use std::time::{Duration, Instant};

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri, Client};

/// The registry with packages; any other has none.
const URL: &str = "http://127.0.0.1:1";
/// The same packages, from a registry whose fetches finish before the lookup that started them
/// answers "not yet" ([`source::finishes_at_once`]).
const AT_ONCE_URL: &str = "http://127.0.0.1:2";

/// Answers lookups in unit tests: `sqlite` 0.1.0 and 0.2.0 and `sql-kit` 1.0.0 at [`URL`].
pub mod source {
    use vpm::registry::{Hit, Index, IndexEntry};
    use vpm::Locations;

    const PACKAGES: [(&str, &[&str]); 2] =
        [("sql-kit", &["1.0.0"]), ("sqlite", &["0.1.0", "0.2.0"])];

    fn packages(loc: &Locations) -> &'static [(&'static str, &'static [&'static str])] {
        let url = loc.describe();
        match url == super::URL || url == super::AT_ONCE_URL {
            true => &PACKAGES,
            false => &[],
        }
    }

    /// Whether a lookup in `registry` gets its data before it returns, while still answering
    /// "not yet": the moment a fetch thread finishes between a lookup and anything the server
    /// asks the registry afterwards (#5125).
    pub fn finishes_at_once(registry: &str) -> bool {
        registry == super::AT_ONCE_URL
    }

    pub fn index(loc: &Locations, name: &str) -> Result<Option<Index>, String> {
        let found = packages(loc).iter().find(|(n, _)| *n == name);
        Ok(found.map(|(_, versions)| Index {
            versions: (versions.iter())
                .map(|v| IndexEntry {
                    version: v.to_string(),
                    ..Default::default()
                })
                .collect(),
        }))
    }

    pub fn search(loc: &Locations, query: &str) -> Result<Vec<Hit>, String> {
        let hits = packages(loc).iter().filter(|(n, _)| n.contains(query));
        Ok(hits
            .map(|(name, versions)| Hit {
                name: name.to_string(),
                version: versions[versions.len() - 1].to_string(),
                description: None,
            })
            .collect())
    }
}

/// Repeat `f` until it gives `Some` (registry data arrives in the background).
fn eventually<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn labels(list: &Value) -> Vec<String> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_string())
        .collect()
}

fn manifest(deps: &str) -> String {
    manifest_at(URL, deps)
}

fn manifest_at(url: &str, deps: &str) -> String {
    format!(
        "export const pkg: Package = {{\n  name: \"app\",\n  version: \"0.1.0\",\n  registry: \"{url}\",\n  dependencies: {{ {deps} }},\n}};\n"
    )
}

#[test]
fn requirements_are_checked_against_the_registry() {
    let mut client = Client::start();
    let doc = uri("live_diags/package.velt");
    let text = manifest("sqlite: \"^0.1\", nope: \"1\"");
    client.open(&doc, &text);
    let messages = eventually("registry diagnostics", || {
        let diags = client.diagnostics(&doc);
        let messages: Vec<String> = diags["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["message"].as_str().unwrap().to_string())
            .collect();
        (messages.len() == 2).then_some(messages)
    });
    assert_eq!(
        messages,
        [
            "`sqlite` 0.2.0 is available; `^0.1` does not include it".to_string(),
            format!("package `nope` is not in the registry `{URL}`"),
        ]
    );

    // The quick fix moves the requirement to the newest version.
    let (line, character) = pos_of(&text, "^0.1", 1);
    let range = json!({ "start": { "line": line, "character": character }, "end": { "line": line, "character": character } });
    let actions = client.request(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": doc }, "range": range, "context": { "diagnostics": [] } }),
    );
    assert_eq!(actions[0]["title"], "Use `^0.2.0` for `sqlite`");
    let edit = &actions[0]["edit"]["changes"][doc.as_str()][0];
    assert_eq!(edit["newText"], "^0.2.0");
    client.shutdown();
}

/// A fetch that finishes right after the lookup that started it answered "not yet" still gets
/// the diagnostics published again: the server looks again because a lookup was pending, not
/// because a fetch is still running when it asks (#5125: the published diagnostics stayed
/// without the registry's, and the client waited for ever).
#[test]
fn diagnostics_come_again_when_a_fetch_finished_before_the_server_looked() {
    let mut client = Client::start();
    let doc = uri("live_diags_at_once/package.velt");
    let text = manifest_at(AT_ONCE_URL, "sqlite: \"^0.1\", nope: \"1\"");
    client.open(&doc, &text);
    let first = client.diagnostics(&doc);
    assert_eq!(
        first["diagnostics"].as_array().map(Vec::len),
        Some(0),
        "the first diagnostics are made while every lookup is pending"
    );
    let again = client.diagnostics(&doc);
    let messages: Vec<&str> = (again["diagnostics"].as_array().unwrap().iter())
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        messages,
        [
            "`sqlite` 0.2.0 is available; `^0.1` does not include it".to_string(),
            format!("package `nope` is not in the registry `{AT_ONCE_URL}`"),
        ]
    );
    client.shutdown();
}

#[test]
fn versions_names_and_hover_come_from_the_registry() {
    let mut client = Client::start();
    let doc: Url = uri("live_complete/package.velt");
    let text = manifest("sqlite: \"\", sq");
    client.open(&doc, &text);

    let (line, character) = pos_of(&text, "sqlite: \"", 9);
    let versions = eventually("versions", || {
        let list = client.request("textDocument/completion", at(&doc, line, character));
        (list["isIncomplete"] == false && !labels(&list).is_empty()).then_some(labels(&list))
    });
    assert_eq!(versions, ["^0.2.0", "0.2.0", "0.1.0"]);

    let (line, character) = pos_of(&text, ", sq", 4);
    let names = eventually("package names", || {
        let list = client.request("textDocument/completion", at(&doc, line, character));
        (list["isIncomplete"] == false).then_some(labels(&list))
    });
    assert_eq!(names, ["sql-kit"], "sqlite is already a dependency");

    let (line, character) = pos_of(&text, "sqlite", 2);
    let hover = eventually("hover", || {
        let h = client.request("textDocument/hover", at(&doc, line, character));
        h["contents"]["value"].as_str().map(str::to_string)
    });
    assert_eq!(hover, "**sqlite**  \nnewest: 0.2.0");
    client.shutdown();
}

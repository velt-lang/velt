//! A rename reaches every file that imports the name, whether the document's program has it or not; where one
//! can't be changed, or can't be told, the rename is refused and names the file.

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
    assert_eq!(asked(&files, "make"), Ok(2));
    // Nobody imports these.
    assert_eq!(asked(&files, "LIMIT"), Ok(1));
    assert_eq!(asked(&files, "own"), Ok(1));
}

#[test]
fn one_of_two_importers_asks() {
    let other = "import { make as build } from \"./il\";\nconsole.log(build());";
    let files = [("im.velt", MAIN), ("il.velt", LIB), ("io.velt", other)];
    assert_eq!(asked(&files, "make"), Ok(3));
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
    assert_eq!(asked(&[lib, all, user], "make"), Ok(2));
    assert_eq!(asked(&[lib, all, user], "LIMIT"), Ok(1));
    let one = ("ir.velt", "export { make as build } from \"./il\";");
    assert_eq!(asked(&[lib, one], "make"), Ok(2));
    let whole = (
        "ir.velt",
        "import * as il from \"./il\";\nconsole.log(il.make());",
    );
    assert_eq!(asked(&[lib, whole], "make"), Ok(2));
    // Asked where it is imported through the other file.
    let second = (
        "iv.velt",
        "import { make } from \"./ir\";\nconsole.log(make());",
    );
    assert_eq!(asked(&[user, lib, all, second], "make"), Ok(3));
    // By a list, whose own importers have the name from it.
    let list = ("ir.velt", "export { make } from \"./il\";");
    assert_eq!(asked(&[lib, list, user, second], "make"), Ok(4));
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
    assert_eq!(asked(&[lib, user], "Row"), Ok(2));
    assert_eq!(asked(&[lib, user, ("ix.velt", other)], "Row"), Ok(3));
}

/// A name that comes through `export *` of two modules is the first's: a rename must not give it to those who
/// had the second's.
#[test]
fn the_new_name_is_imported_from_another_module() {
    let beta = ("ib.velt", "export function fresh(): number { return 14; }");
    let both = (
        "ir.velt",
        "export * from \"./il\";\nexport * from \"./ib\";",
    );
    let user = (
        "iu.velt",
        "import { fresh } from \"./ir\";\nconsole.log(fresh());",
    );
    let lib = ("il.velt", LIB);
    let said = asked(&[lib, beta, both, user], "make").expect_err("another function's name");
    assert!(said.contains("iu.velt"), "{said}");
    assert_eq!(asked(&[lib, beta, both], "make"), Ok(1));
}

/// Below the package that holds the file, whatever folder is open: scripts too, and not more files than can
/// be looked through.
#[test]
fn importers_in_a_package_without_an_open_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = tmp.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "package.velt",
        "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"core\", version: \"0.1.0\", paths: { \"@/*\": \"src/*\" } };\n",
    );
    write(
        "examples/package.velt",
        "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"shown\", version: \"0.1.0\", dependencies: { core: { path: \"..\" } } };\n",
    );
    write("src/il.velt", LIB);
    let doc = Url::from_file_path(tmp.path().join("src/il.velt")).unwrap();
    let mut client = Client::start();
    client.open(&doc, LIB);
    assert_eq!(ask(&mut client, &doc, LIB, "make"), Ok(1));
    for (file, text) in [
        ("tools/a.ts", "import { make } from \"../src/il\";"),
        ("src/b.velt", "import { make } from \"@/il\";"),
        ("src/c.velt", "import * as all from \"#il\";"),
        ("examples/src/d.velt", "import { make } from \"core/il\";"),
    ] {
        write(file, text);
        let name = file.split('/').next_back().unwrap();
        left(ask(&mut client, &doc, LIB, "make"), "make", &[name]);
        write(file, "import { make } from \"other/il\";");
        assert_eq!(ask(&mut client, &doc, LIB, "make"), Ok(1), "{file}");
    }
    for k in 0..70 {
        write(&format!("many/m{k}.velt"), "");
    }
    left(
        ask(&mut client, &doc, LIB, "make"),
        "make",
        &["too many files"],
    );
    client.shutdown();
}

/// A file that doesn't parse and has the name as a word: what was read of its imports may not be all.
#[test]
fn an_importer_with_an_error() {
    for broken in [
        "function mess( {\nimport { make } from \"./il\";\nmake(",
        "const m = ( ;\nimport { make } from \"./has space\";",
    ] {
        let said = asked(&[("il.velt", LIB), ("im.velt", broken)], "make");
        left(said, "make", &["im.velt", "syntax error"]);
        let other = broken.replace("make", "remake");
        let files = [("il.velt", LIB), ("im.velt", other.as_str())];
        assert_eq!(asked(&files, "make"), Ok(1));
    }
}

/// Links, from and to.
#[cfg(unix)]
type Links<'a> = &'a [(&'a str, &'a str)];

/// Files, each with its text.
#[cfg(unix)]
type Files<'a> = &'a [(&'a str, &'a str)];

/// Asks for a rename of `make` and one of `LIMIT` in the first of `files`, on disk with `links` between them;
/// with the workspace's folder (`ws`, if there is one) and without.
#[cfg(unix)]
fn asked_on_disk(files: Files, links: Links) -> Vec<[Result<usize, String>; 2]> {
    let tmp = tempfile::tempdir().unwrap();
    for (link, to) in links {
        let link = tmp.path().join(link);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let target = link.parent().unwrap().join(to);
        if !to.ends_with(".velt") {
            std::fs::create_dir_all(target).unwrap();
        }
        std::os::unix::fs::symlink(to, link).unwrap();
    }
    for (name, text) in files {
        let path = tmp.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if files[0].0.starts_with("src/") {
        let package = "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"core\", version: \"0.1.0\" };\n";
        std::fs::write(tmp.path().join("package.velt"), package).unwrap();
    }
    let ws = tmp.path().join("ws");
    let root = Url::from_file_path(if ws.is_dir() { &ws } else { tmp.path() }).unwrap();
    let doc = Url::from_file_path(tmp.path().join(files[0].0)).unwrap();
    let starts = [
        json!({ "capabilities": {} }),
        json!({ "capabilities": {}, "rootUri": root }),
    ];
    let answers = starts.map(|init| {
        let mut client = Client::start_with(init);
        client.open(&doc, LIB);
        let said = ["make", "LIMIT"].map(|name| ask(&mut client, &doc, LIB, name));
        client.shutdown();
        said
    });
    answers.into()
}

/// A folder that hides, one of a build, one of npm, and a link that an importer is behind. (The loader of these
/// tests knows no `../`: here they are found, and changed in `veltc`'s tests.)
#[cfg(unix)]
#[test]
fn importers_behind_links_and_in_hidden_folders() {
    let make = |spec: &str| format!("import {{ make }} from \"{spec}\";\nconsole.log(make());");
    let (up, npm) = (make("../il"), make("../../il"));
    let folder = make("./node_modules/core");
    let cases: [(Files, Links, &str); 5] = [
        (&[("il.velt", LIB), (".example/u.velt", &up)], &[], "u.velt"),
        (&[("il.velt", LIB), ("target/u.velt", &up)], &[], "u.velt"),
        (
            &[("il.velt", LIB), ("node_modules/x/u.velt", &npm)],
            &[],
            "u.velt",
        ),
        // `../il` from where the link is, not from where it leads.
        (
            &[("ws/il.velt", LIB), ("real/deep/use.velt", &up)],
            &[("ws/linked", "../real/deep")],
            "use.velt",
        ),
        (
            &[("src/index.velt", LIB), ("use.velt", &folder)],
            &[("node_modules/core", "../src")],
            "use.velt",
        ),
    ];
    for (files, links, left_behind) in cases {
        for [make, limit] in asked_on_disk(files, links) {
            assert!(make.is_err(), "{files:?} {links:?}: {make:?}");
            // One file, named once.
            let times = make.as_ref().unwrap_err().matches(".velt`").count();
            assert_eq!(times, 1, "{make:?}");
            left(make, "make", &[left_behind]);
            assert_eq!(limit, Ok(1));
        }
    }
    // npm's link to a package of the workspace, which is known with the workspace's folder.
    let linked = make("./node_modules/core/il");
    let files = [("packages/a/il.velt", LIB), ("use.velt", linked.as_str())];
    let said = asked_on_disk(&files, &[("node_modules/core", "../packages/a")]);
    assert_eq!(said[1], [Ok(2), Ok(1)]);
}

/// A module that a link leads to, or that is in a folder one leads to, has other names: which files import it
/// by those isn't told, and nothing it exports is renamed.
#[cfg(unix)]
#[test]
fn a_module_with_a_link_to_it() {
    let cases: [(&str, Links, &str); 5] = [
        ("il.velt", &[("alias.velt", "il.velt")], "alias.velt`"),
        (
            "il.velt",
            &[("sub/index.velt", "../il.velt")],
            "sub/index.velt`",
        ),
        ("ws/linked/il.velt", &[("ws/linked", "../real")], "linked`"),
        ("src/index.velt", &[("other", "src")], "other`"),
        // A folder in itself.
        ("il.velt", &[("again", ".")], "again`"),
    ];
    for (module, links, link) in cases {
        let answers = asked_on_disk(&[(module, LIB)], links);
        // (Without the workspace's folder nothing is known of a link beside the module's own.)
        let known = if module.starts_with("ws/") { 1 } else { 0 };
        for said in answers.into_iter().skip(known).flatten() {
            let said = said.expect_err("a link leads to it");
            assert!(said.contains("also reached through the link"), "{said}");
            assert!(said.contains(link), "{said}");
        }
    }
    // One to something else.
    let files = [("ws/il.velt", LIB), ("real/a.velt", "console.log(1);")];
    let said = asked_on_disk(&files, &[("ws/linked", "../real")]);
    assert_eq!(said, [[Ok(1), Ok(1)], [Ok(1), Ok(1)]]);
}

#[test]
fn importers_that_are_not_open() {
    let dir = std::env::temp_dir().join(format!("velt-importers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("il.velt"), LIB).unwrap();
    for k in 0..5 {
        std::fs::write(dir.join(format!("u{k}.velt")), MAIN).unwrap();
    }
    let doc = Url::from_file_path(dir.join("il.velt")).unwrap();
    let root = Url::from_file_path(&dir).unwrap();
    let mut client = Client::start_with(json!({ "capabilities": {}, "rootUri": root }));
    client.open(&doc, LIB);
    let said = ask(&mut client, &doc, LIB, "make");
    assert_eq!(said, Ok(6));
    assert_eq!(ask(&mut client, &doc, LIB, "LIMIT"), Ok(1));
    client.shutdown();
    #[cfg(unix)]
    {
        // The workspace's folder is a link to where the file is open: what it reaches isn't left behind.
        let link = dir.with_extension("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        (0..5).for_each(|k| std::fs::remove_file(dir.join(format!("u{k}.velt"))).unwrap());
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

/// What is written in each file, and in what order the importers are found makes no difference.
#[test]
fn every_importer_is_changed() {
    let files = [
        ("il.velt", LIB),
        ("ia.velt", "export { make } from \"./il\";\nexport { make as built } from \"./il\";"),
        ("ib.velt", "import { make } from \"./ia\";\nconst o = { make };\nconsole.log(o.make());"),
        ("ic.velt", "import { make as m, built } from \"./ia\";\nconsole.log(m(), built());"),
        ("id.velt", "import * as il from \"./il\";\nfunction make(): number { return 3; }\nconsole.log(il.make(), make());"),
        ("ie.velt", "import { LIMIT } from \"./il\";\nconsole.log(LIMIT, \"make\");"),
    ];
    let wanted = [
        ("il.velt", LIB.replace("make", "fresh")),
        ("ia.velt", "export { fresh } from \"./il\";\nexport { fresh as built } from \"./il\";".into()),
        ("ib.velt", "import { fresh } from \"./ia\";\nconst o = { make: fresh };\nconsole.log(o.make());".into()),
        ("ic.velt", "import { fresh as m, built } from \"./ia\";\nconsole.log(m(), built());".into()),
        ("id.velt", "import * as il from \"./il\";\nfunction make(): number { return 3; }\nconsole.log(il.fresh(), make());".into()),
    ];
    let mut client = Client::start();
    for (name, text) in files {
        client.open(&uri(name), text);
    }
    let (line, col) = pos_of(LIB, "make", 0);
    let mut params = at(&uri("il.velt"), line, col);
    params["newName"] = json!("fresh");
    let answer = client.request_raw("textDocument/rename", params);
    let edit = answer.response_result.expect("a rename");
    let changes = edit["changes"].as_object().unwrap();
    assert_eq!(changes.len(), wanted.len(), "{changes:?}");
    for (name, wanted) in wanted {
        let text = files.iter().find(|f| f.0 == name).unwrap().1;
        let after = super::applied(text, &changes[uri(name).as_str()]);
        assert_eq!(after, wanted, "{name}");
    }
    client.shutdown();
}

/// An importer whose program can't take the new name: it has another thing of that name.
#[test]
fn an_importer_that_has_the_new_name() {
    let user = "import { make } from \"./il\";\nconst fresh = 1;\nconsole.log(make(), fresh);";
    let said = asked(&[("il.velt", LIB), ("iu.velt", user)], "make").expect_err("two things");
    assert!(said.contains("iu.velt"), "{said}");
}

/// An importer with changes that aren't saved is what the editor shows: one that imports the name only there
/// is changed there, and one that imports it only on disk isn't.
#[test]
fn an_importer_that_is_not_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let (longer, without) = (format!("// More.\n\n{MAIN}"), "console.log(1);");
    let files = [
        ("il.velt", LIB, LIB),
        ("im.velt", without, longer.as_str()),
        ("io.velt", MAIN, without),
    ];
    let of = |name: &str| Url::from_file_path(tmp.path().join(name)).unwrap();
    let root = Url::from_file_path(tmp.path()).unwrap();
    let mut client = Client::start_with(json!({ "capabilities": {}, "rootUri": root }));
    for (name, saved, shown) in files {
        std::fs::write(tmp.path().join(name), saved).unwrap();
        client.open(&of(name), shown);
    }
    let (line, col) = pos_of(LIB, "make", 0);
    let mut params = at(&of("il.velt"), line, col);
    params["newName"] = json!("fresh");
    let answer = client.request_raw("textDocument/rename", params);
    let edit = answer.response_result.expect("a rename");
    let changes = edit["changes"].as_object().unwrap();
    assert_eq!(changes.len(), 2, "{changes:?}");
    let after = super::applied(&longer, &changes[of("im.velt").as_str()]);
    assert_eq!(after, longer.replace("make", "fresh"));
    client.shutdown();
}

/// The workspace is opened by a path with a link in it, as every temporary folder of macOS has: its files on
/// disk are walked by their real paths. Also where the module isn't saved yet, which has no real path.
#[cfg(unix)]
#[test]
fn importers_in_a_workspace_opened_through_a_link() {
    let up = "import { make } from \"../il\";\nconsole.log(make());";
    let folder = "import { make } from \"..\";\nconsole.log(make());";
    for (module, user) in [("il.velt", up), ("index.velt", folder)] {
        for saved in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let ws = tmp.path().join("real/ws");
            std::fs::create_dir_all(ws.join("deep")).unwrap();
            std::fs::write(ws.join("deep/u.velt"), user).unwrap();
            if saved {
                std::fs::write(ws.join(module), LIB).unwrap();
            }
            std::os::unix::fs::symlink("real", tmp.path().join("link")).unwrap();
            let opened = tmp.path().join("link/ws");
            let root = Url::from_file_path(&opened).unwrap();
            let doc = Url::from_file_path(opened.join(module)).unwrap();
            let mut client = Client::start_with(json!({ "capabilities": {}, "rootUri": root }));
            client.open(&doc, LIB);
            let said = ask(&mut client, &doc, LIB, "make");
            left(said, "make", &["deep/u.velt"]);
            assert_eq!(ask(&mut client, &doc, LIB, "LIMIT"), Ok(1));
            client.shutdown();
        }
    }
}

/// Files that are open but not on disk, nor the folder they are to be in, below a link: with that folder
/// open in the editor by either path, and with none.
#[cfg(unix)]
#[test]
fn importers_that_are_not_saved_in_a_folder_behind_a_link() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("real")).unwrap();
    std::os::unix::fs::symlink("real", tmp.path().join("link")).unwrap();
    let ws = |by: &str| Url::from_file_path(tmp.path().join(by).join("not/yet")).unwrap();
    let starts = [
        json!({ "capabilities": {} }),
        json!({ "capabilities": {}, "rootUri": ws("link") }),
        json!({ "capabilities": {}, "rootUri": ws("real") }),
    ];
    for init in starts {
        let of = |name: &str| Url::parse(&format!("{}/{name}", ws("link"))).unwrap();
        let mut client = Client::start_with(init.clone());
        client.open(&of("il.velt"), LIB);
        client.open(&of("im.velt"), MAIN);
        let said = ask(&mut client, &of("il.velt"), LIB, "make");
        assert_eq!(said, Ok(2), "{init}");
        client.shutdown();
    }
}

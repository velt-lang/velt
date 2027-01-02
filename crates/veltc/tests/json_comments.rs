//! Which programs have a JSON reader's own wording of a fault (velt_sema `json_options.rs`): only those that
//! may read text with comments or trailing commas in it, as any other fault has Node's message.

use std::path::Path;

mod no_window;
mod test_dir;

/// Does the program `main` of `dir` have that code?
fn words_faults(dir: &Path) -> bool {
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir)
        .env("VELT_PREBUILT_HOOKS", "0")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(vir.contains("nodeSyntaxMessage"), "no JSON is read");
    vir.contains("characterDetail")
}

fn has(src: &str) -> bool {
    let dir = test_dir::TestDir::new();
    let text = format!("type P = {{ n: number }};\nconst text = '{{\"n\":1}}';\n{src}\n");
    std::fs::write(dir.path().join("main.velt"), text).unwrap();
    words_faults(dir.path())
}

#[test]
fn a_program_without_these_options_has_none() {
    for src in [
        "console.log(JSON.parse<P>(text).n);",
        "const p = JSON.parse(text) as P; console.log(p.n);",
        "console.log(JSON.parse<P>(text, { maxDepth: 4, unknownKeys: \"reject\" }).n);",
        "console.log(JSON.parse<P>(text, null).n);",
    ] {
        assert!(!has(src), "{src}");
    }
}

#[test]
fn one_that_may_allow_them_has_it() {
    for src in [
        "console.log(JSON.parse<P>(text, { comments: \"skip\" }).n);",
        "const p = JSON.parse(text, { trailingCommas: true }) as P; console.log(p.n);",
        "const o: JsonParseOptions = { trailingCommas: true }; console.log(JSON.parse<P>(text, o).n);",
        "const o: JsonParseOptions = {}; console.log(JSON.parse<P>(text, { ...o, maxDepth: 3 }).n);",
        "function read<T>(t: string, o: JsonParseOptions): T { return JSON.parse<T>(t, o); } console.log(read<P>(text, {}).n);",
        "const a: [string, JsonParseOptions] = [text, { comments: \"skip\" }]; console.log(JSON.parse<P>(...a).n);",
        "const a: [string, JsonParseOptions] = [text, { comments: \"skip\" }]; const p: P = JSON.parse.apply(JSON, a); console.log(p.n);",
        // Given on as a function, which may be called with any.
        "const read: (t: string, o: JsonParseOptions | null) => JsonValue = JSON.parseValue; console.log(JSON.parse<P>(text).n, read(text, null).len());",
    ] {
        assert!(has(src), "{src}");
    }
}

/// The program allows none, a package of it does.
#[test]
fn a_package_that_allows_them_brings_it() {
    let dir = test_dir::TestDir::new();
    let write = |file: &str, text: &str| {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "package.velt",
        "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"app\", version: \"0.1.0\", dependencies: { conf: { path: \"conf\" } } };\n",
    );
    write(
        "conf/package.velt",
        "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"conf\", version: \"0.1.0\" };\n",
    );
    write(
        "conf/src/lib.velt",
        "export function conf<T>(text: string): T {\n  return JSON.parse<T>(text, { comments: \"skip\" });\n}\n",
    );
    write(
        "main.velt",
        "import { conf } from \"conf\";\ntype P = { n: number };\nconsole.log(JSON.parse<P>('{\"n\":1}').n, conf<P>('{\"n\":2} // two').n);\n",
    );
    assert!(words_faults(dir.path()));
}

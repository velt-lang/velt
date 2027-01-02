//! What the `any` tables answer about a value (velt_vir lower/any_reflect_asked.rs) in programs that come
//! to ask more: a build that starts from what an earlier one kept has the answers all the same.

mod no_window;
mod test_dir;

/// A program with a `Proxy` that holds a class instance, an object, a list and a map as `any`, and `code`.
fn src(code: &str) -> String {
    format!(
        "class Row {{ name: string = \"r\"; size: number = 2; toJSON(): any {{ return [this.size]; }} }}
const held: any[] = [new Row(), {{ a: 1, b: \"x\" }}, [1, 2], new Map<string, number>([[\"k\", 1]])];
const p = new Proxy({{ n: 1 }}, {{
  get(t: any, k: string | symbol, r: any): any {{ return Reflect.get(t, k, r); }},
}});
console.log(p.n, held.length, `${{held[1]}}`);
{code}
"
    )
}

/// What `velt` with `args` prints for the program in `dir`.
fn velt(dir: &test_dir::TestDir, args: &[&str]) -> String {
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

const JSON: &str = "for (const v of held) { console.log(JSON.stringify(v)); }
console.log(JSON.stringify(p as any));";
const JSON_OUT: &str = "[2]\n{\"a\":1,\"b\":\"x\"}\n[1,2]\n{}\n{\"n\":1}\n";
/// Asked by a function held as a value, which nothing calls by its name.
const HELD: &str = "const say: ((v: any) => string)[] = [(v) => JSON.stringify(v)];
for (const f of say) { console.log(f(held[1])); }";
/// The names of what an `any` lists, and nothing else.
const NAMES: &str = "const view = held[1] as Record<string, any>;
for (const k in view) { console.log(k); }
delete view[\"c\"];";

#[test]
fn a_program_that_comes_to_ask_more_is_answered() {
    let dir = test_dir::TestDir::new();
    let start = "1 4 [object Object]\n";
    let edits = [
        ("", ""),
        (NAMES, "a\nb\n"),
        (HELD, "{\"a\":1,\"b\":\"x\"}\n"),
        (JSON, JSON_OUT),
        ("", ""),
    ];
    for (code, prints) in edits {
        std::fs::write(dir.path().join("main.velt"), src(code)).unwrap();
        let out = velt(&dir, &["run", "main.velt"]);
        assert_eq!(out, format!("{start}{prints}"), "{code}");
    }
}

/// The JSON of a proxy, which is the largest thing an answer brings, is there only when it is asked.
#[test]
fn json_of_a_proxy_is_there_only_when_asked() {
    for (code, asked) in [("", false), (NAMES, false), (HELD, true), (JSON, true)] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src(code)).unwrap();
        let vir = velt(&dir, &["build", "main.velt", "--emit", "vir"]);
        assert!(vir.contains(" _Ganyreflect_3Row("), "the slot: {code}");
        let json = (vir.lines()).any(|l| l.starts_with("fn#") && l.contains("proxyJson"));
        assert_eq!(json, asked, "{code}");
    }
}

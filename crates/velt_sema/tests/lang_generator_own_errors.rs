//! A generator given to an iterable type that names no error: what calls through `any` throw in it
//! is no compile error (`throws::any_endings`), an error of its own beside one is, also when it is an
//! `any` itself.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::{load_src, ok_src};

const CALLS: &str = r#"
function boom(n: number): number { if (n > 1) throw new Error("boom"); return n; }
const table: any = { boom };
const own: any = new Error("own");
const proxy = new Proxy({ a: 1 }, {});
"#;

fn read(throws: &str) -> String {
    format!(
        "{CALLS}function* mine(x: number): Generator<number> {{ yield table.boom(x) as number; {throws} }}
const all: Iterable<number> = mine(1);
try {{ for (const v of all) console.log(v, proxy.a, own); }} catch (e) {{ console.log(\"caught\"); }}
"
    )
}

#[test]
fn an_error_of_its_own_is_reported() {
    // Whose the `any` is, is clear while bodies are checked: the program is not checked again for it
    // (three rounds, and as many in each check started over).
    let before = velt_sema::check_rounds();
    ok_src(&read(""));
    assert_eq!(velt_sema::check_rounds() - before, 1);
    // Refused where it is given away, whichever check says so first.
    for (throws, name) in [
        ("if (x > 0) throw own;", "any"),
        ("if (x > 0) throw new RangeError(\"own\");", "RangeError"),
    ] {
        let (_, diags) = load_src(&read(throws)).check();
        let errors: Vec<String> = (diags.iter().filter(|d| d.is_error()))
            .map(|d| format!("{} {}", d.message, d.notes.join(" ")))
            .collect();
        assert_eq!(errors.len(), 1, "{throws}: {errors:?}");
        assert!(errors[0].contains(name), "{throws}: {errors:?}");
    }
}

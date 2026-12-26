//! What a plain `catch (e)` is asked that tells nothing of an `Error` (#7066): a warning each, and no
//! error, for the caught error, its copies and what returns it (golden lang/caught_value_decides runs
//! them). Nothing is said where the program writes the type.

mod common;

use common::programs::load_src;

const RAISE: &str = "function raise(v: any): void { throw v; }\n";

/// What the warnings of `body`, in the `catch` of a program without errors, say is asked.
fn asked(clause: &str, body: &str) -> Vec<String> {
    let src = format!("{RAISE}try {{ raise(1); }} catch ({clause}) {{ {body} }}");
    let l = load_src(&src);
    let (p, d) = l.check();
    assert!(
        p.is_some() && d.iter().all(|d| !d.is_error()),
        "unexpected errors:\n{}",
        l.render(&d)
    );
    (d.iter())
        .filter_map(|d| d.message.split_once(" tells nothing here"))
        .map(|(what, _)| what.to_string())
        .collect()
}

#[test]
fn each_test_that_tells_nothing_of_an_error_is_a_warning() {
    for (body, what) in [
        ("if (e) console.log(1);", "this condition"),
        ("console.log(!e);", "this condition"),
        ("console.log(e ? 1 : 2);", "this condition"),
        ("console.log(e ?? \"x\");", "`??`"),
        ("console.log(e || \"x\");", "`||`"),
        ("console.log(e && 1);", "`&&`"),
        ("switch (e) { default: console.log(1); }", "`switch`"),
        (
            "switch (typeof e) { default: console.log(1); }",
            "a `switch` on its `typeof`",
        ),
        (
            "console.log(typeof e === \"string\");",
            "`typeof` compared with \"string\"",
        ),
        ("console.log(e === null);", "a comparison with `null`"),
        ("console.log(Array.isArray(e));", "`Array.isArray`"),
        ("const a = e; if (a) console.log(1);", "this condition"),
        (
            "let a = e; const f = () => typeof a !== \"number\"; console.log(f());",
            "`typeof` compared with \"number\"",
        ),
        (
            "const a = e; switch (typeof a) { default: console.log(1); }",
            "`switch`",
        ),
    ] {
        assert_eq!(asked("e", body), [what], "{body}");
    }
}

#[test]
fn a_test_an_error_may_pass_or_of_a_written_type_is_none() {
    for body in [
        "console.log(typeof e === \"object\", typeof e);",
        "console.log(e instanceof RangeError, e.message, `${e}`);",
        "const z: Error = e; if (z) console.log(1);",
        "const z: any = e; if (z) console.log(z ?? 1);",
    ] {
        assert!(asked("e", body).is_empty(), "{body}");
    }
    for clause in ["e: unknown", "e: any"] {
        let body = "if (e) console.log(typeof e === \"string\", e ?? 1);";
        assert!(asked(clause, body).is_empty(), "{clause}");
    }
}

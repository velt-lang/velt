//! JSX written to an output (docs/internals/contracts/jsx.md "Writing to an output"), through the golden test
//! runtimes `tests/golden/lang/_jsx_write`: which definitions there are, and what is said of a function that
//! has two.

mod common;

use common::programs::{load_src_at, repo_root, Loaded};
use velt_sema::hir::{Def, Program};

fn load(src: &str) -> Loaded {
    load_src_at(&repo_root().join("tests/golden/lang/main.velt"), src)
}

fn functions(p: &Program) -> Vec<String> {
    let of = |d: &Def| match d {
        Def::Fn(f) => Some(f.name.clone()),
        _ => None,
    };
    p.defs.iter().filter_map(of).collect()
}

const PAGE: &str = "function Row(props: { n: number }) { return <li>{props.n}</li>; }
function Late(props: { n: number }) { try { return <li>{props.n}</li>; } catch (e) { return <i />; } }
function Plain(props: { n: number }) { const li = <li />; return li; }
function Local(props: { n: number }) { function f() { return 1; } return <li>{f()}</li>; }
async function Slow(props: { n: number }) { return <li />; }
function row(props: { n: number }) { return <li />; }
function main() { console.log(Row({ n: 1 }), Late({ n: 1 }), Plain({ n: 1 }), Local({ n: 1 }), row({ n: 1 })); }
";

/// Only where the runtime asks, and only of a function whose JSX can be written.
#[test]
fn a_tag_that_can_be_written_has_a_second_definition() {
    let seconds = |runtime: &str| -> Vec<String> {
        let l = load(&format!(
            "/** @jsxImportSource ./_jsx_write/{runtime} */\n{PAGE}"
        ));
        let (p, d) = l.check();
        let names = functions(&p.unwrap_or_else(|| panic!("{}", l.render(&d))));
        let second = names.into_iter().filter(|n| n.contains("(JSX"));
        second
            .map(|n| n.rsplit("::").next().unwrap_or_default().to_string())
            .collect()
    };
    assert_eq!(seconds("out"), ["Row (JSX out)"]);
    assert_eq!(seconds("objects"), [""; 0]);
}

/// An error in a function that is checked twice is said once, whichever pass finds it.
#[test]
fn an_error_in_a_function_with_two_definitions_is_said_once() {
    for (function, what) in [
        ("function F(props: { n: number }) { return <li>{props.m}</li>; }", "no field `m`"),
        (
            "function F(props: { n: number }) { let u: number; return <li>{u}</li>; }",
            "uninitialized variable `u`",
        ),
        (
            "function F<T>(props: { n: T[]; f: (n: T) => string }) { return <p>{props.n.map((n) => <b>{props.f(n)}</b>)}</p>; }",
            "cannot use `props` here",
        ),
    ] {
        let l = load(&format!(
            "/** @jsxImportSource ./_jsx_write/out */\n{function}\nfunction main() {{}}\n"
        ));
        let (_, d) = l.check();
        let said = l.render(&d);
        assert_eq!(said.matches(what).count(), 1, "{what}:\n{said}");
    }
}

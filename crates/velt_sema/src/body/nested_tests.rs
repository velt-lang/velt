//! Which bodies are checked inside another's: each question that needs a callee's body checked first
//! ties the two together, so a check can't take them one by one (#7066).

use std::cell::RefCell;

use super::notes::{Node, Of};
use crate::ctx::Ctx;
use crate::script_locals::sema_tests::programs;
use crate::{CheckOptions, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

thread_local! {
    /// The program's functions whose bodies this thread checked inside another body.
    static NESTED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// `node`, which was checked inside another body, is done.
pub(super) fn note(cx: &Ctx, node: &Node) {
    if let Of::Body(d, _) = &node.of {
        let f = cx.fn_info(*d);
        if !cx.scopes[f.module].is_std {
            NESTED.with_borrow_mut(|n| n.push(f.name.clone()));
        }
    }
}

/// The functions of `src` whose bodies its check checked inside another's.
fn nested(src: &str) -> Vec<String> {
    let l = programs::load_src(src);
    let (modules, root) = (&l.modules, l.root);
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, || {
                let (opts, budget) = (CheckOptions::default(), SEMA_STACK_BUDGET);
                let (out, _) = crate::check_timed(modules, root, opts, &[], None, None, budget);
                assert!(!out.1.iter().any(|d| d.is_error()), "{src}");
                NESTED.take()
            })
            .expect("sema thread")
            .join()
            .expect("sema thread")
    })
}

/// `main` calls `first`, which calls the next, all with written results, in a `try` with `handler`.
fn program(handler: &str) -> String {
    format!(
        "class Refused extends Error {{}}
function main(): void {{
  try {{
    console.log(first(1));
  }} catch (e) {{ {handler} }}
}}
function first(n: number): number {{ return second(n) + 1; }}
function second(n: number): number {{
  if (n > 5) {{ throw new Refused(\"no\"); }}
  return n;
}}
"
    )
}

/// What a `try` throws is asked of its callees only by a `throw` in the handler.
#[test]
fn a_catch_checks_no_callee_inside_its_function() {
    for handler in [
        "console.log(\"failed\", e);",
        "if (e instanceof Refused) { console.log(e.message); }",
        "const { message } = e; console.log(message);",
        "console.log(\"failed\");",
    ] {
        assert_eq!(nested(&program(handler)), Vec::<String>::new(), "{handler}");
    }
    let rethrows = nested(&program("console.log(e); throw e;"));
    assert!(
        rethrows.iter().any(|n| n.ends_with("first")),
        "what is thrown again is what they throw: {rethrows:?}"
    );
}

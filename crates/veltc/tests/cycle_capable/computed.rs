//! When a build computes the cycle-capable set: on request, or on every pass of a program with
//! the cycle collector.

use super::{has, has_closures, vir_and_stderr};

#[test]
fn only_a_build_that_asks_for_the_set_computes_it_and_the_program_is_the_same() {
    // A program without the collector (no class whose fields may hold counted values) has no
    // code that reads the set: a build computes it only for the report (and the lint), since on
    // every build the analysis cost 2.3% of a debug build's lowering at 10k lines and 8.8% at 100k
    // (#5278). Asking changes nothing in the program.
    let src = "function main() {
                 const handlers: (() => number)[] = [];
                 handlers.push((): number => handlers.length);
                 console.log(handlers[0]());
               }";
    let profile = ("VELT_LOWER_PROFILE", "1");
    let (plain, plain_err) = vir_and_stderr(src, &[profile]);
    let (asked, asked_err) = vir_and_stderr(src, &[profile, ("VELT_DEBUG_COUNTED", "1")]);
    assert!(
        passes(&plain_err, "cycle-capable set not computed") > 0,
        "{plain_err}"
    );
    assert_eq!(
        passes(&plain_err, "cycle-capable set computed"),
        0,
        "{plain_err}"
    );
    assert!(
        passes(&asked_err, "cycle-capable set computed") > 0,
        "{asked_err}"
    );
    assert_eq!(passes(&asked_err, "set not computed"), 0, "{asked_err}");
    let line = (asked_err.lines())
        .find_map(|l| l.strip_prefix("velt: cycle-capable types:"))
        .unwrap_or_else(|| panic!("no cycle-capable types reported:\n{asked_err}"));
    assert!(has_closures(line), "{line}");
    assert_eq!(
        plain, asked,
        "the program's VIR depends on whether the set was asked for"
    );
}

#[test]
fn a_program_with_the_collector_computes_the_set_on_every_build() {
    // A cycle-capable class's allocation, release and free read the set (`Cx::tracked_class`),
    // so a program that has the collector computes it on every pass, asked for or not.
    let src = "class TreeNode {
                 parent: TreeNode | null = null;
                 children: TreeNode[] = [];
                 add(c: TreeNode) { c.parent = this; this.children.push(c); }
               }
               function main() {
                 const root = new TreeNode();
                 const kid = new TreeNode();
                 root.add(kid);
                 console.log(kid.parent === root);
               }";
    let profile = ("VELT_LOWER_PROFILE", "1");
    let (plain, plain_err) = vir_and_stderr(src, &[profile]);
    let (asked, asked_err) = vir_and_stderr(src, &[profile, ("VELT_DEBUG_COUNTED", "1")]);
    assert!(
        passes(&plain_err, "cycle-capable set computed") > 0,
        "{plain_err}"
    );
    assert_eq!(passes(&plain_err, "set not computed"), 0, "{plain_err}");
    let line = (asked_err.lines())
        .find_map(|l| l.strip_prefix("velt: cycle-capable types:"))
        .unwrap_or_else(|| panic!("no cycle-capable types reported:\n{asked_err}"));
    assert!(has(line.trim(), "class TreeNode"), "{line}");
    assert_eq!(
        plain, asked,
        "the program's VIR depends on whether the set was asked for"
    );
}

/// The `VELT_LOWER_PROFILE` lines of passes that say `what` about the cycle-capable set.
fn passes(err: &str, what: &str) -> usize {
    (err.lines())
        .filter(|l| l.starts_with("velt-lower: pass ") && l.ends_with(what))
        .count()
}

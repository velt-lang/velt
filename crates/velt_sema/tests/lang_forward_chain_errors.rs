//! A chain of closures written before what they call (`const a = () => b(); const b = () =>
//! c(); …`) whose types can't be inferred: each link is reported once, in source order. The
//! pre-pass that checks a chain's links from the last one first (`forward_trials`) reports
//! nothing itself; the trial at each link's first use does.

mod common;

use common::programs::err_src;

/// The `type annotation needed` errors of `e`, by name, in the order reported.
fn needed(e: &str) -> Vec<&str> {
    e.lines()
        .filter_map(|l| l.split("type annotation needed for `").nth(1))
        .filter_map(|r| r.split('`').next())
        .collect()
}

#[test]
fn an_uninferable_chain_reports_each_link_once() {
    let e = err_src(
        "function main(): void {
           const a = () => b();
           const b = () => c();
           const c = () => k;
           try { a(); } catch (e) {}
           const k = a;
         }
         main();",
    );
    assert_eq!(needed(&e), ["b", "c", "k"], "{e}");
    assert_eq!(e.matches("error:").count(), 3, "{e}");
}

#[test]
fn a_longer_uninferable_chain_reports_each_link_once() {
    let e = err_src(
        "function main(): void {
           const a = () => b();
           const b = () => c();
           const c = () => d();
           const d = () => e();
           const e = () => k;
           console.log('x');
           const k = a;
         }
         main();",
    );
    assert_eq!(needed(&e), ["b", "c", "d", "e", "k"], "{e}");
    assert_eq!(e.matches("error:").count(), 5, "{e}");
}

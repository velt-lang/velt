//! Which constants that name themselves are closure groups of their own.

use super::rewrite;
use crate::to_rewrite::{tests::module, Looks};

/// The groups made of `body`, a function's, each with its members and what they capture.
fn groups(body: &str) -> Vec<String> {
    let src = format!("function run(f: () => void) {{}}\nfunction one(k: number) {{ {body} }}");
    let made = rewrite(&[module(&src)], &Looks::default());
    let groups = made.map(|m| m.groups).unwrap_or_default();
    (groups.iter())
        .map(|g| {
            assert_eq!(g.names.len(), g.arrows.len(), "{src}");
            format!("{} of {}", g.names.join(" "), g.captures.join(" "))
        })
        .collect()
}

#[test]
fn a_constant_that_hands_itself_on_is_a_group() {
    for (body, want) in [
        ("const f = () => { if (k > 1) { run(f); } };", "f of k"),
        (
            "let n = 0; const f = (): number => { n++; run(f); return n; };",
            "f of n",
        ),
        (
            "const f = async (x: number) => { if (x > k) { run(f); } };",
            "f of k",
        ),
        (
            "{ const f = (): (() => void)[] => [f, () => run(k > 1 ? f : f)]; }",
            "f of k",
        ),
        (
            "run(() => { const a = k; const f = () => { if (a > 0) { run(f); } }; f(); });",
            "f of a",
        ),
    ] {
        assert_eq!(groups(body), [want], "{body}");
    }
}

#[test]
fn others_stay_as_they_are() {
    for body in [
        // Only called, which needs no value of it.
        "const f = (n: number): number => (n > k ? n : f(n + 1)); f(1);",
        // It captures nothing else.
        "const f = () => { run(f); };",
        // Its type isn't written, or is the constant's.
        "const f = () => { run(f); return k; };",
        "const f: () => void = () => { if (k > 1) { run(f); } };",
        // Another variable of the name, one it assigns, and a later one.
        "const f = (f: () => void) => { if (k > 1) { run(f); } };",
        "let f = () => { if (k > 1) { run(f); } };",
        "const f = () => { if (later > 1) { run(f); } }; const later = k;",
        "class C { m() { const f = () => { if (this.n > k) { run(f); } }; } n = 1; }",
    ] {
        assert_eq!(groups(body), Vec::<String>::new(), "{body}");
    }
}

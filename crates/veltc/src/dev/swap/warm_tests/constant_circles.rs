//! Edits that make a module constant depend on itself. Each version is compared with a cold build, as every reload
//! of a `Differential` is.

use super::differential::{edit, refused, Reload};

const WHY: &str = "may depend on itself";

fn warm(src: &str, from: &str, to: &str) {
    let out = edit(src, from, to);
    assert!(out.iter().all(|r| matches!(r, Reload::Warm)), "{out:?}");
}

const CALLED: &str = "const made = mid(3);
const other = 4;
function mid(k: number): number { return low(k) + 1; }
function low(k: number): number { return k; }
function main() { console.log(mid(1), low(1), made, other); }
";

/// Its value is asked for by a function that gives it.
#[test]
fn a_constant_read_by_what_its_initializer_calls() {
    refused(&edit(CALLED, "low(k) + 1", "low(k) + made"), WHY);
    refused(&edit(CALLED, "return k;", "return k + made;"), WHY);
    warm(CALLED, "return k;", "return k + other;");
}

/// The circle is closed by the initializer.
#[test]
fn an_initializer_that_calls_what_reads_the_constant() {
    let src = "const made: number = low(3);
function mid(k: number): number { return k + made; }
function low(k: number): number { return k; }
function main() { console.log(mid(1), low(1), made); }
";
    refused(&edit(src, "= low(3)", "= mid(3)"), WHY);
    warm(src, "= low(3)", "= low(4)");
}

/// A function value of the initializer runs later: only a result that isn't written is asked for.
#[test]
fn a_constant_read_by_what_its_function_values_call() {
    let src =
        "class App { n = 1; run: () => void; constructor(run: () => void) { this.run = run; } }
const app = new App(() => pressed());
function pressed(): void { console.log(\"pressed\"); }
function main() { app.run(); console.log(app.n); }
";
    let reads = "console.log(app.n, \"pressed\")";
    warm(src, "console.log(\"pressed\")", reads);
    let inferred = src.replace("pressed(): void", "pressed()");
    refused(&edit(&inferred, "console.log(\"pressed\")", reads), WHY);
}

/// A module `let` may be initialized by any call: of what it calls, only a result that isn't written is asked for.
#[test]
fn a_let_read_by_what_its_initializer_calls() {
    let src = CALLED.replace("const made", "let made");
    warm(&src, "low(k) + 1", "low(k) + made");
    let inferred = src.replace("mid(k: number): number", "mid(k: number)");
    refused(&edit(&inferred, "low(k) + 1", "low(k) + made"), WHY);
}

/// The circle was there, and the check goes round it once the result isn't written: an edit of more than the body.
#[test]
fn a_result_no_longer_written_is_asked_for() {
    let src =
        "function kept(run: () => void): { run: () => void; n: number } { return { run, n: 1 }; }
const app = kept(() => pressed());
function pressed(): void { console.log(app.n); }
function main() { app.run(); }
";
    let out = edit(src, "pressed(): void", "pressed()");
    assert!(matches!(out[0], Reload::Refused(_)), "{out:?}");
}

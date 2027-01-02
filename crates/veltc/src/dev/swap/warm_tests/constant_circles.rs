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

/// Of what `typeof` is asked, the checked code has only the text.
#[test]
fn a_constant_read_in_a_typeof() {
    refused(
        &edit(CALLED, "return k;", "return k + (typeof made).length;"),
        WHY,
    );
    let value = "const f = () => typeof made; return k + f().length;";
    refused(&edit(CALLED, "return k;", value), WHY);
    let ty = "const seen: typeof made | null = null; return seen ?? k;";
    refused(&edit(CALLED, "return k;", ty), WHY);
    let held = "class S { static readonly made = mid(3); }
function mid(k: number): number { return k + 1; }
function main() { console.log(mid(1), S.made); }
";
    refused(&edit(held, "k + 1", "k + (typeof S.made).length"), WHY);
}

/// Functions that write no result type and call each other.
#[test]
fn functions_that_come_to_call_each_other() {
    let src = "function even(k: number) { return k <= 0 ? k : odd(k - 1); }
function odd(k: number) { return k <= 0 ? 0 : k; }
function main() { console.log(even(4), odd(3)); }
";
    let (from, to) = ("0 : k;", "0 : even(k - 1);");
    let why = "without a result type call each other";
    refused(&edit(src, from, to), why);
    let written = src.replace("odd(k: number)", "odd(k: number): number");
    warm(&written, from, to);
    warm(src, from, "0 : k + 1;");
}

/// One given as a value may be called where it is given to, whatever result it writes.
#[test]
fn a_constant_read_by_a_function_its_initializer_gives_on() {
    for keyword in ["const", "let"] {
        let src = format!(
            "function id<T>(x: T, f: (x: T) => number): number {{ return f(x); }}
{keyword} made = id(3, mid);
function mid(k: number): number {{ return k + 1; }}
function main() {{ console.log(mid(1), made); }}
"
        );
        refused(&edit(&src, "return k + 1;", "return k + made;"), WHY);
    }
    let held = "let made = { f: mid, n: 1 };
function mid(k: number): number { return k + 1; }
function main() { console.log(made.f(1), made.n); }
";
    refused(&edit(held, "return k + 1;", "return k + made.n;"), WHY);
}

/// A constant that its own function values read is in the module state already, and a way more through them
/// changes nothing (`self_consts`). One through what runs with its initializer is left to a whole check.
#[test]
fn a_kept_constant_read_by_what_runs_with_its_initializer() {
    let src = "type Step = (n: number) => number;
function later(s: (n: number) => () => number): Step { return (n) => s(n)(); }
function now(s: (n: number) => () => number): Step { const first = other(0); return (n) => s(n)() + first; }
function other(n: number): number { return n; }
function count(n: number): number { return Count(n); }
const Count: Step = later((n) => () => n === 0 ? 0 : Count(n - 1) + 1);
function main() { console.log(Count(3), count(2)); }
";
    warm(src, "Count(n - 1) + 1", "count(n - 1) + 1");
    let runs = src.replace("const first = other(0);", "const first = count(0);");
    refused(&edit(&runs, "= later(", "= now("), WHY);
}

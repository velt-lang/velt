//! What closures that cross to other threads change is asked once what the program's functions throw
//! is settled, not in a round that is checked again for it (#7066): it only reports.

use super::common::programs::{err_src, load_src, load_with_package, ok_src};
use super::{check_work, serial};

/// A program checked again for what its functions throw: a function held as an `any` becomes one of
/// a class's type parameter, whose own functions throw something. `body` runs on another thread.
fn thrown_late(body: &str) -> String {
    format!(
        "const lib: any = (x: string): number => {{ if (x === \"\") throw new RangeError(x); return x.length; }};
class Like<T> {{
  constructor(readonly sample: {{ f: T }}) {{}}
  of(x: any): T {{ return x as T; }}
}}
const own = (x: string): number => {{ if (x === \"b\") throw new RangeError(x); return 1; }};
const load = new Like({{ f: own }}).of(lib);
function late() {{
  const a = new Uint8Array(2);
  const work = shared(() => {{ {body} }});
  work();
}}
function main() {{
  late();
  try {{ console.log(load(\"a\")); }} catch (e) {{ console.log(String(e)); }}
}}
console.log(String(lib(\"a\")));
main();
"
    )
}

/// Only lowering needs the flag for the captured number. The same program checked
/// for a build has to inspect the closure, so the counter must move then.
#[test]
fn capture_setup_needs_a_body_to_inspect() {
    let _serial = serial();
    let l = load_src(
        "function main() {
           const x = 3;
           const read = shared(() => x);
           console.log(read());
         }",
    );
    for check_only in [true, false] {
        let before = check_work().capture_setups;
        let opts = velt_sema::CheckOptions {
            check_only,
            ..Default::default()
        };
        let (_, d) = velt_sema::check_with(&l.modules, l.root, opts);
        assert!(!d.iter().any(|d| d.is_error()), "{}", l.render(&d));
        assert_eq!(check_work().capture_setups - before, u64::from(!check_only));
    }
}

/// A library clone method still needs the walk where a closure in `shared(...)` captured something.
#[test]
fn a_library_clone_still_asks_what_it_changes() {
    let _serial = serial();
    let l = load_with_package(
        "export class Stamp {
           n = 0;
           clone(): Stamp { this.n++; return new Stamp(); }
         }",
        "import { Stamp } from \"./pack\";
         function main() {
           const x = 3;
           const read = shared(() => new Stamp().clone().n + x);
           console.log(read());
         }",
    );
    let before = check_work().capture_setups;
    let opts = velt_sema::CheckOptions {
        check_only: true,
        ..Default::default()
    };
    let (_, d) = velt_sema::check_with(&l.modules, l.root, opts);
    assert!(!d.iter().any(|d| d.is_error()), "{}", l.render(&d));
    assert!(check_work().capture_setups > before);
}

/// The rounds `check` took, and in how many of them was asked.
fn asked(check: impl FnOnce()) -> (usize, u64) {
    let (rounds, asked) = (velt_sema::check_rounds(), check_work().crossing_checks);
    check();
    let asked = check_work().crossing_checks - asked;
    (velt_sema::check_rounds() - rounds, asked)
}

#[test]
fn a_round_checked_again_for_what_is_thrown_does_not_ask() {
    let _serial = serial();
    let src = thrown_late("console.log(a.length);");
    assert_eq!(asked(|| drop(ok_src(&src))), (2, 1));
}

/// The round that stands reports it, once. (A program with such an error is then checked once more
/// with its closures sharing, which asks again.)
#[test]
fn a_change_is_reported_in_the_round_that_stands() {
    let _serial = serial();
    let src = thrown_late("a.fill(1);");
    let mut said = String::new();
    let (rounds, asked) = asked(|| said = err_src(&src));
    assert!(
        asked < rounds as u64,
        "asked in {asked} of {rounds} rounds: {said}"
    );
    let errors: Vec<&str> = said.lines().filter(|l| l.contains("error:")).collect();
    assert_eq!(errors.len(), 1, "{said}");
    assert!(errors[0].contains("changes captured `a`"), "{said}");
}

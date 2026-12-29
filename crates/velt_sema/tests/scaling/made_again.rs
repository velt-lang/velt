//! What a check asks in a round that is made again (#7066): while what the functions throw isn't
//! known, the check is thrown away once it has inferred it.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` closures that run on other threads, each with an object of its own that `body` is given.
fn callbacks(n: usize, body: &str) -> String {
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const s{i}: State = {{ names: [\"a\"] }};\n  \
                 const k{i} = shared((k: number) => look(s{i}) + k);\n  sum += k{i}({i});\n"
            )
        })
        .collect();
    format!(
        "interface State {{ names: string[] }}\nfunction look(s: State): number {{ {body} }}\n\
         function main() {{\n  let sum = 0;\n{closures}  console.log(sum);\n}}\n"
    )
}

/// `program` with a function held as an `any` that becomes one of a class's type parameter, whose
/// own functions throw something: what the functions throw is known once the bodies are checked.
fn thrown_late(program: &str) -> String {
    program.replace(
        "function main() {",
        "class Late extends Error {}\n\
         const lib: any = (x: string): number => { if (x === \"\") throw new Late(x); return x.length; };\n\
         class Like<T> {\n  constructor(readonly sample: { f: T }) {}\n  of(x: any): T { return x as T; }\n}\n\
         const own = (x: string): number => { if (x === \"b\") throw new Late(x); return 1; };\n\
         const load = new Like({ f: own }).of(lib);\n\
         function main() {\n  console.log(String(lib(\"a\")));\n  try { console.log(load(\"a\")); } catch (e) { console.log(String(e)); }",
    )
}

/// The rounds of a check, the functions walked for what closures change, and its errors.
fn checked(src: &str) -> (usize, u64, Vec<String>) {
    let l = load_src(src);
    let (rounds, walks) = (velt_sema::check_rounds(), check_work().change_walks);
    let (_, d) = l.check();
    let errors = (d.iter().filter(|d| d.is_error()))
        .map(|d| d.message.clone())
        .collect();
    (
        velt_sema::check_rounds() - rounds,
        check_work().change_walks - walks,
        errors,
    )
}

/// A check that is made again looked in each round at every closure that may run on another thread:
/// 14 of the 76 s of a large library, in two rounds that were thrown away.
#[test]
fn a_round_made_again_asks_nothing_of_the_callbacks() {
    let _serial = serial();
    let plain = callbacks(10, "return s.names.length;");
    let (one, walks, errors) = checked(&plain);
    assert!(walks > 0 && errors.is_empty(), "{walks} walks, {errors:?}");
    let (more, again, errors) = checked(&thrown_late(&plain));
    assert!(errors.is_empty(), "{errors:?}");
    assert!(more > one, "{one} rounds, {more} with the thrown error");
    assert_eq!(walks, again, "functions walked");
}

/// The last round still tells of a change that is lost, also where it is the only error.
#[test]
fn a_lost_change_is_told_after_a_round_made_again() {
    let _serial = serial();
    let program = callbacks(3, "s.names.push(\"b\"); return 1;");
    let (_, _, alone) = checked(&program);
    assert_eq!(alone.len(), 3, "{alone:?}");
    assert!(
        alone[0].contains("changes `names` of captured `s0`"),
        "{alone:?}"
    );
    let (_, _, late) = checked(&thrown_late(&program));
    assert_eq!(late, alone);
    // A check that starts over, without the errors of calls through `any`: a `catch` that doesn't
    // take them is refused with them.
    let over = thrown_late(&program).replace(
        "function main() {",
        "function parse(text: string): any { if (text === \"\") throw new Late(\"empty\"); return text; }\n\
         function called(f: any): string { return String(f(\"\")); }\nfunction main() {\n  \
         const out: () => void = () => { console.log(called(parse)); };\n  out();",
    );
    let (_, _, over) = checked(&over);
    assert_eq!(over, alone);
}

//! Programs for `locked_access_work_grows_linearly` (#4046): many generator functions, so the
//! check that module state is not reached from a `with` callback (velt_sema `module_state.rs`)
//! has a body resuming a generator for each of them, a module `let` for its walks to find, and a
//! `with` callback to check.

/// `n` generator functions that each `yield*` one leaf generator (each resumes one), all run by
/// `main`.
pub fn flat_generators(n: usize) -> String {
    let mut out =
        String::from("let count = 0;\nfunction* leaf(): Generator<number> {\n  yield count;\n}\n");
    for i in 0..n {
        out += &format!(
            "function* g{i}(): Generator<number> {{\n  yield* leaf();\n  yield {i};\n}}\n"
        );
    }
    out += "function main() {\n  let t = 0;\n";
    for i in 0..n {
        out += &format!("  for (const x of g{i}()) t += x;\n");
    }
    out + "  const m = new Mutex<number>(0);\n  m.with((v) => {\n    v = v + 1;\n  });\n  count = t;\n}\n"
}

/// A chain of `n` generator functions, each `yield*`ing the one before; the first reads a module
/// `let`, which every function above reaches through the chain.
pub fn generator_chain(n: usize) -> String {
    let mut out =
        String::from("let count = 0;\nfunction* g0(): Generator<number> {\n  yield count;\n}\n");
    for i in 1..n {
        out += &format!(
            "function* g{i}(): Generator<number> {{\n  yield* g{}();\n  yield {i};\n}}\n",
            i - 1
        );
    }
    out + &format!(
        "function main() {{\n  let t = 0;\n  for (const x of g{}()) t += x;\n  \
         const m = new Mutex<number>(0);\n  m.with((v) => {{\n    v = v + 1;\n  }});\n  count = t;\n}}\n",
        n - 1
    )
}

/// A chain of `n` plain functions, each calling the one before; the first reads a module `let`,
/// so the walk finds every function reaching it, each one call further away.
pub fn call_chain(n: usize) -> String {
    let mut out = String::from("let count = 0;\nfunction f0(): number {\n  return count;\n}\n");
    for i in 1..n {
        out += &format!(
            "function f{i}(): number {{\n  return f{}() + 1;\n}}\n",
            i - 1
        );
    }
    out + &format!(
        "function main() {{\n  const t = f{}();\n  const m = new Mutex<number>(0);\n  \
         m.with((v) => {{\n    v = v + 1;\n  }});\n  count = t;\n}}\n",
        n - 1
    )
}

/// The work of the check that module state is not reached from a `with` callback
/// (`locked_access_work`: the reach graph's edges and its walks' steps) per generator function
/// must not grow with their number (#4046): every body resuming a generator had an edge to every
/// generator, and every function reaching module state kept its whole path there (a chain of
/// calls), both N².
#[test]
fn locked_access_work_grows_linearly() {
    let counters = || [velt_sema::locked_access_work()];
    for program in [flat_generators, generator_chain, call_chain] {
        let load = |n| super::load_src(&program(n));
        super::assert_linear_counted(&[100, 800], load, ["locked_access"], counters, 1.5);
    }
}

/// A program that holds no lock has no callback to follow: no body of it is read for one, though it has
/// module state and errors, which are thrown as an `any`.
#[test]
fn a_program_without_a_lock_is_not_read_for_one() {
    let _serial = super::serial();
    let program = |locked: &str| {
        format!(
            "let count = 0;\nfunction f(x: number): number {{\n  if (x > 3) throw new Error(\"big\");\n  \
             count = x;\n  return count;\n}}\nfunction main() {{\n  try {{\n    f(4);\n  }} catch (e) {{\n    \
             count = 1;\n  }}\n{locked}}}\n"
        )
    };
    let work = |src: &str| {
        let [n] = super::counted_work(&super::load_src(src), &|| [velt_sema::locked_access_work()]);
        n
    };
    let lock = "  const m = new Mutex<number>(0);\n  m.with((v) => {\n    v = v + 1;\n  });\n";
    assert_eq!(work(&program("")), 0);
    assert_ne!(work(&program(lock)), 0);
}

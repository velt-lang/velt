//! Calls a release build keeps out of hot loops, checked on the optimized VIR: `Math.min` /
//! `Math.max` with plain arguments build no rest array (#1570), and module-level `let`s ask the
//! runtime for the module state once per function call (#1571). A tuple a function returns and its
//! caller takes apart is no object, whatever else the program does with its type (#5970). The
//! goldens `std/math_min_max_args.velt`, `lang/module_let_loops.velt` and
//! `lang/tuple_returned_parts.velt` check the results.

use std::path::PathBuf;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The release VIR of the program `source`.
fn release_vir(source: &str) -> String {
    let opts = BuildOptions {
        input: PathBuf::from("hot_loops.velt"),
        root_source: Some(source.to_string()),
        release: true,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// Each function of `vir` (by header) with its body's lines.
fn functions(vir: &str) -> Vec<(&str, Vec<&str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in vir.lines() {
        if line.starts_with("fn#") {
            out.push((line, vec![]));
        } else if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

/// `strClone` stores the string it copies in one piece: from three words stored one by one, the
/// caller's wider read of the copy would wait for them (velt_opt `whole_copies.rs`).
#[test]
fn a_copy_of_a_string_is_stored_in_one_piece() {
    let vir = release_vir(
        "function main() {
           const r: Record<string, number> = { a: 1 };
           r[\"k\" + Date.now()] = 2;
           console.log(Object.keys(r).length);
         }",
    );
    let (_, body) = (functions(&vir).into_iter())
        .find(|(header, _)| header.contains("N8strClone("))
        .expect("strClone");
    let copy = |l: &&&str| l.trim_start().starts_with("(*_1 as ");
    let stores: Vec<&&str> = body.iter().filter(copy).collect();
    assert!(!stores.is_empty(), "{body:?}");
    assert!(
        stores.iter().all(|l| l.contains("= (*_0 as ")),
        "{stores:?}"
    );
}

/// The clocks are calls: with their code in the function that times a loop, and no call right after
/// the loop, LLVM kept a sum carried over the loop's calls in memory twice (std `clock.velt`).
#[test]
fn the_clocks_are_calls() {
    let vir = release_vir(
        "function main() {
           const from = Date.now();
           const at = performance.now();
           console.log(from > 0, performance.now() >= at);
         }",
    );
    for clock in ["N7dateNow", "N7perfNow"] {
        let call = |l: &str| l.contains("call fn#") && l.contains(clock);
        assert!(vir.lines().any(call), "{clock}\n{vir}");
    }
}

#[test]
fn math_min_and_max_with_plain_arguments_build_no_rest_array() {
    let vir = release_vir(
        "function smallest(xs: number[], cap: number): number {
           let m = Infinity;
           for (let i = 0; i < xs.length; i++) {
             m = Math.min(m, xs[i]!, cap);
           }
           return Math.max(m, -cap);
         }
         function main() {
           const xs: number[] = [];
           for (let i = 0; i < 10; i++) xs.push((i * 7) % 5);
           console.log(smallest(xs, 3));
         }",
    );
    // The prelude's `Math.min` / `Math.max` (which take the rest array) are not called at all.
    assert!(!vir.contains("MathM3min"), "{vir}");
    assert!(!vir.contains("MathM3max"), "{vir}");
}

#[test]
fn module_lets_in_loops_ask_for_the_module_state_once_per_call() {
    let vir = release_vir(
        "let seed = 42;
         let hits = 0;
         function next(): number {
           seed = (seed * 3877 + 29573) % 139968;
           return seed;
         }
         function main() {
           let s = 0;
           for (let i = 0; i < 1000; i++) {
             s += next() % 10;
             hits += 1;
           }
           console.log(s, seed, hits);
         }",
    );
    let lookups: Vec<_> = functions(&vir)
        .into_iter()
        // Lowering's lookup function (`_Gmodule_state(slot)`) asks the hook once for the slot
        // it is given; the functions that call it are the ones that keep the answer.
        .filter(|(f, _)| !f.contains(" _Gmodule_state("))
        .filter(|(_, body)| {
            // The runtime's entry (WebAssembly), std's hook for it (#2196 9c) or lowering's
            // lookup function.
            body.iter().any(|l| {
                l.contains("velt_module_state(")
                    || l.contains("N11moduleState(")
                    || l.contains(" _Gmodule_state(")
            })
        })
        .collect();
    assert!(!lookups.is_empty(), "{vir}");
    // Every function that asks keeps the answer for the rest of its call (`ms.checked`).
    for (f, body) in lookups {
        assert!(
            body.iter().any(|l| l.contains("// ms.checked")),
            "{f} asks at every access\n{vir}"
        );
    }
}

/// `other`: what else the program does with the type of the tuple.
fn returned_tuple_is_no_object(other: &str) {
    let vir = release_vir(&format!(
        "import {{ noInline }} from \"velt/compiler\";
         @noInline
         function both(x: number): [number, number] {{ return [x, x + 1]; }}
         function sum(n: number): number {{
           let s = 0;
           for (let i = 0; i < n; i++) {{
             const [a, b] = both(i);
             s += b - a;
           }}
           return s;
         }}
         function main() {{
           {other}
           console.log(sum(same[0] * 200), same[0]);
         }}"
    ));
    let calls: Vec<&str> = vir.lines().filter(|l| l.contains("V4both")).collect();
    // The optimizer's copy, or the instance lowering makes for such calls (velt_vir
    // `apart_returns.rs`).
    let parts = |l: &str| l.contains("$parts") || l.contains("V4both_P");
    assert!(
        calls.iter().any(|l| l.contains("call") && parts(l)),
        "{vir}"
    );
    // It makes no object either, and nothing calls the function itself any more.
    for (header, body) in functions(&vir) {
        if parts(header) {
            assert!(!body.iter().any(|l| l.contains("heapAlloc")), "{vir}");
        }
    }
    assert!(calls.iter().all(|l| parts(l)), "{vir}");
}

#[test]
fn a_returned_tuple_that_is_taken_apart_is_no_object() {
    returned_tuple_is_no_object(
        "const other: [number, number] = [1, 2];
         const same = other;
         other[0] = 5;",
    );
}

/// Where the program casts an `any` to a type with such a tuple in it, one may be a view: not the
/// one a function has just made (velt_vir `plain_tuples.rs`), so the loop isn't compiled twice
/// either.
#[test]
fn a_returned_tuple_is_no_object_beside_a_cast_that_may_view_one() {
    returned_tuple_is_no_object(
        "const held: any = { at: [5, 2] };
         const same = (held as { at: [number, number]; name?: string }).at;",
    );
}

/// How many out-of-bounds exits and compares the function `ask` with the body `body` has.
fn bounds_checks(body: &str) -> (usize, usize) {
    let vir = release_vir(&format!(
        "import {{ noInline }} from \"velt/compiler\";
         const flags: boolean[] = [];
         class Tree {{ readonly dirty: boolean[] = [false, true]; readonly xs: i64[] = [1, 2]; }}
         @noInline
         function ask(t: Tree, id: i32, at: u32): i64 {{ {body} }}
         function main() {{
           for (let i = 0; i < 9; i++) flags.push(i % 2 === 0);
           const t = new Tree();
           console.log(ask(t, 1, 1), ask(t, 5, 5), ask(t, -1, 0));
         }}"
    ));
    let all = functions(&vir);
    let (_, ask) = (all.iter())
        .find(|(header, _)| header.contains("V3ask("))
        .expect("ask");
    let count = |of: &[&str]| {
        let is = |l: &&&str| of.iter().any(|o| l.contains(o));
        ask.iter().filter(is).count()
    };
    (count(&["_Goob"]), count(&["= lt ", "= gt ", "= ge "]))
}

/// A condition on an element asks once whether it is there (#7027, velt_vir `tested_element.rs`).
#[test]
fn a_condition_on_an_element_has_one_bounds_check() {
    for body in [
        "if (t.dirty[id]) return 1; return 2;",
        "if (!t.dirty[id]) return 1; return 2;",
        "return t.dirty[id] ? 1 : 2;",
        "if (t.dirty[at]) return 1; return 2;",
        "return t.xs[id] || 7;",
        "while (t.dirty[id]) id++; return 3;",
        "if (at < t.xs.length && t.xs[at] != 5) return 1; return 2;",
    ] {
        assert_eq!(bounds_checks(body), (0, 1), "{body}");
    }
    // An index that is a `number` is tested as one, for being negative too; an array of the module.
    for body in [
        "const n: number = id * 0.5; if (t.xs[n]) return 1; return 2;",
        "if (flags[id]) return 1; return 2;",
    ] {
        assert_eq!(bounds_checks(body).0, 0, "{body}");
    }
}

/// An index converted to fewer bits, another index and another array are not what was tested.
#[test]
fn a_read_of_another_element_keeps_its_bounds_check() {
    for body in [
        "if (id >= 0 && id < t.xs.length && t.xs[(id as i8) as i32] != 5) return 1; return 2;",
        "if ((id as u8) < t.xs.length && t.xs[id] != 5) return 1; return 2;",
        "if (id >= 0 && id < t.xs.length && t.xs[id + 1] != 5) return 1; return 2;",
        "if (id >= 0 && id < t.dirty.length && t.xs[id] != 5) return 1; return 2;",
        "if (id < t.xs.length && t.xs[id] != 5) return 1; return 2;",
    ] {
        assert_eq!(bounds_checks(body).0, 1, "{body}");
    }
}

//! Closures that wrap a function value to fit another function type (#2688): one alone is on no cycle,
//! and one on a cycle is found.

use super::{cycle_capable, has, has_closures, LISTENER};

/// A wrapper holds what it wraps, and nothing leads back: where another closure throws, which keeps the
/// two types apart, and where a wrapper is wrapped again.
#[test]
fn wrappers_of_wrappers_do_not_make_closures_cycle_capable() {
    let more = [
        "ls.push((n: number) => { if (n > 5) throw new RangeError(\"r\"); });",
        "const again: Again[] = []; for (const l of ls) again.push(l); console.log(again.length);",
    ];
    for more in more {
        let c = cycle_capable(&format!(
            "{LISTENER}
             type Again = (n: number, m: number) => void throws unknown;
             function main() {{
               const ls: Listener[] = [];
               const f = (n: number) => {{ console.log(n); }};
               ls.push(f);
               {more}
               for (const l of ls) {{ try {{ l(1); }} catch (e) {{ console.log(\"c\"); }} }}
             }}"
        ));
        assert!(!has_closures(&c), "{more}: {c}");
    }
}

/// A closure that holds a function of its own type in a variable that changes may hold itself: no
/// wrapper, so the edge counts.
#[test]
fn a_closure_that_captures_one_of_its_own_type_is_still_cycle_capable() {
    let c = cycle_capable(&format!(
        "{LISTENER}
         function main() {{
           const ls: Listener[] = [];
           let g: Listener = (n: number) => {{ console.log(n); }};
           const f: Listener = (n: number) => {{ if (n > 0) g(n - 1); }};
           g = f;
           ls.push(f);
           for (const l of ls) l(1);
         }}"
    ));
    assert!(has_closures(&c), "{c}");
}

/// A generic closure has no key: what it captures is reached through any function value, also the one
/// a wrapper holds.
#[test]
fn a_cycle_through_a_wrapped_generic_closure_is_still_found() {
    let c = cycle_capable(&format!(
        "{LISTENER}
         class View {{ n: number = 0; listeners: Listener[] = []; }}
         function main() {{
           const v = new View();
           const keep = [v, v];
           const f = <T>(x: T) => {{ v.n += 1; }};
           const g: (n: number) => void = f;
           v.listeners.push(g);
           for (const l of v.listeners) l(1);
           console.log(keep.length, v.n);
         }}"
    ));
    assert!(has(&c, "class View"), "{c}");
    assert!(has_closures(&c), "{c}");
}

/// A wrapper holds the function a variable had when it was made: that the variable gets another later
/// changes nothing in it. A closure that reads the variable holds the variable itself.
#[test]
fn a_wrapper_of_a_variable_s_function_holds_what_it_was() {
    let program = |use_it: &str| {
        format!(
            "{LISTENER}
             function main() {{
               const ls: Listener[] = [];
               let h = (n: number) => {{ console.log(n); }};
               ls.push(h);
               h = (n: number) => {{ console.log(n + 1); }};
               {use_it}
               for (const l of ls) l(1);
             }}"
        )
    };
    let c = cycle_capable(&program("ls.push(h);"));
    assert!(!has_closures(&c), "{c}");
    let c = cycle_capable(&program("ls.push((n: number) => { h(n); }); h = ls[0];"));
    assert!(has_closures(&c), "{c}");
}

/// A method bound to its object and wrapped: the object is held, and holds the wrapper.
#[test]
fn a_cycle_through_a_wrapped_method_is_still_found() {
    let c = cycle_capable(&format!(
        "{LISTENER}
         class View {{
           n: number = 0;
           listeners: Listener[] = [];
           add(k: number): void {{ this.n += k; }}
         }}
         function main() {{
           const v = new View();
           const keep = [v, v];
           const m = v.add.bind(v);
           v.listeners.push(m);
           for (const l of v.listeners) l(1);
           console.log(keep.length, v.n);
         }}"
    ));
    assert!(has(&c, "class View"), "{c}");
    assert!(has_closures(&c), "{c}");
}

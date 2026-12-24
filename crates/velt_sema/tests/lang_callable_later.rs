//! `const w = make() as Callable; …; return Object.assign(w, { … });` (body/callable_later.rs): the
//! object is made at the `Object.assign` only where nothing can tell; otherwise the cast is
//! checked as written, and refused.

mod common;

use common::programs::{err_src, ok_src};

const HEAD: &str = "interface C { (n: number): string; key: string }
     const mk = () => (n: number): string => `n${n}`;";

#[test]
fn the_members_of_a_later_object_assign_are_the_object_s() {
    ok_src(&format!(
        "{HEAD}
         function make(): C {{
           const read = () => w.key;
           const w = mk() as C;
           const k = \"k\";
           return Object.assign(w, {{ key: k }});
         }}
         function main() {{ console.log(make()(1), make().key); }}"
    ));
}

#[test]
fn a_statement_in_between_that_names_it_keeps_the_cast() {
    err_src(&format!(
        "{HEAD}
         function make(): C {{
           const w = mk() as C;
           console.log(typeof w);
           return Object.assign(w, {{ key: \"\" }});
         }}
         function main() {{ console.log(make()(1)); }}"
    ));
}

#[test]
fn an_await_in_between_keeps_the_cast() {
    err_src(&format!(
        "{HEAD}
         async function make(): Promise<C> {{
           const w = mk() as C;
           await Promise.resolve(1);
           return Object.assign(w, {{ key: \"\" }});
         }}
         function main() {{ make().then((c) => console.log(c(1))); }}"
    ));
}

#[test]
fn a_member_that_names_it_keeps_the_cast() {
    err_src(&format!(
        "{HEAD}
         function make(): C {{
           const w = mk() as C;
           return Object.assign(w, {{ key: String(w.length) }});
         }}
         function main() {{ console.log(make()(1)); }}"
    ));
}

#[test]
fn a_named_function_keeps_the_cast() {
    err_src(&format!(
        "{HEAD}
         function make(): C {{
           const g = mk();
           const w = g as C;
           return Object.assign(w, {{ key: \"\" }});
         }}
         function main() {{ console.log(make()(1)); }}"
    ));
}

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

#[test]
fn a_function_of_the_block_that_reads_it_is_split() {
    ok_src(&format!(
        "{HEAD}
         function make(tag: string): C {{
           const own = (t: string) => (n: number): string => t + n + w.key;
           const w = own(tag) as C;
           const key = tag;
           return Object.assign(w, {{ key }});
         }}
         function main() {{ console.log(make(\"a\")(1)); }}"
    ));
}

#[test]
fn another_variable_of_its_name_before_it_keeps_the_cast() {
    // `find` gives a `C | undefined`: split, `Object.assign` would have no function to take.
    for line in [
        "const inc = (w: number): number => w + 1;",
        "{ const w = 5; console.log(w); }",
        "const show = (): string => w.key;",
    ] {
        ok_src(&format!(
            "{HEAD}
             function up(o: C): void {{
               const find = (b: boolean) => (b ? o : undefined);
               {line}
               const w = find(true) as C;
               Object.assign(w, {{ key: \"k\" }});
             }}
             function main() {{ up(Object.assign(mk(), {{ key: \"a\" }}) as C); }}"
        ));
    }
}

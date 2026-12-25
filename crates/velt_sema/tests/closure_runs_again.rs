//! A variable that only one closure captured lives in a cell where the closure changes it and
//! runs code that can call the closure again (#5571, `ownership::exclusive` reentrant.rs): the
//! run inside would replace or free what the outer one borrowed.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, FnDef, LocalId};

/// Does a closure of the program with this `make` have its capture `own` in a cell? The variable
/// it was captured from stays in none: the closure can take its value over.
fn cell(make: &str) -> bool {
    let p = ok_src(&format!(
        "type R = {{ s: string; n: number }};
         let hook: (n: number) => string = (n) => \"\";
         const hooks: ((x: R) => string)[] = [(x) => hook(x.n)];
         const sizes: ((x: R) => number)[] = [(x) => x.n, (x) => x.s.length];
         function first(a: R[]): string {{ const e = a[0]; hook(0); return e.s; }}
         function read(a: R[]): string {{ return a[0].s; }}
         function each(a: R[], f: (x: R) => string): string {{ let t = \"\"; for (const x of a) {{ t += f(x); }} return t; }}
         {make}
         function main() {{ hook = make(1); console.log(hook(1)); }}
         main();\n"
    ));
    let fns = || {
        p.defs.iter().filter_map(|d| match d {
            Def::Fn(f) => Some(f),
            _ => None,
        })
    };
    let captured = |f: &FnDef, l: LocalId| f.captures.iter().any(|c| c.inner == l);
    let mut found = (false, false);
    for f in fns() {
        for (i, l) in f.body.locals.iter().enumerate() {
            if l.name == "own" && captured(f, LocalId(i as u32)) {
                found = (true, found.1 || l.boxed);
            } else if l.name == "own" {
                assert!(!l.boxed, "{} keeps the cell", f.name);
            }
        }
    }
    assert!(found.0, "no closure captures own");
    found.1
}

/// `make` returns a closure over the array `own` that runs `body`.
fn closure(body: &str) -> String {
    format!(
        "function make(k: number): (n: number) => string {{
           const own: R[] = [{{ s: \"a\", n: k }}];
           return (n) => {{ {body} }};
         }}"
    )
}

/// Is the capture `own` of a closure of this program counted (`Capture::counted`), and in no cell?
fn counted(rest: &str) -> bool {
    let p = ok_src(&format!(
        "type R = {{ s: string; n: number }};
         let hook: (n: number) => string = (n) => \"\";
         class Own {{
           xs: R[] = [{{ s: \"a\", n: 1 }}];
           more(n: number): string {{ this.xs.push({{ s: \"b\", n: n }}); return hook(n); }}
           size(): number {{ return this.xs.length; }}
           add(n: number): void {{ this.xs.push({{ s: \"b\", n: n }}); }}
         }}
         {rest}
         function main() {{ hook = make(1); console.log(hook(1)); }}
         main();\n"
    ));
    let mut found = false;
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        for c in &f.captures {
            let l = &f.body.locals[c.inner.0 as usize];
            assert!(!(c.counted && l.boxed), "{} has both", f.name);
            found |= c.counted && l.name == "own";
        }
    }
    found
}

/// A class instance is counted itself: only a variable that gets another one needs a cell (#6408).
#[test]
fn a_class_instance_is_counted_instead_unless_the_variable_changes() {
    for (make, want) in [
        ("return (n) => own.more(n);", true),
        (
            "return (n) => { own.xs = []; return hook(n) + own.xs.length; };",
            true,
        ),
        (
            "const outer = () => (n: number): string => own.more(n); return outer();",
            true,
        ),
        // Another object for the variable.
        (
            "return (n) => { if (n === 0) { own = new Own(); return \"\"; } return own.more(n); };",
            false,
        ),
        // Nothing it runs can call it, or it changes nothing.
        ("return (n) => { own.add(n); return \"\"; };", false),
        ("return (n) => hook(n) + own.size();", false),
    ] {
        let program = format!(
            "function make(k: number): (n: number) => string {{ let own = new Own(); {make} }}"
        );
        assert_eq!(counted(&program), want, "{make}");
    }
    assert!(counted(
        "function made(own: Own): (n: number) => string { return (n) => own.more(n); }
         function make(k: number): (n: number) => string { return made(new Own()); }"
    ));
}

#[test]
fn what_a_closure_changes_and_may_be_called_again_under() {
    for b in [
        "if (n === 0) { own.push({ s: \"b\", n: 2 }); return \"\"; } return first(own);",
        "if (n === 0) { own[0] = { s: \"b\", n: 2 }; return \"\"; } hook(0); return own[0].s;",
        "if (n === 0) { own.length = 0; return \"\"; } for (const x of own) { hook(0); } return \"\";",
        "if (n === 0) { own.pop(); return \"\"; } own.forEach((x) => { hook(0); }); return \"\";",
        "if (n === 0) { own.pop(); return \"\"; } own.push({ s: hook(0), n: 1 }); return \"\";",
        "own.pop(); return each(own, (x) => hook(0));",
        "own.pop(); return each(own, hooks[0]);",
        // Changed by a closure made in it, and by a function it gives the array to.
        "if (n === 0) { [1].forEach((i) => { own.push({ s: \"b\", n: i }); }); return \"\"; } return first(own);",
    ] {
        assert!(cell(&closure(b)), "{b}");
    }
    for make in [
        // Assigned as a whole, a param, an object, and the function that returns the closure
        // being itself one.
        "function make(k: number): (n: number) => string {
           let own: R[] = [{ s: \"a\", n: k }];
           return (n) => { if (n === 0) { own = []; return \"\"; } return first(own); };
         }",
        "function made(own: R[]): (n: number) => string {
           return (n) => { if (n === 0) { own.pop(); return \"\"; } return first(own); };
         }
         function make(k: number): (n: number) => string {
           const own: { xs: R[] } = { xs: [{ s: \"a\", n: k }] };
           return (n) => { if (n === 0) { own.xs = []; return \"\"; } return first(own.xs); };
         }",
        "function make(k: number): (n: number) => string {
           const own: R[] = [{ s: \"a\", n: k }];
           const outer = () => (n: number): string => { if (n === 0) { own.pop(); return \"\"; } return first(own); };
           return outer();
         }",
    ] {
        assert!(cell(make), "{make}");
    }
}

#[test]
fn no_cell_without_a_change_or_a_call_of_other_code() {
    for b in [
        // Only read.
        "return first(own) + own.length;",
        // Nothing it runs can call it.
        "if (n === 0) { own.push({ s: \"b\", n: 2 }); return \"\"; } return read(own);",
        "own.push({ s: \"b\", n: 2 }); let t = \"\"; for (const x of own) { t += x.s; } return t;",
        // What std calls is the callback written there, and one that calls a param of its own
        // function what that is given.
        "own.sort((a, b) => a.n - b.n); return own.map((x) => x.s).join(\",\");",
        "own.pop(); return each(own, (x) => x.s);",
        // A function value of another type than the closure's, none of which calls it.
        "own.pop(); for (const x of own) { sizes[0](x); } return \"\";",
    ] {
        assert!(!cell(&closure(b)), "{b}");
    }
    // A cache: each use of it is over before the function it is for may call the closure.
    assert!(!cell(
        "function make(k: number): (n: number) => string {
           const own = new Map<number, string>();
           return (n) => {
             const known = own.get(n);
             if (known !== undefined) { return known; }
             const made = hook(n - 1);
             own.set(n, made);
             return made + own.size;
           };
         }"
    ));
    // A counter in an array: it is replaced, and a number read out of it.
    assert!(!cell(
        "function make(k: number): (n: number) => string {
           let own = [k];
           return (n) => { own = [own[0] + 1]; return hook(own[0]) + own.length; };
         }"
    ));
    // The object of an interface value is counted, so what is in it is held, unless the closure
    // replaces the variable. A method that captures its object can be set.
    let iface = |body: &str| {
        cell(&format!(
            "interface Ctx {{ el: string; run(): void; }}
             function use(c: Ctx): string {{ const e = c.el; hook(0); return e + c.el; }}
             function make(k: number): (n: number) => string {{
               let own: Ctx = {{ el: \"a\", run() {{}} }};
               return (n) => {{ {body} }};
             }}"
        ))
    };
    assert!(!iface(
        "if (n === 0) { own.el = \"b\"; return \"\"; } return use(own);"
    ));
    assert!(iface(
        "if (n === 0) { own = { el: \"b\", run() {} }; return \"\"; } return use(own);"
    ));
    // The closure stays in its function, which calls it: nothing else can.
    assert!(!cell(
        "function make(k: number): (n: number) => string {
           const own: R[] = [{ s: \"a\", n: k }];
           const add = (n: number): void => { own.push({ s: \"b\", n: n }); hook(0); };
           add(1); add(2);
           return (n) => \"\" + n;
         }"
    ));
}

/// A function param of a function that is only called by name holds what those calls give it.
#[test]
fn a_function_param_is_what_the_calls_give() {
    let program = |table: &str, uses: &str| {
        format!(
            "function table({table}): (n: number) => string {{
               const own: R[] = [];
               return (n) => {{
                 own.push({{ s: \"a\", n: n }});
                 let t = \"\";
                 for (const x of own) {{ t += f(x.n); }}
                 return t;
               }};
             }}
             function make(k: number): (n: number) => string {{ {uses} }}"
        )
    };
    let by_name = "f: (n: number) => string";
    for (table, uses) in [
        (by_name, "return table((n) => \"x\" + n);"),
        (
            by_name,
            "table((n) => \"y\"); return table((n) => \"x\" + n);",
        ),
    ] {
        assert!(!cell(&program(table, uses)), "{uses}");
    }
    for (table, uses) in [
        // It calls the closure, or may be any function of the type.
        (by_name, "return table((n) => hook(n));"),
        (
            by_name,
            "table((n) => hook(n)); return table((n) => \"x\" + n);",
        ),
        (by_name, "return table(hook);"),
        // The function is a value too, called from anywhere.
        (
            by_name,
            "const ts = [table]; ts[0](hook); return table((n) => \"x\" + n);",
        ),
        (
            "f: (n: number) => string = (n) => hook(n)",
            "table(); return table((n) => \"x\" + n);",
        ),
        (
            "g: (n: number) => string, f: (n: number) => string = (n) => hook(n)",
            "return table((n) => \"x\" + n);",
        ),
    ] {
        assert!(cell(&program(table, uses)), "{table} {uses}");
    }
}

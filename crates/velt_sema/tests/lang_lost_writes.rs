//! The warning at a write to the copy that a cast through `any` makes, where the object that was cast is
//! read afterwards (#8084; `object_copies::lost_writes`).

mod common;

use common::programs::load_src;

/// The lines of `src` that have the warning, failing the test on an error.
fn lost(src: &str) -> Vec<usize> {
    let l = load_src(src);
    let (p, d) = l.check();
    assert!(
        p.is_some() && d.iter().all(|d| !d.is_error()),
        "unexpected errors:\n{}",
        l.render(&d)
    );
    (d.iter())
        .filter(|d| d.message.starts_with("this write is lost"))
        .map(|d| {
            let at = d.labels[0].span.lo as usize;
            src[..at].lines().count().max(1) + usize::from(src[..at].ends_with('\n'))
        })
        .collect()
}

/// A program in a function, and as the module's own statements: line 1 makes the object, line 2 casts it.
fn both(body: &str, want: &[usize]) {
    assert_eq!(lost(body), want, "module: {body}");
    let within: Vec<usize> = want.iter().map(|l| l + 1).collect();
    let main = format!("function main() {{\n{body}\n}}\nmain();\n");
    assert_eq!(lost(&main), within, "function: {body}");
}

#[test]
fn a_write_to_a_copy_whose_object_is_read_is_a_warning() {
    // Another number type, a function of other parameters, both written and read by the field.
    both(
        "const o: any = { n: 1, m: 2 };\nconst x = o as { n: number; m: i32 };\nx.n = 5;\nconsole.log(o.n);",
        &[3],
    );
    both(
        "const o: any = { n: 1, f: (a: number) => a + 1 };\n\
         const x = o as { n: number; f: (a: i32) => i32 };\nx.n += 5;\nconsole.log(o);",
        &[3],
    );
}

#[test]
fn a_write_that_is_not_lost_is_none() {
    // The object isn't read afterwards, or another field of it.
    both(
        "const o: any = { n: 1, m: 2 };\nconst x = o as { n: number; m: i32 };\nconsole.log(o.n);\nx.n = 5;\nconsole.log(x.n, o.m);",
        &[],
    );
    // One object: the same fields, a field more that may be absent, a function that takes the same.
    for to in [
        "{ n: number; f: (a: number) => number }",
        "{ n: number; k?: string }",
        "{ n: number }",
    ] {
        both(
            &format!(
                "const o: any = {{ n: 1, f: (a: number) => a + 1 }};\nconst x = o as {to};\nx.n = 5;\nconsole.log(o.n);"
            ),
            &[],
        );
    }
}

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
    // A tuple, a function of other parameters, both written and read by the field.
    both(
        "const o: any = { n: 1, m: [2, 3] };\nconst x = o as { n: number; m: [number, number] };\nx.n = 5;\nconsole.log(o.n);",
        &[3],
    );
    both(
        "const o: any = { n: 1, f: (a: number) => a + 1 };\n\
         const x = o as { n: number; f: (a: i32) => i32 };\nx.n += 5;\nconsole.log(x.n);\nif (o.n > 0) {\n  console.log(o.n);\n}",
        &[3],
    );
}

#[test]
fn a_write_that_is_not_lost_is_none() {
    let copy = "const o: any = { n: 1, m: 2, t: [1, 2], d: { n: 1 } };\nconst x = o as { n: number; m: number; t: [number, number]; d: { n: number } };\n";
    for rest in [
        // The object isn't read afterwards, or another field of it.
        "console.log(o.n);\nx.n = 5;\nconsole.log(x.n, o.m);",
        // It is written before it is read, itself, by a key, by who it is given to, under another name.
        "x.n = 5;\no.n = 5;\nconsole.log(o.n);",
        "x.n = 5;\nfor (const k of [\"n\"]) {\n  o[k] = 5;\n}\nconsole.log(o.n);",
        "x.n = 5;\nconst set = (v: any) => {\n  v.n = 5;\n};\nset(o);\nconsole.log(o.n);",
        "x.n = 5;\nconst p = o;\np.n = 5;\nconsole.log(o.n);",
        // The read isn't reached from the write.
        "if (o.m == 2) {\n  x.n = 5;\n} else {\n  console.log(o.n);\n}",
        // The part is one object of both.
        "x.d.n = 5;\nconsole.log(o.d.n);",
    ] {
        both(&format!("{copy}{rest}"), &[]);
    }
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

#[test]
fn a_write_to_the_object_that_the_copy_does_not_show_is_a_warning() {
    let copy = "const o: any = { v: 1, at: [1, 2] };\nconst x = o as { v: number; at: [number, number] };\n";
    // Either way round, also where another field is read first.
    both(&format!("{copy}x.v = 5;\nconsole.log(o.v);"), &[3]);
    both(
        &format!("{copy}o.v = 5;\nconsole.log(x.at.length, x.v);"),
        &[3],
    );
    both(
        &format!("{copy}o.v = 5;\nx.v += 1;\nconsole.log(x.v);"),
        &[3],
    );
    for rest in [
        // Read before it is written, or another field.
        "console.log(x.v);\no.v = 5;\nconsole.log(o.v, x.at.length);",
        // The copy is written before it is read, itself or by who it is given to.
        "o.v = 5;\nx.v = 5;\nconsole.log(x.v);",
        "o.v = 5;\nconst set = (t: { v: number; at: [number, number] }) => {\n  t.v = 5;\n};\nset(x);\nconsole.log(x.v);",
        // Both are written, in either order.
        "x.v = 5;\no.v = 5;\nconsole.log(x.v, o.v);",
        "o.v = 5;\nx.v = 5;\nconsole.log(x.v, o.v);",
    ] {
        both(&format!("{copy}{rest}"), &[]);
    }
    // Written before the cast: the copy has it.
    both(
        "const o: any = { v: 1, at: [1, 2] };\no.v = 5;\nconst x = o as { v: number; at: [number, number] };\nconsole.log(x.v);",
        &[],
    );
}

#[test]
fn an_object_seen_with_some_literals_is_no_copy() {
    for (other, value) in [
        ("number | \"x\"", "\"x\""),
        ("\"x\" | null", "\"x\""),
        ("{ a: number } | \"x\"", "\"x\""),
        ("\"x\" | true", "true"),
    ] {
        both(
            &format!(
                "const o: any = {{ v: 1, other: {value} }};\nconst x = o as {{ v: number; other: {other} }};\nx.v = 5;\nconsole.log(o.v);\no.v = 6;\nconsole.log(x.v);"
            ),
            &[],
        );
    }
}

#[test]
fn a_variable_given_no_other_value_is_as_a_constant() {
    let made =
        "let o: any = { n: 1, m: [2, 3] };\nlet x = o as { n: number; m: [number, number] };\n";
    both(&format!("{made}x.n = 5;\nconsole.log(o.n);"), &[3]);
    // Given another object, in the same code or in a function within, it may be that one.
    for rest in [
        "o = { n: 7 };\nx.n = 5;\nconsole.log(o.n);",
        "x = { n: 7, m: [1, 2] };\nx.n = 5;\nconsole.log(o.n);",
        "const other = () => {\n  o = { n: 7 };\n};\nother();\nx.n = 5;\nconsole.log(o.n);",
    ] {
        both(&format!("{made}{rest}"), &[]);
    }
}

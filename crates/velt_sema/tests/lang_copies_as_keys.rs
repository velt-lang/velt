//! A `Set` or `Map` made with values that conversions copied (`object_copies::filled`, #2542): one object
//! given twice is one key in Node and two here. A warning, as the program is right while none is.

mod common;
use common::programs::load_src;

const TYPES: &str = "type W = { a: number; b: number };\ntype N = { a: number };\n\
    const w: W = { a: 1, b: 2 };\nconst v: W = { a: 3, b: 4 };\n";

/// How often `body` is warned of copies as keys. It must be right otherwise.
fn warned(body: &str) -> usize {
    let loaded = load_src(&format!("{TYPES}{body}"));
    let (program, diags) = loaded.check();
    let said = loaded.render(&diags);
    assert!(program.is_some(), "{body}\n{said}");
    said.matches("with such values as keys").count()
}

#[test]
fn copies_given_to_a_new_set_or_map_are_warned_of() {
    for body in [
        "const ns: N[] = [w, w]; console.log(new Set<N>(ns).size);",
        "const ns: N[] = [w, v]; ns.push(w); console.log(new Set<N>(ns).size);",
        "console.log(new Set<N>([w, w]).size);",
        "console.log(new Map<N, string>([[w, \"x\"], [w, \"y\"]]).size);",
        "const ns: N[] = [w, w]; console.log(new Set<N | null>(ns).size);",
        "const ns: N[] = [w, w]; console.log(new Set<any>(ns).size);",
        "function uniq<T>(xs: T[]): number { return new Set(xs).size; } console.log(uniq<N>([w, w]));",
        "class S extends Set<N> {} const ns: N[] = [w, w]; console.log(new S(ns).size);",
    ] {
        assert_eq!(warned(body), 1, "{body}");
    }
}

#[test]
fn what_can_be_no_object_twice_is_not() {
    for body in [
        // Each of a variable of its own.
        "console.log(new Set<N>([w, v]).size);",
        "const ns: N[] = [w, v]; console.log(new Set<N>(ns).size);",
        "console.log(new Map<N, number>([[w, 1], [v, 2]]).size);",
        "console.log(new Set<N>([w]).size);",
        // A copy made for one of them is no key of another.
        "const ns: N[] = [{ a: 1 }, { a: 2 }]; console.log(new Set<N>(ns).size, new Set<N>([w, v]).size, new Set<N>([w]).size);",
        // No copies, or none in it.
        "console.log(new Set<W>([w, w]).size);",
        "const ns: N[] = [w, w]; console.log(ns.length, new Set<N>().size, new Set<number>([1, 1]).size);",
        "const ns: N[] = [{ a: w.a }, { a: w.a }]; console.log(new Set<N>(ns).size);",
    ] {
        assert_eq!(warned(body), 0, "{body}");
    }
}

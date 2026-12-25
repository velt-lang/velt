//! Views of arrays inside values held as `any` (`view_refusal/only_read.rs`): a program that only
//! reads such a value makes none (`Program::object_views`), as a view costs more than the copy that
//! says the same; one that could tell the copy does.

mod common;

use common::programs::ok_src;

const VALUE: &str = "type Shape = { items: { length: number }; n: number };
const v: any = { items: [1, 2], n: 1 };
";

fn pairs(src: &str) -> usize {
    ok_src(&format!("{VALUE}{src}")).object_views.pairs.len()
}

#[test]
fn a_value_only_read_is_copied() {
    for src in [
        "console.log((v as Shape).items.length, (v as Shape).n);",
        "function size(s: Shape): number { return s.items.length + s.n; }
         console.log(size(v as Shape));",
        "function log(s: Shape): void { if (s.n > 0) { console.log(`${s.items.length}`); } }
         log(v as Shape);",
    ] {
        assert_eq!(pairs(src), 0, "{src}");
    }
}

#[test]
fn a_value_that_could_change_before_it_is_read_is_viewed() {
    let grow = "function grow(): number { v.items.push(1); return 0; }\n";
    for src in [
        "const s = v as Shape; grow(); console.log(s.items.length);",
        "function size(s: Shape): number { grow(); return s.items.length; }
         console.log(size(v as Shape));",
        "function size(s: Shape, n: number): number { return s.items.length + n; }
         console.log(size(v as Shape, grow()));",
        "function later(s: Shape): () => number { return () => s.items.length; }
         console.log(later(v as Shape)());",
        "function part(s: Shape): { length: number } { return s.items; }
         console.log(part(v as Shape).length);",
        "function cut(s: Shape): void { s.items.length = 0; }
         cut(v as Shape);",
        "async function size(s: Shape): Promise<number> { await null; return s.items.length; }
         size(v as Shape);",
        "function size(s: Shape): number { return s.items.length; }
         function gen<T>(x: unknown): T { return x as T; }
         console.log(size(v as Shape), size(gen<Shape>(v)));",
    ] {
        assert!(pairs(&format!("{grow}{src}")) > 0, "{src}");
    }
}

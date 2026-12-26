//! A comment never changes what a program does, wherever it stands and however it is formatted.
//!
//! Each program below gets one comment at every place where that leaves its syntax tree as it was,
//! and the formatter's guarantees ([`common::check`]) must hold for each result. The comment is a
//! line comment, a block comment on one line, and a block comment over two lines, which counts as
//! a line break: after `return`, `throw` or `yield` a comment that ends the line ends the
//! statement (#6958), before `=>`, `++` or `as` it is a syntax error or another program.

mod common;

use common::{ast_shape, check, parses};

/// The last one is all that a search of the source for a word or a bracket could trip over.
const COMMENTS: [&str; 5] = [
    " // c\n",
    "\n// c\n",
    " /* c */ ",
    " /* c\n   d */ ",
    "/* readonly declare static x?: ' ) ] } , => = */",
];

/// Is `at` a place for a comment: not within a word, nor a second one in a run of spaces?
fn between_words(src: &str, at: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let before = src[..at].chars().next_back();
    let after = src[at..].chars().next();
    before != Some(' ') && !(before.is_some_and(word) && after.is_some_and(word))
}

/// Every program made from `src` by one comment that leaves the syntax tree as it was.
fn commented(src: &str) -> Vec<String> {
    assert!(parses(src), "does not parse: {src}");
    let shape = ast_shape(src);
    let mut out = vec![];
    for (at, _) in src.char_indices().filter(|&(at, _)| between_words(src, at)) {
        for comment in COMMENTS {
            let with = format!("{}{comment}{}", &src[..at], &src[at..]);
            if parses(&with)
                && velt_fmt::count_comments(&with) == velt_fmt::count_comments(src) + 1
                && ast_shape(&with) == shape
            {
                out.push(with);
            }
        }
    }
    out
}

#[track_caller]
fn hold(programs: &[&str]) {
    let mut failed = vec![];
    let mut tried = 0;
    for src in programs {
        for with in commented(src) {
            tried += 1;
            if let Err(why) = check(&with) {
                failed.push(format!("{with}\n=> {why}"));
            }
        }
    }
    assert!(tried > 20 * programs.len(), "only {tried} programs");
    assert!(
        failed.is_empty(),
        "{} of {tried} programs:\n{}",
        failed.len(),
        failed.join("\n----\n")
    );
}

#[test]
fn in_a_statement_that_a_line_break_ends() {
    hold(&[
        "function f() { return (<b />); }",
        "function f() { return (<b>x</b>) || y; }",
        "function f() { return (<b />) as T; }",
        "function f() { return (<b />) ? 1 : 2; }",
        "function f() { return a ? (<b />) : (<i />); }",
        "function f() { return a && (<b />); }",
        "function f() { return (<b />) satisfies T; }",
        "function f() { return (<b />).c; }",
        "function f() { return (<b />).c().d(e)[0]!; }",
        "function f() { return ((<b />), c); }",
        "function f() { return (<b>\n  x\n  <i />\n</b>); }",
        "function f() { return (((<b />))); }",
        "function f() { return (<b />) === c && (<i />); }",
        "function f() { return (a + b) * c; }",
        "function f() { return (a.b)++; }",
        "function f() { return (a.b) = 1; }",
        "function f() { return delete (a.b); }",
        "function f() { return (a); }",
        "function f() { return (a.b).c(d)[0]!; }",
        "function f() { return (x) => (<b />); }",
        "function f() { return ({ a: 1, b }); }",
        "function f() { return [a, (b)]; }",
        "function f() { throw (new Error(\"m\")); }",
        "function f() { throw (<b />); }",
        "function* g() { yield (a); yield* (b); const x = yield (c + d); }",
        "function* g() { yield (<b />); const x = yield (<i />); yield (<b />) || c; }",
    ]);
}

#[test]
fn before_a_token_that_must_follow_on_its_line() {
    hold(&[
        "const f = (x: number): number => (x);",
        "const f = async (x) => ({ a: x });",
        "const f = (x) => (y) => x + y;",
        "function f() { (a.b)++; --(a[0]); (a)--; (a.b) = 1; delete (a.b); }",
        "const x = (a) as T; const y = (b) satisfies U; const z = (c)!;",
        "const x = (<b />) as T; const y = [(<b />)];",
        "type A = B extends C ? D : E; type F = G<H>[]; type I = J[K];",
        "type U = (A | B)[]; type V = ((x: A) => B) | C;",
        "function f() { a: for (;;) { break a; continue a; } }",
        "async function f() { await (a); for await (const x of (y)) { z(x); } }",
        "function f() { return; }",
    ]);
}

#[test]
fn in_declarations() {
    hold(&[
        "class A<T> extends B<T> implements C { private readonly x: T = (1); static y?: number; }",
        "abstract class A { abstract m(): void; get g(): number { return (1); } set g(v: number) {} }",
        "class A { constructor(private readonly x: number, public y = (2)) { super(x); } async *m() {} }",
        "interface I<T> extends J { a: T; b?(x: T): void; readonly c: string }", "interface M { [k: string]: number }",
        "enum E { A = 1, B, C = \"c\" }",
        "import { a, b as c } from \"m\"; import * as d from \"n\"; export { a, c };",
        "export const x = 1; export function f(): void {} export default f;",
        "declare function f(x: number): void;",
    ]);
}

#[test]
fn in_statements_and_expressions() {
    hold(&[
        "const a = (<b />); let b = c && (<i />), d = e ? (<b />) : null;",
        "const f = () => (<b>text {x} {(<i />)}</b>); f((<b />), (<i />));",
        "const a = <b c={(<i />)} d={x} {...y}>{z}<i /></b>;",
        "if (a) { b(); } else if (c) { d(); } else { e(); }",
        "switch (a) { case 1: b(); break; case (2): default: c(); }",
        "try { a(); } catch (e) { b(e); } finally { c(); }",
        "for (let i = 0; i < n; i++) { a(i); } while (b) { c(); } do { d(); } while (e);",
        "const { a, b: c = 1, ...d } = e; const [f, , g = 2, ...h] = i;",
        "a?.b?.[c]?.(d); new A<B>(c, ...d); `t${a}u`; typeof a; void b; !c; -d;",
        "const o = { a, b: 1, c() { return 1; }, get d() { return 2; }, [e]: f, ...g };",
        "a = b ? c : d; a += b; a ??= b; x = (a, b); a.b.c().d().e();",
        "const f = function named(x) { return x; }; const g = async function () {};",
    ]);
}

/// What the tree doesn't keep and the printer reads from the source.
#[test]
fn between_the_words_the_tree_does_not_keep() {
    hold(&[
        "type F = (acc: A, [a, { b }]: B, c?: C, ...d: D[]) => R; type G = (A) => B;",
        "type T = [kind: A, size?: B, ...rest: C[]]; type U = readonly A[]; type V = (readonly A[])[];",
        "type O = { get v(): A; set v(x: A); m(x: B): C; n?(y: D): E; readonly f: G };",
        "class A extends Q { declare x: B; override readonly y: C; static z: D; protected async m(): E {} }",
        "abstract class A { abstract readonly x: B; abstract y?: C; protected abstract z: D; }",
        "const enum E { A } let x!: B; var y = 1, z = 2; let w = 3, v = 4;",
        "const a = { [\"k\"]: 1, [7]: 2, \"b-c\": 3, get d() { return 4; } }; interface I { [\"k\"]: A }",
        "try { a(); } catch (e: unknown) { b(); } a === b; c !== d; e == f;",
        "export default class A {} export type { B } from \"b\"; import type { C } from \"c\";",
        "class A { constructor(readonly a: B, protected readonly c = 1) {} get d(): E { return f; } }",
        "f(a, b, [c, d], { e, g }); function h<A extends B, C = D>(a: A, ...b: C[]): void {}",
    ]);
}

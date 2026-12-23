//! Unusual but valid syntax and comment placements: formatting must keep the AST and every
//! comment, and be idempotent. (Exact layouts are covered by `snapshots.rs`.)

mod common;

#[track_caller]
fn holds(src: &str) {
    assert!(common::parses(src), "test input does not parse:\n{src}");
    if let Err(msg) = common::check(src) {
        panic!("{msg}");
    }
}

#[test]
fn expressions() {
    holds(
        "function f() {
  const a = new Foo; const b = new ns.Bar<T>;
  const o = { \"a-b\": 1, 'c': 2, d, ...e };
  const s = P {}; const t = P { x: 1, ...q };
  const g = identity<string>(\"x\"); const h = f?.(x); const i = o?.[k]; const j = o?.p;
  const u = !(a) || ~x || -(-x) || + +x || - --x || - -x;
  const w = [...xs, 1]; call(...args);
  const c = a ? b : c ? d : e;
  const z = await load(); const y = x as (A | B); const v = x as i64 | null;
  const th = (x: i64): i64 throws E => x; const ft: () => Promise<i64> throws E = th2;
  const arrow = async (x) => x; const arrow2 = async () => {}; const arrow3 = (acc: i64) => acc;
  const obj = () => ({ a: 1 });
  x >>= 1; y >>>= 2; z **= 3; q ??= 4; r ||= s; m &&= n;
  const shifted = a >> b >>> c << d;
  const cmp = a >= b && c <= d && e > f && g < h;
  super.method(1); this.x.y().z;
  const nested = [[1, 2], [3, 4]];
  m[i, j] = m[a[i], b[j, k]] + n?.[i, j];
  const tpl = `${a}${`${b}`}`;
}",
    );
}

#[test]
fn quoted_property_names() {
    holds(
        "type H = { \"content-type\": string; readonly 'x-y'?: number; plain: boolean };
interface A { \"data-id\": string; \"aria-label\"?: string }
function f(h: H) {
  const { \"content-type\": ct, plain, 'x-y': n = 0 } = h;
  const v = h[\"content-type\"];
}",
    );
}

#[test]
fn template_computed_keys() {
    // A template key keeps its brackets: as a bare word `a-b` would not parse, and `0x10`
    // would read the key \"16\".
    holds(
        "const o: any = { [`a-b`]: 1, [`0x10`]: 2 };
const { [`a-b`]: t1, [`0x10`]: t4, [`x y`]: t8, [\"0x10\"]: q, [`z`]: z, [`\\u0041`]: u } = o;
function f() { ({ [`a-b`]: t1, [`x`]: x } = o); }",
    );
}

#[test]
fn resource_management() {
    holds(
        "class R { [Symbol.dispose]() {} async   [Symbol.asyncDispose]() {} }
interface D { [Symbol.dispose](): void; }
async function f(r: R) {
  using a = open();   await using b: R = await connect();
  r[Symbol.dispose](); r . x[Symbol.dispose]();
}",
    );
}

#[test]
fn generators() {
    holds(
        "function*   gen(): Generator<i64> { yield 1; yield; yield*  other(); const x = (yield 2); }
export function *ex(): Generator<i64> {}
class C { *items(): Generator<i64> { yield this.x; } static  *make(): Generator<i64> {} *[Symbol.iterator](): Iterator<i64> {} }",
    );
}

#[test]
fn async_generators() {
    holds(
        "async   function*   gen(): AsyncGenerator<i64> { yield await f(); yield*  other(); }
class C { async  *items(): AsyncGenerator<i64> { yield 1; } static async *make(): AsyncGenerator<i64> {} async *[Symbol.asyncIterator](): AsyncIterator<i64> {} }
async function g() { for  await  (const x of xs) { use(x); } for await (let [a, b] of pairs()) {} for (const y of ys) {} }",
    );
}

#[test]
fn iteration_protocol() {
    holds(
        "interface It<T, E   = never> { next(): IteratorResult<T> throws E; }
class R implements Iterable<i64> { [Symbol.iterator](): Iterator<i64> { return new I(); } }
type P<T, U=T[]> = U;
function f(r: R) { const it = r[Symbol.iterator](); }",
    );
}

#[test]
fn well_known_keys_through_global_this() {
    // The parser names `[globalThis.Symbol.iterator]` `[Symbol.iterator]`: printed as written,
    // in a declaration, an object literal and a member read (#4384).
    let src = "class R { [ globalThis . Symbol.iterator ](): Iterator<i64> { return new I(); } [globalThis.Symbol.for(\"k\")]() {} [Symbol.for(\"globalThis\")]() {} }
const o = { *[globalThis.Symbol.iterator](): Generator<i64> { yield 1; } };
function f(r: R) { const it = r[globalThis.Symbol.iterator](); }";
    holds(src);
    let out = velt_fmt::format_source(src).expect("formats");
    for written in [
        "[globalThis.Symbol.iterator](): Iterator<i64>",
        "[globalThis.Symbol.for(\"k\")]()",
        "  [Symbol.for(\"globalThis\")]()",
        "*[globalThis.Symbol.iterator](): Generator<i64>",
        "r[globalThis.Symbol.iterator]()",
    ] {
        assert!(out.contains(written), "`{written}` not kept:\n{out}");
    }
}

#[test]
fn well_known_keys_through_global_this_after_comments() {
    // A comment before `globalThis` in the brackets: the spelling stays, so a local `Symbol`
    // keeps meaning what it meant (the comment moves into the parameters, as for `Symbol.`).
    let src = "const Symbol = \"shadow\";
class R { [ /* lead */ globalThis.Symbol.iterator ]() { return [1][globalThis.Symbol.iterator](); } }
class S { [ // line
  globalThis.Symbol.asyncIterator ]() {} }";
    let out = velt_fmt::format_source(src).expect("formats");
    for written in [
        "[globalThis.Symbol.iterator](",
        "[globalThis.Symbol.asyncIterator](",
    ] {
        assert!(out.contains(written), "`{written}` not kept:\n{out}");
    }
    assert!(
        !out.contains("[Symbol."),
        "the spelling was dropped:\n{out}"
    );
    let again = velt_fmt::format_source(&out).expect("formats again");
    assert_eq!(again, out, "not idempotent");
}

#[test]
fn statements() {
    holds(
        "function f() {
  ;
  outer: { break outer; }
  do x++; while (c);
  for (x = 0; ; ) { break; }
  for (; i < n; ) i++;
  for (const [k, v] of m) {}
  for (let { a, b: c } of xs) {}
  try { a(); } catch { b(); }
  try { a(); } finally { b(); }
  if (a) {} else if (b) {} else {}
  function inner(): void {}
  struct Local { x: i64 }
  throw new Error(\"x\");
}",
    );
}

#[test]
fn items_and_types() {
    holds(
        "import \"side-effect\";
import { a as b, } from 'x';
export const X: [i64, string] = [1, \"a\"];
export declare async function ext(a: i64): i64;
export declare generated('./gen/write') function write<T>(out: string, v: T): void;
declare generated(\"g\") async function load<T>(s: string): T;
export type F = (x: i64) => (y: i64) => Map<string, (z: i64) => void>;
type G<T> = T[][] | ((A | B)[]) | null;
class Empty {}
struct S<T extends A & (B | C)> implements I { readonly a?: T; b: i64 = 1, }
interface I<T> extends A, B { f: T; g<U>(x: U): T; async h(); }
enum E { A, B = 2, }
enum Dir { Up = \"UP\", Down = 'DOWN' }
type Lit = \"a\" | 'b' | -1 | 2.5 | true | 1u8;
type Obj = { kind: \"a\"; x: i64, y: { z: string } } | {};
type Both = & A & { b: i64 } | (C | D) & E;
type Id = string & { __brand: \"Id\" };
type K = Both[\"b\"] | Obj[\"kind\" | \"x\"][];
extend Foo { static make(): Foo { return new Foo(); } }
class P { private a: i64; static readonly PI: f64 = 3.14; private static h(): i64 { return 1; } get n(): i64 { return 1; } set n(v: i64) { this.a = v; } set(k: i64) {} }
interface Q { get area(): f64; get x(): i64 { return 1; } set area(v: f64); }",
    );
}

#[test]
fn patterns() {
    holds(
        "function f() {
  const [a, , b, ...rest] = xs;
  const [c, ,] = ys;
  const { d, e: [g, h], ...others } = o;
  switch (v) {
    case 1: case 2:
      a();
    case -5: { b(); break; }
    case 'x': default:
      c(); break;
    case A.B:
  }
  switch (w) {}
}",
    );
}

#[test]
fn comments_in_odd_places() {
    holds(
        "/* a */ function /* b */ f /* c */ (/* d */ x /* e */: /* f */ i64 /* g */) /* h */ : i64 /* i */ {
  let /* j */ y: /* k */ i64 = /* l */ 1; // m
  const z = `${ /* inside template */ x }`;
  return /* n */ y
    // o
    + x;
}
const e = { /* empty */ };
const l = [ // lonely
];
enum E {
  A, // first
  // before B
  B,
  // end of enum
}
class C {
  x: i64; /* after x */ y: i64;
  // end of class
}
function h() {
  switch (v) { // after head
    case 1: // one
      a();
    // before default
    default:
      b(); // after b
    // end of switch
  }
}
function g() {
  if (a) {
    b();
  } // after then
  else {
    c();
  }
  call(a, /* mid */ b, c /* end */);
  obj.method(x) // trailing chain
    .other(y);
}
/* last */",
    );
}

#[test]
fn crlf_and_bom() {
    holds("\u{feff}// bom\r\nfunction f() {\r\n  const t = `a\r\nb`;\r\n}\r\n");
}

/// Comma lists in a `for` head are desugared by the parser and printed back as written.
#[test]
fn for_comma_lists() {
    let src = "function f() {
  l: for (let i = 0, j: usize = 3; i < j; i++, j--) {
    continue l;
  }
  for (a = 1, b = 2; a < b; a++, b += 0, c()) {}
}
";
    holds(src);
    assert_eq!(velt_fmt::format_source(src).ok().as_deref(), Some(src));
}

/// `for...in` is parsed as a loop over `Object.keys(o)` and printed back as written.
#[test]
fn for_in_prints_as_written() {
    let src = "function f(o: { a: number }) {
  for (const k in o) {
    console.log(k);
  }
  for (let k of Object.keys(o)) {}
}
";
    holds(src);
    assert_eq!(velt_fmt::format_source(src).ok().as_deref(), Some(src));
}

/// A `for...of` / `for...in` over a target declared elsewhere (a hidden loop variable assigned
/// to the target first in the body) and holes in an array target print back as written.
#[test]
fn loop_targets_and_holes_print_as_written() {
    let src = "function f(xs: number[], m: Map<string, number>) {
  let x = 0;
  let k = \"\";
  for (x of xs) {
    console.log(x);
  }
  for ([k, x] of m) {}
  for (k in { a: 1 }) {}
  for ({ a = 9 } of [{ a: 1 }]) {}
  for ([, x] of [[\"a\", 1]]) {}
  [x, , k] = [1, 2, \"s\"];
  ({ x, k = \"d\" } = o);
}
";
    holds(src);
    assert_eq!(velt_fmt::format_source(src).ok().as_deref(), Some(src));
}

/// Overload signatures print before their implementation, with the comments between them.
#[test]
fn overloads_print_as_written() {
    let src = "// head
export function f(a: string): string; // one
// between
export function f(a: number): number;
export function f(a: string | number): string | number {
  return a;
}

class C {
  static m(): void;
  // mid
  static m(x?: number): void {}
  async n(): Promise<void>;
  async n(x?: number): Promise<void> {}
}

async function g(): Promise<void>;
async function g(x?: number): Promise<void> {}
";
    holds(src);
    assert_eq!(velt_fmt::format_source(src).ok().as_deref(), Some(src));
}

/// `bool` and `boolean` name the same type; the formatter keeps the spelling written (#353).
#[test]
fn bool_and_boolean_keep_their_spelling() {
    let src = "function f(a: bool, b: boolean): bool | boolean {
  const xs: Array<boolean> = [a];
  const g: (x: bool) => boolean = (x) => !x;
  return g(b) && xs[0];
}
";
    holds(src);
    assert_eq!(velt_fmt::format_source(src).ok().as_deref(), Some(src));
}

#[test]
fn readonly_fields_in_object_types() {
    holds("type User = { readonly id: number; readonly email?: string; readonly: bool };\n");
    let out = velt_fmt::format_source("type U = {readonly   id : i64};\n").unwrap();
    assert_eq!(out, "type U = { readonly id: i64 };\n");
}

#[test]
fn a_written_null_of_an_optional_field_stays() {
    // `a?: T | null` keeps an absent key apart from a present `null`: it is not `a?: T`.
    holds(
        "type U = { a?: string | null; b?: string; c: string | null };
",
    );
    holds(
        "interface I {
  deletedAt?: string | null;
}
",
    );
    let out = velt_fmt::format_source(
        "type U = {a?:string|null};
",
    )
    .unwrap();
    assert_eq!(
        out,
        "type U = { a?: string | null };
"
    );
}

#[test]
fn private_names() {
    holds(
        "class A {
  #x = 1;
  static readonly #K: i64 = 2;
  #m(): i64 { return this.#x + A.#K; }
  get #v(): i64 { return this.#x; }
  set #v(n: i64) { this.#x = n; }
  has(o: A | null): boolean { return o != null && #x in o && o.#x > 0; }
}",
    );
}

#[test]
fn an_optional_function_field_keeps_its_unparenthesized_form() {
    // `get?: (t: any) => any` is valid TypeScript (lib.es2015.proxy.d.ts writes it so).
    holds(
        "type H = {
  get?: (target: any, p: string, receiver: any) => any;
  has?: (target: any, p: string) => boolean;
  f?: (() => void) | null;
};
",
    );
    holds("function f(cb?: (x: i64) => void) {}\n");
    let out = velt_fmt::format_source("type H = { g?: ((x: i64) => i64) };\n").unwrap();
    assert_eq!(out, "type H = { g?: (x: i64) => i64 };\n");
}

/// `p?: T | null | undefined` and `p?: T | null` keep their written `null` (#930): without it the
/// parameter would be a `T | undefined`.
#[test]
fn optional_parameters_with_both_nothings() {
    holds(
        "function f(p?: string | null | undefined, q?: number | undefined, r?: number | null) {}
const g = (p?: string | null | undefined) => p;",
    );
}

/// String and template escapes keep their spelling (#1265): `"\d"` is `"d"` once cooked, but the
/// source still says `\d`, and a line continuation stays where it was written.
#[test]
fn string_escapes_keep_their_spelling() {
    let src = r#"const a = "b(\d)\q\ \x41\u{42}";
const b = 'it\'s \d';
const c = `\d${a}\q\
z`;
const d = "one \
two";
"#;
    let out = velt_fmt::format_source(src).unwrap();
    assert_eq!(out, src.replace(r"'it\'s \d'", r#""it's \d""#));
    holds(src);
}

/// A root file whose statement uses a declaration below it is valid syntax (the checker reports
/// the early use, #1438): it formats like any other file.
#[test]
fn early_use_of_a_later_declaration_formats() {
    let src = "console.log(  K );\nconst K = 1;\nnew  Box();\nclass Box {}\n";
    let out = velt_fmt::format_source(src).unwrap();
    assert_eq!(
        out,
        "console.log(K);\nconst K = 1;\nnew Box();\n\nclass Box {}\n"
    );
}

#[test]
fn host_function_declarations() {
    holds(
        "declare host(\"app\") function greet(name: string, buf: readonly u8[]): string;
export declare host('dom') function query(selector: string): HostRef | null;
declare host(\"app\") async function later(): Promise<i32>;",
    );
    let out =
        velt_fmt::format_source("export  declare host( 'dom' )  function  q(a:i32):void").unwrap();
    assert_eq!(
        out,
        "export declare host(\"dom\") function q(a: i32): void;\n"
    );
}

#[test]
fn intrinsic_function_declarations() {
    holds(
        "@intrinsic
export declare function arraySwap<T>(xs: Mut<T[]>, i: usize, j: usize): void;

@intrinsic
export declare unsafe function addressLoad<T>(address: usize): T;",
    );
}

#[test]
fn large_arrays_of_numbers_keep_every_element_as_written() {
    // Packed by the compiler's parse (#2421), printed by the formatter element by element.
    let elems: Vec<String> = (0..40)
        .map(|i| match i % 4 {
            0 => format!("0x{i:X}"),
            1 => format!("- {i}"),
            2 => format!("{i}.50"),
            _ => format!("1_{i:03}"),
        })
        .collect();
    let src = format!(
        "const T: f64[] = [{}, /* last */ 7];\nconst U = [\n  1, // one\n  2,\n{}\n];\n",
        elems.join(", "),
        (3..30)
            .map(|i| format!("  {i},"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    holds(&src);
    let out = velt_fmt::format_source(&src).expect("formats");
    assert!(
        out.contains("[\n  0x0,\n  -1,\n  2.50,\n  1_003,\n  0x4,\n"),
        "{out}"
    );
    assert!(out.contains("1, // one\n  2,\n  3,\n"), "{out}");
}

/// A default the function applies itself (an arrow's, or one reading an earlier parameter) gets
/// the parser's `| undefined` (zero-width): the parameter is printed as written.
#[test]
fn a_default_applied_in_the_function_keeps_its_written_type() {
    let src = "const t = (hex: string, openssl: bool = false): string => hex;\nfunction f(a: i64, b: i64 = a * 2): i64 { return a + b; }\nconst g = (x: string | undefined = \"d\"): string => x;\n";
    let out = velt_fmt::format_source(src).unwrap();
    assert_eq!(out, "const t = (hex: string, openssl: bool = false): string => hex;\n\nfunction f(a: i64, b: i64 = a * 2): i64 {\n  return a + b;\n}\n\nconst g = (x: string | undefined = \"d\"): string => x;\n");
}

/// A list broken over lines has a comma after its last entry, but not after a rest parameter or a
/// rest element: a syntax error in JavaScript (TypeScript's TS1013).
#[test]
fn no_comma_after_a_rest_parameter_or_element() {
    let long = "a_name_that_takes_its_share_of_the_line";
    let src = format!(
        "function f({long}1: string, {long}2: string, ...others: string[]): void {{}}\nconst g = ({long}1: string, {long}2: string, ...others: string[]): void => {{}};\nconst [{long}1, {long}2, ...{long}3] = xs;\nconst {{ {long}1, {long}2, ...{long}3 }} = o;\nfunction h({long}1: string, {long}2: string, last: string[]): void {{}}\n"
    );
    holds(&src);
    let out = velt_fmt::format_source(&src).unwrap();
    assert_eq!(out.matches("  ...others: string[]\n)").count(), 2, "{out}");
    assert_eq!(out.matches(&format!("  ...{long}3\n")).count(), 2, "{out}");
    assert!(out.contains("  last: string[],\n)"), "{out}");
}

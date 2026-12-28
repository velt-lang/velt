//! The views found through the index of the objects' field names (`view_refusal/index.rs`, #7611) are
//! those a look at every pair of types finds: each check here does both and stops where they differ
//! (`velt_sema::compare_views`), with the types in the same order.
//!
//! `VELT_VIEW_PAIRS=1` has any compiler built with debug assertions do so: the goldens can be run
//! with it (`VELT_VIEW_PAIRS=1 VELT_GOLDEN=any cargo test --workspace --test golden`).

#![cfg(debug_assertions)]

mod common;

use common::programs::{load_file, load_src, repo_root};
use velt_sema::{check_work, compare_views};

/// Checks `src` both ways; how many views it has.
fn views(src: &str) -> usize {
    compare_views();
    let loaded = load_src(src);
    let (program, diags) = loaded.check();
    let program = program.unwrap_or_else(|| panic!("{}", loaded.render(&diags)));
    program.object_views.pairs.len()
}

/// Object types of many shapes held as `any`: `use_` gives or casts them to others.
fn held(use_: &str) -> String {
    format!(
        "interface A {{ a: number; b: string }}
interface AB {{ a: number; b: string; c?: boolean }}
interface N {{ n: {{ a: number }}; list: {{ a: number }}[] }}
interface G<T> {{ g: T; k: number }}
type U = {{ kind: 'x'; x: number }} | {{ kind: 'y'; y: string }};
class C {{ a = 1; b = 's'; get c(): boolean {{ return true; }} set d(v: number) {{ this.a = v; }} m(): number {{ return 1; }} }}
class D extends C {{ e = 5; }}
class P<T> {{ constructor(public g: T) {{}} k = 2; }}
const keep: any[] = [];
function main() {{
  const a: A = {{ a: 1, b: 'b' }}; keep.push(a);
  const ab: AB = {{ a: 1, b: 'b' }}; keep.push(ab);
  const n: N = {{ n: {{ a: 1 }}, list: [{{ a: 2 }}] }}; keep.push(n);
  const g: G<string> = {{ g: 's', k: 1 }}; keep.push(g);
  const u: U = {{ kind: 'x', x: 1 }}; keep.push(u);
  keep.push(new C(), new D(), new P<number>(3), [1, 2], {{ a: 3, z: 1 }}, {{}});
  const r: Record<string, number> = {{ a: 1 }}; keep.push(r);
  const lit = {{ get a() {{ return 4; }}, b: 'l' }}; keep.push(lit);
  for (const x of keep) {{ look(x); }}
}}
{use_}
"
    )
}

#[test]
fn both_ways_find_the_same_views() {
    let uses = [
        "type W = { a: number }; function look(x: any): void { const w = x as W; w.a = 5; }",
        "type W = { a: number }; function look(x: any): void { const w: W = x; w.a = 5; }",
        "type W = { a: number; q: number }; function look(x: any): void { const w: W = x; w.q = 5; }",
        "type W = { a: number; q: number }; function look(x: any): void { const w = x as W; w.q = 5; }",
        "type W = { a: number; q: number }; function look(x: any): void { const w: W = x; w.a = 5; }",
        "type W = { a?: number; q?: number }; function look(x: any): void { const w: W = x; w.a = 5; }",
        "type W = { a?: number; q?: number }; function look(x: any): void { const w = x as W; w.q = 5; }",
        "type W = { p?: number; q?: number }; function look(x: any): void { const w: W = x; w.q = 5; }",
        "type W = { p?: number; q?: number }; function look(x: any): void { const w: W = x; console.log(w.q); }",
        "type W = {}; function look(x: any): void { const w: W = x; keep.push(w); }",
        "type W = { a: number | string }; function look(x: any): void { const w: W = x; w.a = 5; }",
        "type W = { c: boolean }; function look(x: any): void { const w = x as W; console.log(w.c, w); }",
        "type W = { m(): number }; function look(x: any): void { const w = x as W; keep.push(w); }",
        "type W = { n: { a: number } }; function look(x: any): void { const w: W = x; w.n.a = 5; }",
        "type W = { list: { a: number }[] }; function look(x: any): void { const w: W = x; w.list[0].a = 5; }",
        "type W = { g: string }; function look(x: any): void { const w = x as W; w.g = 'q'; }",
        "function look(x: any): void { const w = x as G<number>; w.g = 4; }",
        "function cast<T>(x: any): T { return x as T; } function look(x: any): void { const w = cast<{ a: number }>(x); w.a = 9; }",
        "function look(x: any): void { const w = x as U; if (w.kind === 'x') { w.x = 5; } }",
        "function look(x: any): void { const w = x as { a: number } | string; if (typeof w !== 'string') { w.a = 5; } }",
        "function look(x: any): void { const w: Record<string, number> = x; w['a'] = 5; }",
        "function look(x: any): void { const ws = x as { a: number }[]; for (const w of ws) { w.a = 1; } }",
        "type W = { length: number }; function look(x: any): void { const w = x as W; w.length = 0; }",
        "type W = { a: number }; const p: any = new Proxy({ a: 1 } as W, {}); function look(x: any): void { const w = x as W; w.a = 2; const q = p as W; q.a = 3; }",
        "type W = { a: number; b: string }; function of(c: A): W { return c as unknown as W; } function look(x: any): void { const w = of({ a: 1, b: 's' }); w.a = 2; const v: W = x; v.b = 't'; }",
        "interface I { a: number; h(): number } class H implements I { a = 1; h(): number { return 1; } } type W = { a: number; q?: number }; function of(c: I): W { return c as unknown as W; } function look(x: any): void { const w = of(new H()); w.q = 2; keep.push(new H(), x); }",
        "type W = { a: number }; function look(x: any): void { x.zz = 1; const w: W = x; w.a = 5; delete x.zz; }",
        // A method of a class that meets a field of a function type, an inherited one too, and a write to it.
        "class M { v = 1; m(): number { return this.v; } } class N extends M { u = 2; } type W = { m: () => number }; function look(x: any): void { keep.push(new M(), new N()); const w: W = x; w.m = () => 5; }",
        "class M { v = 1; m(): number { return this.v; } } class N extends M { u = 2; } type W = { m: () => number; v: number }; function look(x: any): void { keep.push(new M(), new N()); const w = x as W; w.m = () => 5; w.v = 2; }",
        "class M { v = 1; m(): number { return this.v; } } type W = { m: () => number }; function look(x: any): void { keep.push(new M()); const w = x as W | string; if (typeof w !== 'string') { w.m = () => 5; } }",
        "class M { v = 1; m(): number { return this.v; } } type W = { m: () => number }; function of(c: M): W { const a: any = c; return a as W; } function look(x: any): void { const w = of(new M()); w.m = () => 5; keep.push(w, x); }",
        // A field the object gets at another cast, or through the `any` itself (#7757).
        "type W = { zz: number }; function look(x: any): void { x.zz = 1; const w = x as W; w.zz = 5; }",
        "type W = { zz: number; a: number }; function look(x: any): void { x.zz = 1; const w: W = x; console.log(w.zz); }",
        "type W = { zz: number }; function look(x: any): void { (x as { a: number; zz?: number }).zz = 1; const w = x as W; console.log(w.zz); }",
        "type W = { zz: number; yy: number }; function look(x: any): void { (x as { zz?: number }).zz = 1; (x as { zz: number; yy?: number }).yy = 1; const w = x as W; w.yy = 2; }",
        "type W = { zz: number; yy: number }; function look(x: any): void { (x as { zz?: number }).zz = 1; const w = x as W; w.zz = 2; }",
        "type W = { zz?: number }; function look(x: any): void { x.zz = 1; const w = x as W; x.zz = 2; console.log(w.zz); }",
        "type W = { zz?: number }; function look(x: any): void { x.zz = 1; const w: W = x; x.zz = 2; console.log(w.zz); }",
        "type W = { zz: number }; function of(c: A): void { (c as any as { zz?: number }).zz = 1; } function look(x: any): void { of({ a: 1, b: 's' }); const w = x as W; console.log(w.zz); }",
        // The same of an object in a field of another one that is cast (#7828).
        "type W = { zz: number }; type H = { in: W }; function look(x: any): void { (x as { zz?: number }).zz = 1; const h: any = { in: x }; (h as H).in.zz = 5; }",
        "type W = { zz: number }; type H = { in: W | null; n?: { at: W } }; function look(x: any): void { x.zz = 1; const h: any = { in: x, n: { at: x } }; const w = h as H; if (w.in) { w.in.zz = 5; } console.log(w.n?.at.zz); }",
        "type W = { zz: number }; type H = { in: W }; function look(x: any): void { (x as { zz?: number }).zz = 1; const h: Record<string, any> = { in: x }; const w = h as unknown as H; w.in.zz = 5; }",
        "type W = { a: number }; const f = Object.freeze({ a: 1 }); function look(x: any): void { keep.push(f); const w = x as W; w.a = 5; }",
    ];
    let mut found = 0;
    for u in uses {
        eprintln!("{u}");
        compare_views();
        let loaded = load_src(&held(u));
        // (One the checker refuses says so after the same look.)
        let (program, _) = loaded.check();
        found += program.map_or(0, |p| p.object_views.pairs.len());
    }
    assert!(found > 40, "{found} views");
}

#[test]
fn a_program_with_a_view_says_so() {
    let look = "type W = { a: number }; function look(x: any): void { const w = x as W; w.a = 5; }";
    assert!(views(&held(look)) > 3);
}

/// One golden in forty whose name says that it is about views, casts, records or `any`; all of them with
/// `VELT_VIEW_PAIRS=all`.
#[test]
fn both_ways_find_the_same_views_in_the_goldens() {
    compare_views();
    let every = std::env::var("VELT_VIEW_PAIRS").is_ok_and(|v| v == "all");
    let dir = repo_root().join("tests/golden/lang");
    let mut files: Vec<_> = (std::fs::read_dir(dir).expect("the goldens"))
        .filter_map(|f| f.ok().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "velt"))
        .filter(|p| {
            let name = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let about = ["view", "any_", "cast", "record", "proxy"];
            !name.starts_with('_') && about.iter().any(|a| name.contains(a))
        })
        .collect();
    files.sort();
    let before = check_work().view_pairs;
    for f in files.iter().step_by(if every { 1 } else { 40 }) {
        eprintln!("{}", f.display());
        _ = load_file(f).check();
    }
    assert!(check_work().view_pairs > before);
}

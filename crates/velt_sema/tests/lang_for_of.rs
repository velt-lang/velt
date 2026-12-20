//! `for...of` over a temporary array of non-Copy elements consumes it (owned elements);
//! over a place it borrows them.

mod common;

use common::programs::{err_src, ok_src};

const LOAD: &str = "function load(): string[] { return [\"a\", \"b\"]; }";

/// Strings are values: an element of a borrowed `string[]` can be pushed elsewhere (a copy).
#[test]
fn string_elements_of_places_are_copied() {
    ok_src(&format!(
        "{LOAD} function main() {{ const xs = load(); const out: string[] = [];
           for (const s of xs) {{ out.push(s); }} console.log(xs, out); }}"
    ));
}

#[test]
fn temporaries_are_consumed_and_elements_can_be_moved() {
    ok_src(&format!(
        "{LOAD} function main() {{ const out: string[] = [];
           for (const s of load()) {{ out.push(s); }}
           for (let s of [\"x\"]) {{ s += \"!\"; out.push(s); }}
           for (const [a, b] of [[\"p\", \"q\"]]) {{ out.push(b); out.push(a); }}
           console.log(out); }}"
    ));
}

#[test]
fn places_are_still_borrowed() {
    // Semantics stage 2: an element pushed elsewhere is shared.
    ok_src(
        "function load(): i64[][] { return [[1], [2]]; }
         function main() { const xs = load(); const out: i64[][] = [];
           for (const s of xs) { out.push(s); } }",
    );
    let r = err_src(&format!(
        "{LOAD} function main() {{ for (const s of load()) {{ s = \"z\"; }} }}"
    ));
    assert!(r.contains("cannot assign"), "{r}");
}

/// `ForOf::share_elems` of the loops in `f`'s body, outer loops first.
fn share_elems(p: &velt_sema::hir::Program, f: &str) -> Vec<bool> {
    use velt_sema::hir::{Block, StmtKind as S};
    fn walk(b: &Block, out: &mut Vec<bool>) {
        for s in &b.stmts {
            if let S::ForOf {
                body, share_elems, ..
            } = &s.kind
            {
                out.push(*share_elems);
                walk(body, out);
            }
        }
    }
    let mut out = vec![];
    walk(&common::hir_walk::func(p, f).body.block, &mut out);
    out
}

/// A body that replaces (a part of) the element a binding refers to (#1863) makes the
/// bindings take shares; one that only changes the element in place, or replaces a part no
/// binding refers to, leaves the loop as it is (no count per element).
#[test]
fn bindings_share_elements_the_body_replaces() {
    let p = ok_src(
        "class V { n: i64 = 0; w: V[] = []; }
         function replaced(vs: V[]) { for (const v of vs) { vs[0] = new V(); console.log(v.n); } }
         function compound(ss: string[]) { for (const s of ss) { ss[0] += \"x\"; console.log(s); } }
         function nested(g: V[][]) { for (const row of g) { for (const v of row) { row[0] = new V(); console.log(v.n); } } }
         function part(ps: [V, V][]) { for (const [a, b] of ps) { ps[0][1] = new V(); console.log(a.n, b.n); } }
         function in_place(vs: V[]) { for (const v of vs) { v.n = 1; vs[0].n = 2; vs[0].w.push(new V()); console.log(v.n); } }
         function other_part(ps: [V, V][]) { for (const [a] of ps) { ps[0][1] = new V(); console.log(a.n); } }
         function reads(vs: V[]) { for (const v of vs) { console.log(v.n, vs[0].n, vs.length); } }
         function numbers(ns: i64[]) { for (const n of ns) { ns[0] = 5; console.log(n); } }
         function main() {}",
    );
    for f in ["replaced", "compound", "part"] {
        assert_eq!(share_elems(&p, f), [true], "{f}");
    }
    assert_eq!(share_elems(&p, "nested"), [false, true]);
    for f in ["in_place", "other_part", "reads", "numbers"] {
        assert_eq!(share_elems(&p, f), [false], "{f}");
    }
}

/// `ForOf::elems_stay` of the loops in `f`'s body, outer loops first.
fn elems_stay(p: &velt_sema::hir::Program, f: &str) -> Vec<bool> {
    use velt_sema::hir::{Block, StmtKind as S};
    fn walk(b: &Block, out: &mut Vec<bool>) {
        for s in &b.stmts {
            if let S::ForOf {
                body, elems_stay, ..
            } = &s.kind
            {
                out.push(*elems_stay);
                walk(body, out);
            }
        }
    }
    let mut out = vec![];
    walk(&common::hir_walk::func(p, f).body.block, &mut out);
    out
}

/// A loop over class instances whose body removes or overwrites no element of any array that
/// may hold them, and runs no code of the program, binds each element without a share of its own
/// (a BFS's neighbor loop); anything that might release an element keeps the share.
#[test]
fn class_elements_the_body_leaves_in_place_stay() {
    let p = ok_src(
        "class N { d: i64 = -1; nb: N[] = []; }
         interface I { d: i64; }
         function bfs(cur: N, queue: N[]) { for (const n of cur.nb) { if (n.d < 0) { n.d = cur.d + 1; queue.push(n); } } }
         function reads(cur: N) { for (const n of cur.nb) { n.d = cur.nb.length + n.nb.length; } }
         function pops(cur: N, others: N[]) { for (const n of cur.nb) { others.pop(); n.d = 1; } }
         function sets(cur: N, others: N[]) { for (const n of cur.nb) { others[0] = new N(); n.d = 1; } }
         function wider(cur: N, others: (N | null)[]) { for (const n of cur.nb) { others[0] = null; n.d = 1; } }
         function iface(cur: N, others: I[]) { for (const n of cur.nb) { others.pop(); n.d = 1; } }
         function calls(cur: N) { for (const n of cur.nb) { reads(n); } }
         function prints(cur: N) { for (const n of cur.nb) { console.log(n.d); } }
         function news(cur: N) { for (const n of cur.nb) { n.d = new N().d; } }
         function numbers(cur: N, ns: i64[]) { for (const n of cur.nb) { ns.pop(); ns[0] = n.d; } }
         function strings(xs: string[], ys: string[]) { for (const s of xs) { ys.push(s); } }
         function main() {}",
    );
    for f in ["bfs", "reads", "numbers"] {
        assert_eq!(elems_stay(&p, f), [true], "{f}");
    }
    for f in [
        "pops", "sets", "wider", "iface", "calls", "prints", "news", "strings",
    ] {
        assert_eq!(elems_stay(&p, f), [false], "{f}");
    }
}

/// A `push` to an array of class instances moves the element pointers, not the objects: a loop
/// over an array inside one of those objects may push to it (a BFS over `queue[i].next`). An
/// element stored inline (a tuple) moves with the push: still an error.
#[test]
fn a_push_beside_a_loop_inside_an_element_object_is_allowed() {
    ok_src(
        "class N { d: i64 = 0; next: N[] = []; }
         function main() { const queue: N[] = [new N()];
           for (const nb of queue[0].next) { queue.push(nb); } console.log(queue.length); }",
    );
    let r = err_src(
        "function main() { const rows: [i64[], i64][] = [[[1], 2]];
           for (const x of rows[0][0]) { rows.push([[x], x]); } }",
    );
    assert!(r.contains("while a `for...of` loop iterates"), "{r}");
}

/// `ForOf::array_stays` of the loops in `f`'s body, outer loops first.
fn array_stays(p: &velt_sema::hir::Program, f: &str) -> Vec<bool> {
    use velt_sema::hir::{Block, StmtKind as S};
    fn walk(b: &Block, out: &mut Vec<bool>) {
        for s in &b.stmts {
            if let S::ForOf {
                body, array_stays, ..
            } = &s.kind
            {
                out.push(*array_stays);
                walk(body, out);
            }
        }
    }
    let mut out = vec![];
    walk(&common::hir_walk::func(p, f).body.block, &mut out);
    out
}

/// A loop over an array reached through fields reads it in place when the body leaves alive
/// everything that holds it: no field referring to an object written, no element of such an
/// array released, no code of the program run, and the variable the place starts from not
/// moved.
#[test]
fn arrays_reached_through_fields_the_body_leaves_alone_stay() {
    let p = ok_src(
        "class N { d: i64 = -1; nb: N[] = []; up: N | null = null; }
         class G { root: N | null = null; }
         function bfs(cur: N, queue: N[]) { for (const n of cur.nb) { if (n.d < 0) { n.d = cur.d + 1; queue.push(n); } } }
         function deep(g: G) { if (g.root === null) { return; } for (const n of g.root.nb) { n.d = 0; } }
         function unlinks(cur: N) { for (const n of cur.nb) { n.up = null; } }
         function pops(cur: N, others: N[]) { for (const n of cur.nb) { others.pop(); n.d = 1; } }
         function calls(cur: N) { for (const n of cur.nb) { bfs(n, []); } }
         function moves(keep: N[]) { const cur = new N(); for (const n of cur.nb) { const c = cur; n.d = c.d; break; } }
         function element(xs: N[]) { for (const n of xs[0].nb) { n.d = 0; } }
         function local(xs: N[]) { for (const n of xs) { n.d = 0; } }
         function main() {}",
    );
    for f in ["bfs", "deep"] {
        assert_eq!(array_stays(&p, f), [true], "{f}");
    }
    for f in ["unlinks", "pops", "calls", "moves", "element", "local"] {
        assert_eq!(array_stays(&p, f), [false], "{f}");
    }
}

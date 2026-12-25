//! A value one operand gives away and another keeps borrowed is shared (`moves/keeps.rs`, #5467),
//! and nothing else is.

mod common;

use common::hir_walk::{exprs, func};
use common::programs::{err_src, ok_src};
use velt_sema::hir::{Callee, Def, ExprKind as E, Intrinsic, PassMode};

const PRE: &str = "
class Base { n: number = 1; }
class Sub extends Base { m: number = 2; }
function up(a: Sub, b: Base): number { const k: Sub[] = [a]; return b.n + k.length; }
function union(a: number[], b: string | number[]): number { const k: number[][] = [a]; return (typeof b === \"string\" ? 1 : 2) + k.length; }
function handle<T>(a: T, b: number[]): number { const k: T[] = [a]; return b.length + k.length; }
function eat(a: number[]): number { const k: number[][] = [a]; return k.length; }
function own(a: number[], b: number[]): number { const k: number[][] = [a]; return b.length + k.length; }
function own2(b: number[], a: number[]): number { const k: number[][] = [a]; return b.length + k.length; }
function num(a: number[], n: number): number { const k: number[][] = [a]; return n + k.length; }
function call(a: number[], f: () => number): number { const k: number[][] = [a]; return f() + k.length; }
";

/// The shares in `main`'s body, `body`.
fn shares(body: &str) -> usize {
    shares_beside("", body)
}

/// [`shares`] in a program that also has `decls`.
fn shares_beside(decls: &str, body: &str) -> usize {
    let p = ok_src(&format!("{PRE} {decls} function main() {{ {body} }}"));
    let share = |e: &&velt_sema::hir::Expr| {
        matches!(
            &e.kind,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                ..
            }
        )
    };
    exprs(func(&p, "main")).into_iter().filter(share).count()
}

#[test]
fn a_borrow_kept_by_the_call_shares_the_move() {
    for call in [
        "own(xs, xs)",
        "own2(xs, xs)",
        "call(xs, () => xs.length)",
        "own(xs.length > 1 ? xs : [1], xs)",
        "own(xs, xs.length > 1 ? xs : [1])",
        "own2(xs, [eat(xs)])",
        "xs[eat(xs)]",
    ] {
        let n = shares(&format!("const xs = [1, 2]; console.log({call});"));
        assert_eq!(n, 1, "{call}");
    }
}

#[test]
fn a_value_read_before_the_call_keeps_the_move() {
    for call in [
        "num(xs, xs.length)",
        "num(xs, xs[0])",
        "num(xs, xs[0] + own([1], [xs.length]))",
        "own(xs, ys)",
        "own(xs, [xs.length])",
        "eat(xs) + ys.length",
    ] {
        let n = shares(&format!(
            "const xs = [1, 2]; const ys = [3]; console.log({call});"
        ));
        assert_eq!(n, 0, "{call}");
    }
    // The entry's old value is read, then the key is handed over.
    let map = "const m = new Map<string, number>(); const k = `${m.size}`;
               m.set(k, (m.get(k) ?? 0) + 1);";
    assert_eq!(shares(map), 0);
}

#[test]
fn the_left_side_of_an_operator_shares_the_move() {
    let eats = "function eats(s: string): string { const k: string[] = [s]; return k[0]; }";
    for op in ["===", "!==", "<", "+"] {
        let main = format!("const s = \"a\".repeat(30); console.log(s {op} eats(s));");
        assert_eq!(shares_beside(eats, &main), 1, "{op}");
    }
    // Its length is read before the right side runs.
    let main = "const s = \"a\".repeat(30); console.log(s.length + eats(s).length);";
    assert_eq!(shares_beside(eats, main), 0);
}

#[test]
fn a_borrow_seen_as_another_type_shares_the_move() {
    assert_eq!(shares("const s = new Sub(); console.log(up(s, s));"), 1);
    assert_eq!(shares("const xs = [1, 2]; console.log(union(xs, xs));"), 1);
}

#[test]
fn the_value_of_a_shared_handle_holds_the_handle() {
    let body = "const x = shared([1, 2]); console.log(handle(x, x));";
    assert_eq!(shares(body), 1);
}

#[test]
fn an_element_passed_on_is_a_share_of_its_own() {
    // The array is not needed once its element is shared.
    let body = "const xs = [[1], [2]]; const k = (a: number[][], b: number[]): number => {
                  const all: number[][][] = [a]; return b.length + all.length; };
                console.log(k(xs, xs[0]));";
    assert_eq!(shares(body), 0);
}

#[test]
fn a_disjoint_part_keeps_the_move() {
    let two = "const o = { a: [1], b: [2] };";
    assert_eq!(shares(&format!("{two} console.log(own(o.a, o.b));")), 0);
    assert_eq!(shares(&format!("{two} console.log(own(o.a, o.a));")), 1);
}

#[test]
fn a_move_that_cannot_be_shared_is_reported_once() {
    let src = |params: &str| {
        format!(
            "class Res {{ n: number = 1; [Symbol.dispose]() {{}} }}
             const keep: Res[] = [];
             function own({params}): number {{ keep.push(a); return b.n; }}
             function main() {{ using r = new Res(); console.log(own(r, r)); }}"
        )
    };
    // The move is first: the borrow the call keeps is a use after it.
    let r = err_src(&src("a: Res, b: Res"));
    assert!(r.contains("4:72: error: use of moved value `r`"), "{r}");
    // The borrow is first: the move is refused, not the borrow.
    let r = err_src(&src("b: Res, a: Res"));
    assert!(
        r.contains("cannot move `r` here: it is already borrowed by this call"),
        "{r}"
    );
    assert!(!r.contains("4:69: error: use of moved value"), "{r}");
}

#[test]
fn a_closure_that_takes_its_variable_over_does_not_borrow_it() {
    let p = ok_src(
        "const fs: (() => number)[] = [];
         function keep(f: () => number): void { fs.push(f); }
         function main() { const xs = [1, 2]; keep(() => xs.length); }",
    );
    // The program's closure comes after std's.
    let captures = p.defs.iter().flat_map(|d| match d {
        Def::Fn(f) => f.captures.as_slice(),
        _ => &[],
    });
    let last = captures.last().map(|c| (c.mode, c.share));
    assert_eq!(last, Some((PassMode::Owned, false)));
}

//! Cursor `let`s (`LocalDef::cursor`, hir_encodings.md "Loops"): a `let` that walks a structure
//! the params keep alive holds no count; anything that might release what it points to, or a
//! value from elsewhere, keeps it counted.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Callee, ExprKind as E, Intrinsic, Program, UseMode};

const CLASS: &str = "class T { d: i64 = 0; up: T | null = null; kids: T[] = []; }\n";

/// Is local `name` of function `f` a cursor?
fn cursor(p: &Program, f: &str, name: &str) -> bool {
    let f = common::hir_walk::func(p, f);
    f.body
        .locals
        .iter()
        .find(|l| l.name == name)
        .unwrap_or_else(|| panic!("no local {name}"))
        .cursor
}

#[test]
fn a_walk_from_a_param_is_a_cursor() {
    let p = ok_src(&format!(
        "{CLASS}
         function walk(leaf: T): i64 {{ let s: i64 = 0; let cur: T | null = leaf;
           while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s; }}
         async function walkAsync(head: T | null): Promise<i64> {{ let s: i64 = 0; let p = head;
           while (p !== null) {{ s += p.d; p = p.up; }} return s; }}
         function deepest(t: T): T {{ let cur = t; while (cur.kids.length > 0) {{ cur = cur.kids[0]; }} return cur; }}
         function marks(leaf: T) {{ let cur: T | null = leaf; while (cur !== null) {{ cur.d = 1; cur = cur.up; }} }}
         function main() {{}}"
    ));
    assert!(cursor(&p, "walk", "cur"));
    assert!(cursor(&p, "walkAsync", "p"));
    assert!(cursor(&p, "deepest", "cur"));
    assert!(
        cursor(&p, "marks", "cur"),
        "a field of a plain value written"
    );
    // Returned, a cursor is shared: the caller owns what it gets.
    let f = common::hir_walk::func(&p, "deepest");
    let returned_share = common::hir_walk::exprs(f).into_iter().any(|e| {
        matches!(&e.kind, E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if matches!(args[0].kind, E::Local(_, UseMode::Borrow)))
    });
    assert!(returned_share, "`return cur` shares it");
}

#[test]
fn what_may_release_the_walked_objects_keeps_the_count() {
    let p = ok_src(&format!(
        "{CLASS}
         function f(x: T) {{}}
         function unlinks(leaf: T) {{ let cur: T | null = leaf; while (cur !== null) {{ cur.up = null; cur = leaf.up; }} }}
         function pops(t: T) {{ let cur = t; while (cur.kids.length > 0) {{ cur = cur.kids[0]; t.kids.pop(); }} }}
         function calls(leaf: T) {{ let cur: T | null = leaf; while (cur !== null) {{ f(cur); cur = cur.up; }} }}
         function reassigned(leaf: T) {{ let cur: T | null = leaf; leaf = new T(); while (cur !== null) {{ cur = cur.up; }} }}
         function fresh(leaf: T) {{ let cur: T | null = new T(); while (cur !== null) {{ cur = cur.up; }} }}
         function moved(leaf: T, keep: T[]) {{ let cur: T | null = leaf; keep.push(leaf); while (cur !== null) {{ cur = cur.up; }} }}
         function captured(leaf: T) {{ let cur: T | null = leaf; const g = () => cur; while (cur !== null) {{ cur = cur.up; }} }}
         function main() {{}}"
    ));
    for f in [
        "unlinks",
        "pops",
        "calls",
        "reassigned",
        "fresh",
        "moved",
        "captured",
    ] {
        assert!(!cursor(&p, f, "cur"), "{f}");
    }
}

/// A by-reference `const` of an element (`const cur = queue[head]`) needs no share when the
/// rest of its block can't release it; a field replaced through another reference, or a call,
/// may.
#[test]
fn a_const_bound_to_an_element_is_a_cursor_while_nothing_can_release_it() {
    let p = ok_src(&format!(
        "{CLASS}
         function f() {{}}
         function bfs(t: T): i64 {{ const queue: T[] = [t]; let head = 0; let s: i64 = 0;
           while (head < queue.length) {{ const cur = queue[head]; head++;
             for (const k of cur.kids) {{ s += k.d; queue.push(k); }} }} return s; }}
         function relinks(t: T, o: T): i64 {{ const cur = t.kids[0]; o.up = null; return cur.d; }}
         function calls(t: T): i64 {{ const cur = t.kids[0]; f(); return cur.d; }}
         function main() {{}}"
    ));
    assert!(cursor(&p, "bfs", "cur"));
    assert!(!cursor(&p, "relinks", "cur"));
    assert!(!cursor(&p, "calls", "cur"));
}

/// Dropping a value whose class has a `[Symbol.dispose]()` runs code of the program, which may
/// unlink what a cursor points to: a local of such a type assigned, bound or moved keeps every
/// variable counted, and an owned param of such a type is never borrowed by a cursor (it would
/// be disposed at the frame's end instead of at its last reference).
#[test]
fn a_drop_that_may_dispose_keeps_the_count() {
    let p = ok_src(&format!(
        "{CLASS}
         class D {{ t: T; constructor(t: T) {{ this.t = t; }} [Symbol.dispose](): void {{ this.t.up = null; }} }}
         function drops(t: T, d: D): i64 {{ let q: D | null = d; let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ q = null; s += cur.d; cur = cur.up; }} return s; }}
         function plain(t: T, d: D): i64 {{ let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s + d.t.d; }}
         function main() {{}}"
    ));
    assert!(!cursor(&p, "drops", "q"));
    assert!(!cursor(&p, "drops", "cur"));
    assert!(cursor(&p, "plain", "cur"));
}

/// A param whose only move starts a cursor (`let cur = leaf`) stays borrowed, so a call neither
/// shares the argument nor releases it; one whose type may run a `[Symbol.dispose]()` keeps its
/// move (borrowed, the caller would dispose it later), and so does one moved elsewhere too.
#[test]
fn a_param_only_moved_into_a_cursor_stays_borrowed() {
    use velt_sema::hir::PassMode;
    let p = ok_src(&format!(
        "{CLASS}
         class D {{ t: T | null = null; [Symbol.dispose](): void {{ this.t = null; }} }}
         class W {{ d: i64 = 0; up: W | null = null; res: D | null = null; }}
         function walk(leaf: T): i64 {{ let s: i64 = 0; let cur: T | null = leaf;
           while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s; }}
         function walkDisposable(leaf: W): i64 {{ let s: i64 = 0; let cur: W | null = leaf;
           while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s; }}
         function keeps(leaf: T, out: T[]): i64 {{ let cur: T | null = leaf; out.push(leaf);
           let s: i64 = 0; while (cur !== null) {{ s += cur.d; cur = cur.up; }} return s; }}
         function main() {{}}"
    ));
    let mode = |f: &str| common::hir_walk::func(&p, f).params[0].mode;
    assert_eq!(mode("walk"), PassMode::Borrow);
    assert!(cursor(&p, "walk", "cur"));
    assert_eq!(mode("walkDisposable"), PassMode::Owned);
    assert_eq!(mode("keeps"), PassMode::Owned);
}

/// The `[Symbol.dispose]()` may be a subclass's or a base's of the variable's class: a variable of
/// either type keeps the count, one of a class beside them doesn't.
#[test]
fn a_subclass_or_a_base_that_disposes_keeps_the_count() {
    let p = ok_src(&format!(
        "{CLASS}
         class Plain {{ n: i64 = 0; }}
         class Sub extends Plain {{ [Symbol.dispose](): void {{ this.n = 1; }} }}
         class Lower extends Sub {{ m: i64 = 0; }}
         class Root {{ n: i64 = 0; }}
         class Leaf extends Root {{ m: i64 = 0; }}
         class Holder {{ p: Plain | null = null; }}
         function base(t: T, d: Plain): i64 {{ let q: Plain | null = d; let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ q = null; s += cur.d; cur = cur.up; }} return s; }}
         function lower(t: T, d: Lower): i64 {{ let q: Lower | null = d; let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ q = null; s += cur.d; cur = cur.up; }} return s; }}
         function held(t: T, d: Holder): i64 {{ let q: Holder | null = d; let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ q = null; s += cur.d; cur = cur.up; }} return s; }}
         function beside(t: T, d: Leaf): i64 {{ let q: Leaf | null = d; let cur: T | null = t;
           let s: i64 = 0; while (cur !== null) {{ q = null; s += cur.d; cur = cur.up; }} return s; }}
         function main() {{ console.log(new Lower().m, new Leaf().m, new Holder().p); }}"
    ));
    assert!(!cursor(&p, "base", "cur"), "a subclass disposes");
    assert!(!cursor(&p, "lower", "cur"), "a base disposes");
    assert!(!cursor(&p, "held", "cur"), "a field's subclass disposes");
    assert!(cursor(&p, "beside", "cur"));
}

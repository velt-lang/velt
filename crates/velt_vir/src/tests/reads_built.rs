//! In which `RwLock` reads no object joins a tracked set, as they build tracked objects around what
//! the lock holds (lower/boxing/reads_built.rs); every one still runs beside others.

use super::counted_seed::{lower, reads, writes};

/// A lock whose value holds counted `Item`s, and the class of a cycle that may hold one.
pub(super) const HEAD: &str = "class Item { n: number; constructor(n: number) { this.n = n; } }
class Ring { next: Ring | null = null; item: Item; constructor(item: Item) { this.item = item; } }
class Own { next: Own | null = null; n: number; constructor(n: number) { this.n = n; } }
function hold(item: Item): number { const r = new Ring(item); r.next = r; return r.item.n; }
function own(n: number): number { const r = new Own(n); r.next = r; return r.n; }
function* held(item: Item): Generator<number> { const a = [item, item]; yield a.length + hold(item); }
function keep<T>(v: T): number { const r = new Any<T>(v); r.next = r; return 1; }
class Any<T> { next: Any<T> | null = null; v: T; constructor(v: T) { this.v = v; } }
function each(a: Item[], f: (x: Item) => number): number {
  let s = 0;
  for (const x of a) s += f(x);
  return s;
}
class Around { item: Item; constructor(item: Item) { this.item = item; } }
class Reader {
  item: Item;
  constructor(item: Item) { this.item = item; }
  [Symbol.dispose](): void { hold(this.item); }
}
";

/// A program that reads such a lock with `read`, and runs `outside` beside it.
pub(super) fn program(read: &str, outside: &str) -> String {
    format!(
        "{HEAD}function main() {{
  const it = new Item(1);
  const same = it;
  console.log(same.n);
  {outside}
  const lk = new RwLock<Item[]>([new Item(1), new Item(2)]);
  console.log(lk.read((d) => {{ const x = d[0]!; const y = x; {read} }}));
}}
"
    )
}

/// Is the program's `read` between std's `cycleLocked` and `cycleUnlocked`?
fn builds(read: &str, outside: &str) -> bool {
    let (v, _, _) = lower(&program(read, outside), None);
    assert!(reads(&v) && !writes(&v), "it runs beside others: {read}");
    v.contains("cycleLocked") || v.contains("velt_hook_cycle_locked")
}

#[test]
fn nothing_joins_in_a_read_that_builds_a_cycle_around_what_the_lock_holds() {
    for read in [
        "return hold(y);",
        "const r = new Ring(y); r.next = r; return r.item.n;",
        "return each(d, (v) => hold(v));",
        "let s = 0; for (const n of held(y)) s += n; return s;",
        "return keep(y);",
        "using r = new Reader(y); return r.item.n;",
    ] {
        assert!(builds(read, ""), "{read}");
    }
}

#[test]
fn any_other_read_is_left_alone() {
    for (read, outside) in [
        ("return y.n;", ""),
        // Such a cycle is made, not in the read.
        ("return y.n;", "console.log(hold(it));"),
        ("return each(d, (v) => v.n);", "console.log(hold(it));"),
        ("return own(y.n);", "console.log(hold(it));"),
        // What the read makes can hold nothing of the lock's.
        ("return own(y.n);", ""),
        ("return keep(y.n);", "console.log(keep(it));"),
        // It may hold one, and is on no cycle.
        (
            "const r = new Around(y); return r.item.n;",
            "console.log(own(1));",
        ),
    ] {
        assert!(!builds(read, outside), "{read} {outside}");
    }
}

/// A generator that only code outside every read runs, in a loop, doesn't ask for the mode.
#[test]
fn only_a_generator_that_a_read_may_run_asks_for_the_mode() {
    let asks = |read: &str, outside: &str| {
        let (v, _, _) = lower(&program(read, outside), None);
        let body: Vec<&str> = (v.lines())
            .skip_while(|l| !(l.starts_with("fn#") && l.contains("held$poll(")))
            .take_while(|l| *l != "}")
            .collect();
        assert!(!body.is_empty(), "the generator's body");
        let body = body.join("\n");
        body.contains("lkMode") || body.contains("velt_hook_lk_mode")
    };
    let outside = "for (const n of held(it)) console.log(n);";
    assert!(!asks("return y.n;", outside));
    let inside = "let s = 0; for (const n of held(y)) s += n; return s;";
    assert!(asks(inside, ""));
    assert!(asks(inside, outside));
    let object = "const g = held(it); console.log(g.next().value ?? 0);";
    assert!(asks("return y.n;", object));
}

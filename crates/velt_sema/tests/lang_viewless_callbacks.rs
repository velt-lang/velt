//! Which `with`, `read` and `write` callbacks are known to convert no `any` to a record
//! (locked_plain.rs, `Program::viewless_callbacks`): only those skip the wait for the module lock in a
//! program that makes record views. A form that isn't on the list, whatever it does, is one that waits.

mod common;

use common::programs::load_src;
use velt_sema::hir::Def;

const PRELUDE: &str = "type R = Record<string, number>;
class Box { n: number = 0; s: string = 'a'; ok: boolean = false; f: any = null; r: R = {}; next: Box | null = null; }
function decl(): number { return 1; }
function setup(x: any): R { const r: R = x; return r; }
";

/// Is the one callback in `body`, which has a `Mutex` `m` of a `Box`, an `RwLock` `rw` of one, an `any` `x`
/// and a function `h`, known to convert nothing? `with`: more of the program.
fn viewless(with: &str, body: &str) -> bool {
    let loaded = load_src(&format!(
        "{PRELUDE}{with}
         function f(m: shared<Mutex<Box>>, rw: shared<RwLock<Box>>, x: any, h: () => number): void {{ {body} }}
         function main() {{
           setup(decl);
           f(shared(new Mutex(new Box())), shared(new RwLock(new Box())), decl, () => 1);
         }}"
    ));
    // (One the check refuses, as it may use module state under the lock, isn't known either.)
    let (p, diags) = loaded.check();
    let Some(p) = p else {
        let refused = loaded.render(&diags);
        assert!(refused.contains("may use module state"), "{refused}");
        return false;
    };
    let callbacks: Vec<u32> = (p.defs.iter().enumerate())
        .filter(|(_, d)| matches!(d, Def::Fn(c) if c.name.starts_with("f::{closure")))
        .map(|(i, _)| i as u32)
        .collect();
    assert_eq!(callbacks.len(), 1, "{body}");
    p.viewless_callbacks
        .contains(&velt_sema::hir::DefId(callbacks[0]))
}

#[test]
fn a_callback_that_reads_counts_and_compares_is_known() {
    for body in [
        "m.with((b) => { b.n += 1; });",
        "m.with((b) => { b.n += x.k as number; });",
        "m.with((b) => { b.n += b.f.k as number; });",
        "m.with((b) => { const o = b.f; const k = o.k as number; if (k > 3 && b.ok) { b.n = k * 2; } else { b.s = 'c'; } });",
        "rw.write((b) => { b.n += x.k as number; });",
        "rw.read((b) => b.n + (x.k as number));",
        "m.with((b) => (x.name as string) === b.s);",
        "m.with((b) => { for (let i = 0; i < 3; i++) { b.n += i; } });",
        "m.with((b) => { b.n += x.a.b as number; });",
        // (Read where it lies: the checker makes no record of it.)
        "m.with((b) => { b.n += (x as R)['k']; });",
    ] {
        assert!(viewless("", body), "{body}");
    }
}

#[test]
fn a_function_on_the_list_may_be_called() {
    let with = "function twice(k: number): number { return k * 2; }
        function read(o: any): number { return twice(o.k as number); }
        function down(k: number): number { return k <= 0 ? 0 : down(k - 1); }";
    assert!(viewless(
        with,
        "m.with((b) => { b.n += read(x) + down(3); });"
    ));
}

/// A conversion hidden where nobody looks: each form makes the callback wait.
#[test]
fn a_callback_that_converts_somewhere_waits() {
    let mut missed = vec![];
    for (with, body) in [
        ("", "m.with((b) => { const r: R = x; b.n += r['k'] ?? 0; });"),
        ("", "m.with((b) => { b.r = x; });"),
        ("", "m.with((b) => { const o: { r: R } = x; b.n += 1; });"),
        ("", "m.with((b) => { const o: R | string = x; b.n += typeof o === 'string' ? 1 : 2; });"),
        // In a function it calls, and in one that calls.
        ("function rec(o: any): number { const r: R = o; return r['k'] ?? 0; }", "m.with((b) => { b.n += rec(x); });"),
        ("function rec(o: any): number { const r: R = o; return r['k'] ?? 0; } function via(o: any): number { return rec(o); }", "m.with((b) => { b.n += via(x); });"),
        ("function to<T>(o: any): T { return o as T; }", "m.with((b) => { b.n += to<{ k: number }>(x).k; });"),
        ("function dflt(o: any, k: number = Object.keys(o as R).length): number { return k; }", "m.with((b) => { b.n += dflt(x); });"),
        // In an accessor, read at its type and through an `any`.
        ("class G { constructor(public o: any) {} get k(): number { const r: R = this.o; return r['k'] ?? 0; } }", "const g = new G(x); m.with((b) => { b.n += g.k; });"),
        ("class G { constructor(public o: any) {} get k(): number { const r: R = this.o; return r['k'] ?? 0; } }", "const g: any = new G(x); m.with((b) => { b.n += g.k as number; });"),
        ("const lit: any = { get k(): number { return Object.keys(decl as any as R).length; } };", "const g: any = lit; m.with((b) => { b.n += g.k as number; });"),
        // Where a value is written as text or made a number.
        ("class V { constructor(public o: any) {} valueOf(): number { const r: R = this.o; return r['k'] ?? 0; } }", "const v: any = new V(x); m.with((b) => { b.n += Number(v); });"),
        ("class V { constructor(public o: any) {} toString(): string { const r: R = this.o; return `${r['k']}`; } }", "const v = new V(x); m.with((b) => { b.s = `${v}`; });"),
        ("class V { constructor(public o: any) {} toString(): string { const r: R = this.o; return `${r['k']}`; } }", "const v: any = new V(x); m.with((b) => { b.s = `a ${v}`; });"),
        ("", "m.with((b) => { b.s = JSON.stringify(x); });"),
        // A spread, a pattern, a list, a loop over one.
        ("", "m.with((b) => { const o = { ...(x as R) }; b.n += Object.keys(o).length; });"),
        ("", "m.with((b) => { const { a } = x as { a: R }; b.n += Object.keys(a).length; });"),
        ("", "m.with((b) => { const l = x as R[]; b.n += Object.keys(l[0]).length; });"),
        ("", "m.with((b) => { for (const r of x as R[]) { b.n += Object.keys(r).length; } });"),
        // Code that isn't known, and a value let go whose dispose may run.
        ("", "m.with((b) => { b.n += h(); });"),
        ("", "m.with((b) => { b.n += x() as number; });"),
        ("", "m.with((b) => { b.f = null; });"),
        ("", "m.with((b) => { b.next = null; });"),
        ("interface I { k(): number } class J implements I { k(): number { return Object.keys(decl as any as R).length; } } const i: I = new J();", "const j: I = new J(); m.with((b) => { b.n += j.k(); });"),
        ("", "m.with((b) => { try { b.n += 1; } catch { b.n += Object.keys(x as R).length; } });"),
        // A static field is module state, also through an `any`.
        ("class Keeps { static kept: any = null; }", "const k: any = Keeps; m.with((b) => { b.n += k.kept as number; });"),
    ] {
        if viewless(with, body) {
            missed.push(format!("{with}\n{body}"));
        }
    }
    assert!(missed.is_empty(), "known, but not on the list: {missed:#?}");
}

/// What the whole program has: with one of these a read of a member of an `any` may run or convert.
#[test]
fn a_program_with_proxies_or_records_of_records_has_none() {
    let read = "m.with((b) => { b.n += x.k as number; });";
    for with in [
        "const p: any = new Proxy({ k: 1 }, {}); function use(): void { console.log(p.k); }",
        "function deep(o: any): number { const r: Record<string, R> = o; return Object.keys(r).length; }",
        "function deep(o: any): number { const r: Record<string, { in: R }> = o; return Object.keys(r).length; }",
    ] {
        assert!(!viewless(with, read), "{with}");
    }
    assert!(viewless("", read));
}

/// Two lists, two questions: in a program that writes through an `any` a declared function may have
/// properties, which a read of a member reaches under the module lock. There the older list
/// (`Program::lock_free_callbacks`) decides, whatever this one says: a callback that converts nothing but reads
/// an `any` is on this one alone, and waits.
#[test]
fn a_callback_that_reads_a_property_of_a_function_is_on_this_list_alone() {
    let loaded = load_src(
        "class Box { n: number = 0; }
         function decl(): number { return 1; }
         function f(m: shared<Mutex<Box>>, x: any): void {
           m.with((b) => { b.n += x.k as number; });
           m.with((b) => { b.n += 1; });
         }
         function main() {
           const d: any = decl;
           d.k = 2;
           const r: Record<string, number> = d;
           console.log(Object.keys(r).length);
           f(shared(new Mutex(new Box())), d);
         }",
    );
    let (p, diags) = loaded.check();
    let p = p.unwrap_or_else(|| panic!("{}", loaded.render(&diags)));
    let lists: Vec<(bool, bool)> = (p.defs.iter().enumerate())
        .filter(|(_, d)| matches!(d, Def::Fn(c) if c.name.starts_with("f::{closure")))
        .map(|(i, _)| velt_sema::hir::DefId(i as u32))
        .map(|d| {
            (
                p.viewless_callbacks.contains(&d),
                p.lock_free_callbacks.contains(&d),
            )
        })
        .collect();
    assert_eq!(lists, [(true, false), (true, true)]);
}

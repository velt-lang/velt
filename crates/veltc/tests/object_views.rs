//! Views of objects (#4709, velt_sema `view_refusal.rs`): the casts the program writes make them,
//! and the places that are given an `any` without one (#5908). A program that does what a view can't take makes none and is the program it is
//! without them, down to its VIR.

mod no_window;
mod test_dir;

use std::collections::BTreeSet;

/// Conversions to one type, which all make views: a cast of the object, of an array and of a record
/// with it, an assignment (#5908), and an argument of a function called through `any` (#7010).
const CONVERSIONS: &str = "interface Helper { isServer: boolean; ctx?: { url: string } }
interface P { h: Helper }
const make = () => ({ h: { isServer: true, ctx: { url: \"/\" } }, z: 1 });
const o = make();
const u: unknown = o;
const c = u as P;
c.h.isServer = false;
console.log(\"cast\", o.h.isServer);
function set(name: string, q: ReturnType<typeof make>, p: P): void {
  p.h.isServer = false;
  console.log(name, q.h.isServer);
}
const a = make();
const list: unknown = [a];
set(\"element\", a, (list as P[])[0]);
const b = make();
const record: unknown = { b };
set(\"value\", b, (record as Record<string, P>)[\"b\"]);
const d = make();
const f: any = (p: P) => set(\"parameter\", d, p);
f(d);
const e = make();
const any: any = e;
const p: P = any;
set(\"assigned\", e, p);
";

/// What the program `src` prints, with or without views.
fn output_of(src: &str, views: bool) -> String {
    let dir = test_dir::TestDir::new();
    // A cached build would be the other run's: each has a source of its own.
    std::fs::write(dir.path().join("main.velt"), format!("{src}// {views}\n")).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"]).current_dir(dir.path());
    match views {
        true => cmd.env_remove("VELT_NO_OBJECT_VIEWS"),
        false => cmd.env("VELT_NO_OBJECT_VIEWS", "1"),
    };
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

#[test]
fn conversions_make_views() {
    let (with, without) = (output_of(CONVERSIONS, true), output_of(CONVERSIONS, false));
    let printed = |copied: bool| {
        format!(
            "cast {copied}\nelement {copied}\nvalue {copied}\nparameter {copied}\nassigned {copied}\n"
        )
    };
    assert_eq!(with, printed(false));
    assert_eq!(without, printed(true));
}

/// The VIR of the golden `lang/<name>`, with or without views.
fn vir_of(name: &str, views: bool) -> String {
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang")
        .join(format!("{name}.velt"));
    vir_of_source(name, &std::fs::read_to_string(golden).unwrap(), views)
}

/// The VIR of the program `src` (`name` in messages), with or without views.
fn vir_of_source(name: &str, src: &str, views: bool) -> String {
    match views {
        true => vir_with(name, src, &[]),
        false => vir_with(name, src, &[("VELT_NO_OBJECT_VIEWS", "1")]),
    }
}

/// The VIR of the program `src` (`name` in messages), with the environment variables `set`.
fn vir_with(name: &str, src: &str, set: &[(&str, &str)]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path());
    for var in [
        "VELT_NO_OBJECT_VIEWS",
        "VELT_VIEWS_ROUND",
        "VELT_FILLS_ROUND",
    ] {
        cmd.env_remove(var);
    }
    // Whole, but where a variable below says otherwise.
    if (set.iter()).any(|v| matches!(v.0, "VELT_VIEWS_ROUND" | "VELT_FILLS_ROUND")) {
        cmd.env("VELT_UNITS", "off");
    }
    cmd.envs(set.iter().copied());
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Views found once the bodies are checked (velt_sema `view_refusal/early.rs`) make the program that
/// a round of its own for them makes, whole and by units, where std's bodies come from its unit as
/// they were checked. In the last one a body asked whether its object may gain keys.
#[test]
fn views_known_early_make_the_same_program() {
    for name in [
        "any_view_forms",
        "any_write_generic_opt",
        "views_table",
        "object_view_adds_field_class_proxy",
        "object_view_accessor_throws_late",
        "object_view_adds_field_proxy",
    ] {
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/golden/lang")
            .join(format!("{name}.velt"));
        let src = std::fs::read_to_string(golden).unwrap();
        // By units only the last one: std's unit is made anew each time.
        let last = name == "object_view_adds_field_proxy";
        let by_units = last.then_some(Some(("VELT_UNITS", "2")));
        for units in [None].into_iter().chain(by_units) {
            let vir = |round: &str| {
                let set: Vec<_> = (units.into_iter())
                    .chain([("VELT_VIEWS_ROUND", round)])
                    .collect();
                vir_with(name, &src, &set)
            };
            let round = vir("1");
            assert!(
                vir("0") == round,
                "{name}, {units:?}: another program with views known early"
            );
            // The classes a view adds a field to are left to the end of the round.
            if name == "object_view_adds_field_class_proxy" {
                assert!(vir("2") == round, "{name}: another program with them");
            }
        }
    }
}

/// Conversions known to stop before std is walked (velt_sema `view_refusal/early_fills.rs`) make the
/// program that a round of its own for them makes, whole and by units: there the member slots std's
/// own bodies ask for are not the program's.
#[test]
fn stopped_fills_known_early_make_the_same_program() {
    let src = include_str!("../../../tests/golden/lang/any_fill_stops_alone.velt");
    for units in [None, Some(("VELT_UNITS", "2"))] {
        let vir = |round: &str| {
            let set: Vec<_> = (units.into_iter())
                .chain([("VELT_FILLS_ROUND", round)])
                .collect();
            vir_with("any_fill_stops_alone", src, &set)
        };
        assert!(
            vir("0") == vir("1"),
            "{units:?}: another program with stopped fills known early"
        );
    }
}

#[test]
fn a_refused_program_is_the_program_without_views() {
    for name in [
        "object_view_refused_absent_delete",
        "object_view_refused_any",
        "object_view_refused_any_delete",
        "object_view_refused_any_held",
        "object_view_refused_class_delete",
        "object_view_refused_delete",
        "object_view_refused_fn",
        "object_view_refused_getter",
        "object_view_refused_key",
        "object_view_refused_param",
        "object_view_refused_readonly",
        "object_view_refused_record",
        "object_view_refused_record_delete",
        "object_view_refused_wider",
    ] {
        let (with, without) = (vir_of(name, true), vir_of(name, false));
        assert!(with == without, "{name} differs from itself without views");
        assert!(!with.contains("proxyView"), "{name} makes views");
    }
}

/// Conversions to the type `R` of values an array, a record, a call through `any` and a promise hold,
/// beside a view, which the program only reads.
const ONLY_READ: &str = "interface Helper { isServer: boolean; ctx?: { url: string } }
interface P { h: Helper }
interface R { x?: number; q: number }
async function main(): Promise<void> {
  const o = { h: { isServer: true, ctx: { url: \"/\" } }, pz: 1 };
  const u: unknown = o;
  const c = u as P;
  c.h.isServer = false;
  console.log(o.h.isServer);
  const hs: unknown = [o.h];
  (hs as Helper[])[0].isServer = true;
  console.log(o.h.isServer);
  const l: unknown = [{ x: 1, q: 2 }];
  console.log((l as R[])[0].x);
  const byKey: unknown = { a: { x: 1, q: 2 } };
  console.log((byKey as Record<string, R>)[\"a\"].x);
  const f: any = (a: R) => console.log(a.x);
  f({ x: 1, q: 2 });
  const p: any = Promise.resolve({ x: 1, q: 2 });
  const a: R = await p;
  console.log(a.x);
}
main();
";

/// The functions called by the glue converting an `any` to the type `R` of a program that makes a view
/// elsewhere and only reads its `R`s are those without views; the glue of the view's own
/// type calls one more. The quick tests of the source's type may differ: beside a view more types
/// are held as `any` (`"x" in e`), and an object of one keeps its other keys (#5360). So may
/// its key order: std's code for views lists an object's keys, and an object of `R` keeps the order
/// of the source's then (velt_vir `key_order_word.rs`), read from the list of them. And std's code for
/// views may throw at a read of a member, so each such read has a way out for that.
///
/// Where the program writes to an `R` that came out of an array or a record, each is the object there
/// (#7852): the same glue makes views (`object_view_sites`, whose writes were lost in a copy before).
#[test]
fn other_conversions_are_those_of_a_program_without_views() {
    let ordered = |f: &str| {
        f.contains("arrayViewSync")
            || f.starts_with("_Gdrop_12string_5b_5d")
            || f.starts_with("_Guncaught_")
            || f.ends_with("strEquals")
    };
    let glue = |vir: &str, of: fn(&str) -> bool| -> Vec<BTreeSet<String>> {
        vir.split("\nfn#")
            .filter(|f| {
                let head = f.lines().next().unwrap_or("");
                head.contains("_Ganyunbox_") && of(head)
            })
            .map(|f| {
                (f.lines().filter(|l| l.contains("call fn#")))
                    .filter_map(|l| l.split("call fn#").nth(1)?.split([' ', '(']).nth(1))
                    .filter(|f| !ordered(f))
                    .map(str::to_owned)
                    .collect()
            })
            .collect()
    };
    let (with, without) = (
        vir_of_source("only read", ONLY_READ, true),
        vir_of_source("only read", ONLY_READ, false),
    );
    assert!(with.contains("proxyView") && !without.contains("proxyView"));
    let other = |head: &str| head.contains("x_3f") && !head.contains("isServer");
    let calls = glue(&with, other);
    assert!(calls.iter().any(|c| !c.is_empty()), "no conversion to `R`");
    assert_eq!(
        calls,
        glue(&without, other),
        "a conversion to `R` differs beside a view"
    );
    let viewed = |head: &str| head.contains("isServer");
    assert_ne!(glue(&with, viewed), glue(&without, viewed));
    let written = |views: bool| glue(&vir_of("object_view_sites", views), other);
    assert_ne!(
        written(true),
        written(false),
        "a copy of an `R` that is written to"
    );
}

/// Plain objects written as text beside a view (#4795): only a view goes through `any`, after a
/// test of a bit, so a function writing objects of a type no view is made at writes them as a
/// program without views does.
const PLAIN_TEXT: &str = "class A {
  y = 1;
  toString(): string {
    return \"a\" + this.y;
  }
}
const v = new A() as unknown as { y: number };
console.log(`${v}`, v + \"\");
function show(p: { x: number }): string {
  return `${p}` + String(p) + (p + \"\");
}
console.log(show({ x: 1 }));
";

#[test]
fn plain_objects_beside_a_view_are_written_without_any() {
    let with = vir_of_source("plain text", PLAIN_TEXT, true);
    assert!(with.contains("proxyView"), "the program makes no view");
    // `fn#<n> <linkage> <name>(...` heads; calls name the number.
    let funcs: Vec<&str> = with.split("\nfn#").skip(1).collect();
    let name_of = |n: &str| -> String {
        let head = funcs.iter().map(|f| f.lines().next().unwrap_or(""));
        let found = head.into_iter().find(|h| h.split(' ').next() == Some(n));
        found.unwrap_or("").to_string()
    };
    let body = funcs
        .iter()
        .find(|f| f.lines().next().is_some_and(|h| h.contains("4show")))
        .expect("no `show` in the VIR");
    let called: Vec<String> = body
        .split("fn#")
        .skip(1)
        .map(|c| {
            c.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .map(|n| name_of(&n))
        .collect();
    for hook in ["anyString", "anyConcatText"] {
        let through = called.iter().any(|c| c.contains(hook));
        assert!(!through, "`show` writes through `{hook}`: {called:?}");
    }
    assert!(
        called.iter().any(|c| c.contains("strPushText")),
        "{called:?}"
    );
}

/// Reads the elements of cast arrays, also through fields and callbacks, and writes other objects
/// of their type: a parameter's, those a class, an object, an array and a `Map` hold beside them,
/// a callback's, and those of helpers and of a generic class used for both.
const READS: &str = r#"interface User { name: string; age: number }
class Store {
  list: User[] = [];
  users: User[] = [];
  me: User = { name: "me", age: 0 };
  bump(): void {
    for (const u of this.list) u.age += 1;
    this.me.age += 1;
  }
  load(from: any): void {
    this.users = from.rows as User[];
  }
}
const rows: { name: string; age: number; id: number }[] = [{ name: "a", age: 41, id: 1 }];
const db: any = { rows };
function birthday(u: User): void {
  u.age++;
}
function older(us: User[]): number {
  let n = 0;
  for (const u of us) if (u.age > 40) n += u.name.length;
  return n;
}
const me: User = { name: "me", age: 1 };
me.age = 2;
birthday(me);
const store = new Store();
store.list.push(me);
store.bump();
rows[0].age = 42;
store.load(db);
const state = { users: db.rows as User[], me };
state.me.age = 7;
const mine: User[] = [{ name: "m", age: 1 }];
mine[0].age = 5;
mine.push({ name: "n", age: 2 });
mine.forEach((m) => {
  m.age++;
});
const byName = new Map<string, User>();
byName.set("a", mine[0]);
byName.get("a")!.age = 9;
const total = (us: User[]) => us.map((u) => u.age).reduce((a, b) => a + b, 0);
console.log(total(store.users) + total(state.users) + total(mine));
function each<T>(xs: T[], f: (x: T) => void): void {
  for (const x of xs) f(x);
}
function first<T>(xs: T[]): T {
  return xs[0];
}
class Repo<T> {
  private items: T[] = [];
  load(xs: T[]): void {
    this.items = xs;
  }
  each(f: (x: T) => void): void {
    this.items.forEach((x) => f(x));
  }
  get(i: number): T {
    return this.items[i];
  }
}
let sum = 0;
each(db.rows as User[], (u) => {
  sum += u.age;
});
each(mine, (m) => {
  m.age++;
});
first(mine).age = first(db.rows as User[]).age;
const people = new Repo<User>();
people.load(db.rows as User[]);
people.each((u) => {
  sum += u.age;
});
const drafts = new Repo<User>();
drafts.load(mine);
drafts.get(0).age = 3;
console.log(sum);
console.log(older(db.rows as User[]), (db.rows as User[])[0].age, me.age);
"#;

/// A view of an element is slower to read than a copy, so a program that writes none makes none
/// (#5879), and one that writes one does.
#[test]
fn elements_are_views_only_where_a_write_may_reach_one() {
    let (with, without) = (
        vir_of_source("reads", READS, true),
        vir_of_source("reads", READS, false),
    );
    assert!(
        with == without,
        "the reads differ from themselves without views"
    );
    let writes = format!("{READS}birthday((db.rows as User[])[0]);\n");
    let with = vir_of_source("writes", &writes, true);
    assert!(
        with.contains("proxyView"),
        "a write of an element needs a view"
    );
}

/// Reads of a record cast to an object type, kept in a variable.
const RECORD_READS: &str = "type Flags = { p: number; s?: number };
function scale(flags: Record<string, string | number>): number {
  const f = flags as unknown as Flags;
  return f.p * (f.s ?? 1);
}
console.log(scale({ p: 3, s: 2 }), scale({ p: 4 }));
";

/// A record cast to an object type is a view of the record only where the program could tell it
/// from a copy (#6114): by a write, or by looking at the whole object.
#[test]
fn a_record_cast_is_a_view_only_where_a_copy_shows() {
    let with = vir_of_source("record_reads", RECORD_READS, true);
    let without = vir_of_source("record_reads", RECORD_READS, false);
    assert!(with == without, "a program that only reads has a view");
    // What was written to the record before the cast, a copy has too.
    let filled = format!("{RECORD_READS}{FILLED}");
    let with = vir_of_source("record_filled", &filled, true);
    let without = vir_of_source("record_filled", &filled, false);
    assert!(
        with == without,
        "a record filled before its cast has a view"
    );
    for told in [
        "const o = r as unknown as Flags;\no.p = 2;\n",
        "const o = r as unknown as Flags;\nr.p = 2;\nconsole.log(o.p);\n",
        "const o = r as unknown as Flags;\nconsole.log(o);\n",
        "const o = r as unknown as Flags;\nconsole.log(o === (r as unknown as Flags));\n",
    ] {
        let src =
            format!("{RECORD_READS}const r: Record<string, string | number> = {{ p: 1 }};\n{told}");
        let vir = vir_of_source("record_told", &src, true);
        assert!(vir.contains("proxyView"), "no view: {told}");
    }
}

/// Records filled before they are cast: in the program's own statements, in a function called more
/// than once and in one that returns it, beside writes, through `any` and to another record, that
/// reach none of them.
const FILLED: &str = "const full: Record<string, number> = {};
for (const k of [\"p\", \"s\"]) full[k] = k.length;
const f = full as unknown as Flags;
function make(n: number): number {
  const r: Record<string, number> = {};
  r[\"p\"] = n;
  const o = r as unknown as Flags;
  return o.p;
}
const other: any = { q: 1 };
other.q = 2;
function made(): Record<string, number> {
  const r: Record<string, number> = {};
  r[\"p\"] = 3;
  return r;
}
const m = made() as unknown as Flags;
const counts: Record<string, number> = {};
function count(k: string): void {
  counts[k] = 1;
}
const lit: Record<string, number> = { p: 4 };
const l = lit as unknown as Flags;
count(\"a\");
console.log(f.p, make(1), make(2), other.q, m.p, l.p);
";

/// An object that got a field through one cast is copied by a later one, whose fields are only read.
const GOT_A_FIELD: &str = "type Opt = { q: number; p?: number };
type Req = { p: number; s?: number };
function sum(n: number): number {
  const o: any = { q: n };
  (o as Opt).p = n + 1;
  const m = o as Req;
  LATER
  return m.p + (m.s ?? 0);
}
console.log(sum(1), sum(2));
";

/// A later cast of an object that got its field elsewhere is a view only where the program may tell it from a
/// copy: by a write after it to either that the other shows (#7757).
#[test]
fn a_later_cast_is_a_view_only_where_a_write_may_follow() {
    // What the collector visits of a `Req`: the object a view looks through to, and nothing of a copy.
    let visited = "_Gtrace_57_7b_20p_3a_20f64_3b_20s_3f";
    for (later, view) in [
        ("", false),
        ("m.p = 9;", false),
        ("(o as Opt).p = 9;", true),
        ("m.p = 9; n = (o as Opt).p ?? 0;", true),
    ] {
        let vir = vir_of_source("later", &GOT_A_FIELD.replace("LATER", later), true);
        assert_eq!(vir.contains(visited), view, "written later: `{later}`");
    }
}

/// Uses of a view and of dynamic values beside it: its fields, its keys, `in`, `delete` and JSON.
const ALONE: &str = "interface A { p: number; q?: string; r: number }
interface B { p: number; q?: string }
const a: A = { p: 1, q: \"q\", r: 2 };
const b = a as unknown as B;
b.p = 5;
console.log(a.p, b.q, Object.keys(b).join(), \"q\" in b, Object.hasOwn(b, \"p\"), JSON.stringify(b));
delete b.q;
const u: any = a;
delete u.q;
console.log(a.q, (b as unknown) === a);
";

/// A view has no traps, so a program without `new Proxy` compiles none of what runs them: the
/// traps' checks, `Reflect` and the array methods that run through a proxy, which more than
/// doubled the code of a small program with one view.
#[test]
fn a_view_alone_compiles_no_trap() {
    let traps = [
        "P4langP5proxyP5trapsN12proxyOwnKeys",
        "P4langP5proxyP5trapsN18proxyOwnDescriptor",
        "P4langP5proxyP7reflectN7Reflect",
        "P4langP5proxyP5arrayN",
    ];
    let vir = vir_of_source("alone", ALONE, true);
    let view = "P4langP5proxyP4viewN7viewSet";
    assert!(vir.contains(view), "no view is written: {view}");
    for t in traps {
        assert!(!vir.contains(t), "{t} in a program that makes no proxy");
    }
    // The same names in a program that makes one: the test looks for the right ones.
    let proxied =
        format!("{ALONE}const p = new Proxy(a, {{}});\nconsole.log(p.p, Object.keys(p));\n");
    let vir = vir_of_source("proxied", &proxied, true);
    for t in traps {
        assert!(vir.contains(t), "{t} not in a program that makes a proxy");
    }
}

/// A cast of an object made as the very type, with an array of `f32`s, is that object: no array of the
/// program may be a view for it, which each read of one would ask (velt_sema
/// `view_refusal/early_fills`). One of a literal's `number`s is.
#[test]
fn a_cast_to_an_objects_own_type_makes_no_view_of_its_arrays() {
    let program = |made: &str| {
        format!(
            "interface Held {{ places: f32[]; name: string }}
{made}
const held = parsed as Held;
held.name = \"near\";
console.log(held.places.length, held.name);
"
        )
    };
    let own = "const own: Held = { places: [1.5], name: \"far\" };\nconst parsed: any = own;";
    let other = "const parsed: any = { places: [1.5], name: \"far\" };";
    let views = |made: &str| vir_of_source(made, &program(made), true).contains("arrayView");
    assert!(!views(own) && views(other));
}

/// What the programs of [`DELETED_THEN_SEEN`] begin with.
const DELETES: &str = "interface Q {
  h: { on: boolean; at?: { url: string } };
  x?: number;
}
type O = { h: { on: boolean; at: { url: string } }; x: number };
const made = (): O => ({ h: { on: true, at: { url: \"/\" } }, x: 1 });
class Inner { on = true; }
class Other { on = true; off(): void { this.on = false; } }
interface Whole { h: Inner; x?: number }
interface Part { h: { on: boolean }; x?: number }
const kept: O[] = [];
function keep(o: O): void {
  kept.push(o);
}
function shown(o: O): string {
  return JSON.stringify(o);
}
";

/// A field that an object always has, deleted through a cast, or an inner object written to, and then a
/// look at the object: its name, what JavaScript says, and the code.
const DELETED_THEN_SEEN: &[(&str, &str, &str)] = &[
    (
        "another name",
        "undefined true",
        "const o = made(); const other = o; const c = o as unknown as Q; delete c.x; return `${other.x} ${o.h.on}`;",
    ),
    (
        "the same name",
        "undefined true",
        "const o = made(); const c = o as unknown as Q; delete c.x; return `${o.x} ${o.h.on}`;",
    ),
    (
        "given before",
        "undefined true",
        "const o = made(); keep(o); const c = o as unknown as Q; delete c.x; return `${kept[0]!.x} ${o.h.on}`;",
    ),
    (
        "a closure",
        "undefined true",
        "const o = made(); const read = () => `${o.x} ${o.h.on}`; const c = o as unknown as Q; delete c.x; return read();",
    ),
    (
        "as text",
        "{\"h\":{\"on\":true,\"at\":{\"url\":\"/\"}}} /",
        "const o = made(); const c = o as unknown as Q; delete c.x; return `${JSON.stringify(o)} ${o.h.at.url}`;",
    ),
    (
        "as text, elsewhere",
        "{\"h\":{\"on\":true,\"at\":{\"url\":\"/\"}}} /",
        "const o = made(); const c = o as unknown as Q; delete c.x; return `${shown(o)} ${o.h.at.url}`;",
    ),
    (
        "its keys",
        "h true",
        "const o = made(); const c = o as unknown as Q; delete c.x; return `${Object.keys(o).join()} ${o.h.on}`;",
    ),
    (
        "a parameter",
        "undefined true",
        "const o = made(); const off = (p: unknown) => { const c = p as Q; delete c.x; }; off(o); return `${o.x} ${o.h.on}`;",
    ),
    (
        "an inner object",
        "false false",
        "const o = made(); const c = o as unknown as Q; c.h.on = false; return `${o.h.on} ${c.h.on}`;",
    ),
    (
        "an inner object by another name",
        "false true",
        "const o = made(); const h = o.h; const c = o as unknown as Q; c.h.on = false; return `${h.on} ${o.h.at.url === \"/\"}`;",
    ),
    (
        "an inner object replaced",
        "false false",
        "const o = made(); const c = o as unknown as Q; c.h = { on: false }; return `${o.h.on} ${c.h.on}`;",
    ),
    (
        "only the cast",
        "undefined true",
        "const o = made(); const c = o as unknown as Q; delete c.x; return `${c.x} ${o.h.on}`;",
    ),
    (
        "an instance within, beside another class",
        "false false false",
        "const o = { h: new Inner(), x: 1 }; const c = o as unknown as Whole; \
         const other = new Other(); other.off(); c.h.on = false; delete c.x; \
         return `${o.h.on} ${c.h.on} ${other.on}`;",
    ),
    (
        "an instance within, written to by its own name",
        "false false",
        "const o = { h: new Inner(), x: 1 }; const c = o as unknown as Part; delete c.x; \
         o.h.on = false; return `${c.h.on} ${o.h.on}`;",
    ),
    (
        "an instance within, seen as an object",
        "false false",
        "const o = { h: new Inner(), x: 1 }; const c = o as unknown as Part; c.h.on = false; \
         delete c.x; return `${o.h.on} ${c.h.on}`;",
    ),
];

/// Such a cast is a copy only where no later look tells: else it is the object, which either says what
/// JavaScript says or ends the program, as it can't lose the field. Never another answer.
#[test]
fn a_look_after_a_delete_through_a_cast_says_what_javascript_says_or_stops() {
    let run = |body: &str| {
        let dir = test_dir::TestDir::new();
        let src = format!("{DELETES}function run(): string {{ {body} }}\nconsole.log(run());\n");
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["run", "main.velt"]).current_dir(dir.path());
        let out = cmd.output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().replace("\r\n", "\n");
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    };
    for (name, right, body) in DELETED_THEN_SEEN {
        let (ran, out, err) = run(body);
        let stopped = !ran && out.is_empty() && err.contains("TypeError: ");
        assert!(stopped || ran && out == *right, "{name}: {out:?} {err}");
        // Nothing else has these.
        let must = matches!(
            *name,
            "only the cast" | "an inner object" | "an instance within, beside another class"
        );
        assert!(!must || ran, "{name} stopped: {err}");
    }
}

/// A program whose write reads an object as a part (`raw.rows[0]`) that the program could tell a copy
/// of, so that it stops there.
const UNKEPT: &str = r#"interface Name { text: string }
interface Row { name: Name; note: string | null }
interface Table { rows: Row[]; label: string }
class Holder { table: Table | undefined = undefined; }
const raw: any = JSON.parse('{"rows":[],"label":"l"}');
const table = raw as Table;
const own: any = [{ name: { text: "own" }, note: null }];
console.log((own as Row[])[0].name.text, table.rows.length);
raw.rows = [{ name: { text: "a" }, note: null }];
console.log(table.rows.length);
const h = new Holder();
const o: any = h;
try {
  o.table = { rows: raw.rows, label: "x" };
  console.log((table.rows[0].name as unknown) === raw.rows[0].name);
} catch (e) {
  console.log(String(e));
}
"#;

/// That a write stops at such a part is a reason for a glue of its own beside the cast's
/// (`Glue::AnyUnboxTryWritten`). Not in a program that makes proxies, where nothing stops at one: each
/// made twice was 118 pairs in a page of components.
#[test]
fn a_part_that_is_not_copied_is_no_reason_for_a_second_glue_beside_proxies() {
    let glues = |src: &str| {
        let vir = vir_with("unkept_part", src, &[]);
        ["trywritten", "trylazy"].map(|kind| {
            let glue = format!("_Ganyunbox{kind}_");
            let of_rows =
                |l: &&str| l.starts_with("fn#") && l.contains(&glue) && l.contains("rows");
            vir.lines().filter(of_rows).count()
        })
    };
    assert_eq!(glues(UNKEPT), [1, 1], "the write stops at the part");
    let proxied = format!("{UNKEPT}console.log(new Proxy({{ a: 1 }}, {{}}).a);\n");
    assert_eq!(glues(&proxied), [0, 1]);
}

/// Object types that all name each other, as those of a database's tables do: what a write looks at in
/// an object of one is a function per type. Laid out in place it was code for each way through the types,
/// 1.3 million lines for six of them, and no end of it for seven.
#[test]
fn what_a_write_looks_at_grows_with_the_types_not_with_the_ways_through_them() {
    let program = |n: usize| {
        let mut src = String::new();
        for i in 0..n {
            src += &format!("type E{i} = {{ id: i32; name: string");
            let others = (0..n).filter(|&j| j != i);
            others.for_each(|j| src += &format!("; e{j}: E{j} | null"));
            src += " };\n";
        }
        src += "class H { row: E0 | null = null }\nconst h = new H();\nconst w: any = h;\n";
        for i in 0..n {
            src += &format!("const o{i}: any = {{ id: {i}, name: \"n\"");
            for j in (0..n).filter(|&j| j != i) {
                let held = if j < i {
                    format!("o{j}")
                } else {
                    "null".to_string()
                };
                src += &format!(", e{j}: {held}");
            }
            src += " };\n";
        }
        src += "w.row = o0;\nconst c = o0 as E0;\nc.id = 5;\nconsole.log(h.row!.id, c.name);\n";
        src
    };
    let mut lines = vec![];
    for n in [4, 6, 8] {
        let vir = vir_with("ring", &program(n), &[]);
        let looks = |l: &&str| l.starts_with("fn#") && l.contains("_Ganywrittenin_");
        assert_eq!(vir.lines().filter(looks).count(), n, "of {n} types");
        lines.push(vir.lines().count());
        // (Before a program of more types, which has no end where this one is too long.)
        assert!(lines[lines.len() - 1] < 2 * lines[0], "{lines:?}");
    }
    let (first, second) = (lines[1] - lines[0], lines[2] - lines[1]);
    assert!(second < 2 * first, "two types more: {lines:?}");
}

/// A write in a function that is passed to one with a `catch`, of a list: its view looks through each
/// object as it is made. The look that a write starts with leaves those to it: where each of them started
/// one of its own, of 100 objects, the write of a long list took 300 times as long.
#[test]
fn a_view_that_looks_through_its_object_leaves_what_it_looks_at_to_it() {
    const LIST: &str = "type List = { v: i32; next: List | null };
class H { list: List | null = null }
const h = new H();
const w: any = h;
function attempt(f: () => void): void {
  try { f(); } catch (e) { console.log((e as Error).message); }
}
function listOf(n: number, last: number): any {
  let l: any = { v: last, next: null };
  for (let i = 1; i < n; i++) l = { v: i, next: l };
  return l;
}
const l = listOf(3, 5);
attempt(() => { w.list = l; });
console.log(h.list!.next!.v);
";
    let vir = vir_with("list", LIST, &[]);
    let (mut of, mut walks, mut asks) = (String::new(), 0, vec![]);
    for line in vir.lines() {
        if line.starts_with("fn#") {
            of = line.to_string();
            walks += usize::from(of.contains("_Ganywalk"));
        } else if of.contains("_Ganywalk") && line.contains("_Ganywritten") {
            asks.push(line);
        }
    }
    assert!(walks > 0, "no view looks through its object:\n{vir}");
    assert!(asks.is_empty(), "{asks:?}");
}

//! What can throw after an edit (velt_vir `can_throw/renamed.rs`): the answers there were go on for bodies that
//! come to have more or less that throws, whose closures are others with each check. A debug compiler solves the
//! program all the same and compares, and `Differential` compares each version with a cold build.

use super::{Differential, Reload};

/// A list of functions of one type that are called where nobody sees which, as an app's handlers are.
const APP: &str = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
  fire(): void { for (const f of this.subs.slice()) f(); }
}
function boom(n: number): void { if (n > 3) throw new Error(\"boom\"); }
function bang(n: number): void { if (n > 4) throw new Error(\"bang\"); }
function calm(n: number): number { return n * 2; }
function build(bus: Bus): number {
  let n = 0;
  bus.add(() => { boom(n); /*1*/ });
  bus.add(() => { n += calm(n); /*2*/ });
  const own = (k: number): number => { /*3*/ return k + 1; };
  /*4*/
  return own(n);
}
function main() {
  const bus = new Bus();
  bus.add(() => boom(1));
  console.log(build(bus));
  try { bus.fire(); } catch (e) { console.log(String(e)); }
}
main();
";

/// How often what can throw is solved for `text`.
fn solves(d: &mut Differential, text: &str) -> usize {
    let count = |d: &Differential| d.lowering.as_ref().map_or(0, |l| l.throws_solved());
    let before = count(d);
    let out = d.reload(&[("main.velt", text)]);
    assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
    assert_eq!(d.whole, None, "lowered whole: {text}");
    count(d) - before
}

#[test]
fn a_closure_that_comes_to_call_more_or_less_leaves_what_can_throw() {
    let mut d = Differential::start(&[("main.velt", APP)]).expect("the program builds");
    for (at, line) in [
        // One that throws calls another that does, and one of another variable.
        ("/*1*/", "bang(n);"),
        ("/*1*/", "if (n > 1) { n = calm(n); }"),
        // One that throws nothing calls another that doesn't.
        ("/*3*/", "k += calm(k);"),
        (
            "/*3*/",
            "const near = (a: number): number => calm(a); k = near(k);",
        ),
        // Another closure of a type whose values throw already.
        ("/*4*/", "bus.add(() => { bang(n); });"),
        ("/*4*/", "bus.add(() => { n += 1; });"),
    ] {
        let with = APP.replace(at, line);
        assert_eq!(solves(&mut d, &with), 0, "{line} put in");
        assert_eq!(solves(&mut d, APP), 0, "{line} taken out");
    }
}

/// With a proxy in the program its handler may have any function value of a trap's type, one that throws nothing
/// too: std's code that runs traps may throw then.
#[test]
fn a_function_that_may_be_a_trap_is_found() {
    let handlers = [
        "{}",
        "{ get(t: any, k: string | symbol): any { return 5; } }",
        "{ has(t: any, k: string | symbol): boolean { boom(9); return true; } }",
    ];
    let trap = "const g = (t: any, k: string | symbol, r: any): any => 7; n += [g].length;";
    let other = "const g = (t: number): number => 7; n += [g].length;";
    std::thread::scope(|s| {
        for handler in handlers {
            s.spawn(move || {
                let app = APP.replace(
                    "function main() {",
                    &format!("const px = new Proxy({{ a: 1 }}, {handler});\nfunction read(): number {{ return px.a; }}\nfunction main() {{\n  console.log(read());"),
                );
                let mut d = Differential::start(&[("main.velt", &app)]).expect("the program builds");
                for line in [trap, other] {
                    for text in [&app.replace("/*4*/", line), &app] {
                        // (Whatever it is found by: each version is compared.)
                        let out = d.reload(&[("main.velt", text)]);
                        assert!(!matches!(out, Reload::Refused(ref w) if w.contains("ICE")), "{out:?}");
                    }
                }
            });
        }
    });
}

/// Two that throw because of each other: once the reason is gone, neither does.
#[test]
fn a_closure_whose_last_reason_goes_throws_no_more() {
    let round = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
  fire(): void { for (const f of this.subs.slice()) f(); }
}
function boom(n: number): void { if (n > 3) throw new Error(\"boom\"); }
function main() {
  const bus = new Bus();
  let n = 0;
  bus.add(() => { n += 1; if (n < 3) bus.fire(); boom(n); });
  bus.fire();
  console.log(n);
}
main();
";
    let mut d = Differential::start(&[("main.velt", round)]).expect("the program builds");
    for text in [&round.replace(" boom(n);", ""), round] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert!(d.whole.is_some(), "whether `fire` throws is another");
    }
}

/// `more` put in and taken out: whether what can throw is solved then, or the program lowered
/// whole. What it changes is what other functions are compiled for.
fn is_found(program: &str, more: &str) {
    let mut d = Differential::start(&[("main.velt", program)]).expect("the program builds");
    let count = |d: &Differential| d.lowering.as_ref().map_or(0, |l| l.throws_solved());
    for text in [&program.replace("/*1*/", more), program] {
        let before = count(&d);
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
        assert!(d.whole.is_some() || count(&d) > before, "kept: {text}");
    }
}

/// A closure that throws, of a type whose values threw nothing: who calls such a value throws now.
#[test]
fn a_first_closure_of_its_type_that_throws_is_found() {
    let program = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
  fire(): void { for (const f of this.subs.slice()) f(); }
}
class Texts {
  all: ((s: string) => string)[] = [];
  add(f: (s: string) => string): void { this.all.push(f); }
  run(s: string): string { let out = s; for (const f of this.all.slice()) out = f(out); return out; }
}
function boom(n: number): void { if (n > 3) throw new Error(\"boom\"); }
function build(bus: Bus, texts: Texts): void {
  let n = 0;
  bus.add(() => { boom(n); });
  texts.add((s) => `${s}${n}`);
  /*1*/
}
function main() {
  const bus = new Bus();
  const texts = new Texts();
  build(bus, texts);
  try { bus.fire(); } catch (e) { console.log(String(e)); }
  console.log(texts.run(\"a\"));
}
main();
";
    is_found(program, "texts.add((s) => { boom(n); return s; });");
}

/// A call that makes a promise of another type one that may reject: who waits for one of that type looks for it.
#[test]
fn a_promise_of_another_type_that_may_reject_is_found() {
    let program = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
  fire(): void { for (const f of this.subs.slice()) f(); }
}
class Box { constructor(public n: number) {} }
function boom(n: number): void { if (n > 3) throw new Error(\"boom\"); }
async function pass<T>(x: T, n: number): Promise<T> { boom(n); return x; }
async function calm(n: number): Promise<Box> { return new Box(n); }
function build(bus: Bus, held: Promise<Box>[]): void {
  let n = 0;
  bus.add(() => { boom(n); });
  held.push(calm(n));
  /*1*/
}
async function main() {
  const bus = new Bus();
  const held: Promise<Box>[] = [calm(1)];
  build(bus, held);
  try { bus.fire(); } catch (e) { console.log(String(e)); }
  console.log(await pass(1, 2));
  for (const p of held) { console.log((await p).n); }
}
main();
";
    is_found(program, "held.push(pass(new Box(2), n));");
}

/// Random lines come to and go from the four places, several in one save: each version is what a cold build
/// makes. Of those whose edited functions alone are lowered again most are told without solving.
#[test]
fn random_edits_of_closures_find_what_solving_finds() {
    let lines = [
        "",
        "boom(n);",
        "bang(n);",
        "n = calm(n);",
        "bus.add(() => { boom(n); });",
        "bus.add(() => { n += 1; });",
        "bus.fire();",
        "const late = () => { bang(n); }; bus.add(late); late();",
        "const near = (a: number): number => a + n; n = near(n);",
        "const near = (a: number): number => { boom(a); return calm(a); }; n = near(n);",
        "try { boom(n); } catch { n = 1; }",
        "bus.add(() => { bus.add(() => { bus.fire(); }); });",
    ];
    let mut state = 11u64;
    let mut random = move |below: usize| {
        state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (state >> 33) as usize % below
    };
    // (One closure that is always in a cycle: whether any is has nothing to do with what throws.)
    let app = APP.replace(
        "bus.add(() => boom(1));",
        "bus.add(() => { boom(1); if (bus.subs.length > 99) bus.fire(); });",
    );
    let mut d = Differential::start(&[("main.velt", &app)]).expect("the program builds");
    let mut at = [0usize; 4];
    let (mut told, mut solved, mut whole, mut refused) = (0, 0, 0, 0);
    for _ in 0..40 {
        for _ in 0..=random(2) {
            at[random(4)] = random(lines.len());
        }
        let text = (at.iter().zip(1..)).fold(app.clone(), |text, (&l, i)| {
            text.replace(&format!("/*{i}*/"), lines[l])
        });
        let count = |d: &Differential| d.lowering.as_ref().map_or(0, |l| l.throws_solved());
        let before = count(&d);
        if let Reload::Refused(_) = d.reload(&[("main.velt", &text)]) {
            // (Of another reason than what throws: the next one starts from a cold build.)
            refused += 1;
            continue;
        }
        match d.whole {
            Some(_) => whole += 1,
            None if count(&d) == before => told += 1,
            None => solved += 1,
        }
    }
    assert!(
        told > 8 && solved < told,
        "{told} told, {solved} solved, {whole} lowered whole, {refused} built cold"
    );
}

/// An edit that makes a type more, and leaves what can throw as it was: the answers there are cover it too. (A
/// generator that somebody throws into and that comes to throw itself.)
#[test]
fn a_type_more_leaves_what_can_throw() {
    let program = |more: &str| {
        format!(
            "type Held = {{ g: Generator<string> }};
const held: Held[] = [];
function* part(from: number): Generator<string> {{
  let len = 0;
  try {{
    for (let i = from; ; i++) {{ yield \"part \" + i; {more} }}
  }} catch (e) {{}}
}}
function turn(): string[] {{
  const out: string[] = [];
  for (const h of held) {{ out.push(h.g.next().value as string); }}
  const h = held[0];
  out.push(\"thrown into \" + h.g.throw(new Error(\"E\")).value + \" \" + h.g.next().done);
  return out;
}}
function main() {{ held.push({{ g: part(0) }}); console.log(turn().join()); }}
"
        )
    };
    let mut d = Differential::start(&[("main.velt", &program(""))]).expect("the program builds");
    for most in [9, 8] {
        let more = format!("if (len > {most}) throw new RangeError(\"big\");");
        let out = d.reload(&[("main.velt", &program(&more))]);
        assert!(matches!(out, Reload::Warm), "{more}: {out:?}");
    }
}

/// A function that throws, put in and taken out again: it is no answer's any more.
#[test]
fn a_function_that_throws_and_is_gone_throws_no_more() {
    let both = "type Held = { n: number };
function hold(h: Held): string { return JSON.stringify(h); }
function e(): string { const u: any = { w: 7, n: 7 }; return hold(u as Held); }
function c(): string { const u: any = { w: 7, n: 7 }; return hold(u as Held); }
export function shown(): string { return `${e()}${c()}`; }
function main() { console.log(shown()); }
";
    let (c, _) = both.split_once("export").expect("`shown`");
    let c = &c[c.find("function c").expect("`c`")..];
    let one = both.replace(c, "").replace("${c()}", "");
    let mut d = Differential::start(&[("main.velt", &one)]).expect("the program builds");
    for text in [both, &one, both, &one] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
    }
}

/// What a function used as a value throws is asked through code of std that no program compiles yet (what `Error`'s
/// constructor does with a cause), and has it checked. Whether it was says nothing of the constructor, until a save is
/// the first to read a cause.
#[test]
fn code_of_std_that_never_runs_says_nothing_of_its_callers() {
    let program = |more: &str| {
        format!(
            "function fails(n: number): number {{
  if (n > 90) throw new Error(\"many\", {{ cause: {{ n }} }});
  return n;
}}
function main() {{
  try {{ fails(99); }} catch (e) {{ console.log(e.message); {more} }}
}}
"
        )
    };
    let (name, cause) = ("console.log(fails.name);", "console.log(e.cause);");
    let both = &format!("{name} {cause}");
    for start in ["", name] {
        let mut d = Differential::start(&[("main.velt", &program(start))]).expect("it builds");
        for more in [name, both, name, "", cause, both, ""] {
            let out = d.reload(&[("main.velt", &program(more))]);
            assert!(matches!(out, Reload::Warm), "{start} {more}: {out:?}");
        }
    }
}

//! Edits that stay within their functions (velt_sema `kept_within`): no pass goes over the whole program for
//! them. `Differential` compares each version with a cold build.

use super::differential::{Differential, Reload};

/// `src` with each of `edits` made on top of the one before, reloaded: why the passes were asked for each, `None`
/// where they weren't.
fn asked(src: &str, edits: &[(&str, &str)]) -> Vec<Option<&'static str>> {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    let mut out = vec![];
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let reloaded = d.reload(&[("main.velt", &now)]);
        assert!(matches!(reloaded, Reload::Warm), "{to}: {reloaded:?}");
        assert_eq!(d.literals, before, "{to} is more than values");
        let kept = d.kept.as_ref().expect("a kept check");
        let why = kept.not_within_its_functions();
        println!("{to}: {why:?}");
        out.push(why);
    }
    out
}

const PAGE: &str = "class Signal<T> {
  private heard: (() => void)[] = [];
  constructor(private current: T) {}
  get value(): T { return this.current; }
  set value(next: T) { this.current = next; for (const h of this.heard) h(); }
  hear(h: () => void): void { this.heard.push(h); }
}
type Row = { id: number; name: string };
class Part { constructor(readonly text: string, readonly press: (() => void) | null, readonly rows: Row[]) {} }
function button(text: string, press: () => void): Part { return new Part(text, press, []); }
function list(rows: Row[]): Part { return new Part(\"list\", null, rows); }
function late(n: number): number { if (n > 900) throw new Error(\"late\"); return n + 1; }
function page(start: number, name: string): () => Part[] {
  const count = new Signal<number>(start);
  const shown = new Signal<string>(name);
  const rows: Row[] = [{ id: 1, name: \"one\" }];
  const press = () => {
    count.value += 1;
    shown.value = `${name} ${count.value} ${start}`;
  };
  count.hear(() => { rows.push({ id: count.value, name: shown.value }); });
  return () => [button(`press ${count.value}`, press), list(rows)];
}
function main() {
  const p = page(3, \"page\");
  for (let i = 0; i < 3; i++) {
    const [b, l] = p();
    if (b.press !== null) b.press();
    console.log(b.text, l.rows.length, l.rows[l.rows.length - 1].name, late(i));
  }
}
main();
";

#[test]
fn what_a_handler_computes_otherwise_stays_within_it() {
    let edits = [
        ("count.value += 1;", "count.value = count.value * 2;"),
        ("count.value * 2;", "count.value * 2 + start;"),
        (
            "count.value = count.value * 2 + start;",
            "const by = count.value > 4 ? 1 : start; count.value = count.value + by;",
        ),
        (
            "count.value + by;",
            "count.value + by; if (by > 1) count.value += by;",
        ),
        (
            "`${name} ${count.value} ${start}`",
            "`${count.value}: ${name}, ${start * 2}`",
        ),
        (
            "`press ${count.value}`",
            "count.value > 5 ? \"many\" : `press ${count.value}`",
        ),
    ];
    assert_eq!(asked(PAGE, &edits), vec![None; edits.len()]);
}

/// What another part of the program could see of the edit, or an order that matters: each goes over the whole program, or
/// is refused there.
/// The check makes a wrapper around `save` for the type of `press`, tries the literal once more and makes another:
/// the first stays behind, in no body (`left_behind`).
#[test]
fn a_wrapper_no_body_makes_is_its_functions() {
    let src = "class Signal {
  constructor(private current: number) {}
  get value(): number { return this.current; }
  set value(next: number) { this.current = next; }
}
type Ev = { x: number };
type Props = { press?: ((e: Ev) => void) | null; text: string };
function button(p: Props): Props { return p; }
function many<T>(all: T[], f: (t: T) => Props): Props[] { return all.map(f); }
function page(start: number): () => Props[] {
  const n = new Signal(start);
  const save = () => { n.value += 1; };
  return () => [button({ press: save, text: `save ${n.value}` }), ...many([1, 2], (i) => button({ press: save, text: `${i}` }))];
}
function main() {
  const p = page(3);
  for (const b of p()) { const f = b.press; if (f) f({ x: 1 }); }
  console.log(p().map((b) => b.text).join());
}
main();
";
    let edits = [
        ("n.value += 1;", "n.value = n.value * 2;"),
        (
            "n.value = n.value * 2;",
            "const by = n.value > 4 ? 1 : 2; n.value = n.value + by;",
        ),
    ];
    for why in asked(src, &edits) {
        assert_eq!(why, None);
    }
}

/// A write of a field that a proxy's trap may refuse throws what no clause has to name, and its place is kept: another
/// in every version of the code.
#[test]
fn a_write_a_proxy_may_refuse_stays_within_its_function() {
    let src = "type Row = { id: number; name: string };
function guarded(row: Row): Row {
  return new Proxy<Row>(row, {
    set(t, k, v, r) { if (k === \"id\" && v === 7) throw new TypeError(\"no seven\"); return Reflect.set(t, k, v, r); },
  });
}
function page(row: Row): () => void {
  return () => { row.id += 1; row.name = `row ${row.id}`; };
}
function main() {
  const row = guarded({ id: 3, name: \"three\" });
  const press = page(row);
  for (let i = 0; i < 6; i++) { try { press(); } catch (e) { console.log(String(e)); } }
  console.log(row.id, row.name);
}
main();
";
    let edits = [
        ("row.id += 1;", "row.id = row.id * 2;"),
        (
            "row.id = row.id * 2;",
            "const by = row.id > 9 ? 1 : 2; row.id += by;",
        ),
        ("row.id += by;", "row.id += by; row.id += 0;"),
    ];
    // (The first has one write of another kind.)
    assert_eq!(asked(src, &edits)[1..], [None, None]);
}

/// A function that is a value for the first time, or no longer, where the body keeps nothing of it but a text.
#[test]
fn a_function_that_is_a_value_is_something_new() {
    let src =
        "function fails(n: number): number { if (n > 90) throw new Error(\"many\"); return n; }
function main() { let t = \"fails\"; console.log(fails(3), t); }
main();
";
    let named = src.replace("let t = \"fails\";", "let t = fails.name;");
    for (from, to) in [(src, &*named), (&*named, src)] {
        let mut d = Differential::start(&[("main.velt", from)]).expect("the program builds");
        let reloaded = d.reload(&[("main.velt", to)]);
        assert!(matches!(reloaded, Reload::Warm), "{reloaded:?}");
        assert_eq!(d.within, 0, "{to}");
    }
}

#[test]
fn what_says_something_new_is_asked_of_the_whole_program() {
    for (from, to) in [
        // A variable a closure didn't see before, and one it sees no longer.
        (
            "count.value += 1;",
            "count.value += 1; if (rows.length > 5) count.value = 0;",
        ),
        ("${count.value} ${start}`;", "${count.value}`;"),
        // A call that may throw where none could, and one of another function of the program.
        ("count.value += 1;", "count.value += late(1);"),
        // An object made, one given to another place, and a write of a field that wasn't written here.
        (
            "count.value += 1;",
            "count.value += 1; shown.hear(() => {});",
        ),
        (
            "return new Part(\"list\", null, rows);",
            "return new Part(\"list\", null, rows.slice(1));",
        ),
        (
            "this.current = next; for",
            "this.current = next; this.heard = []; for",
        ),
        // What the program says for the first time.
        (
            "return n + 1; }\nfunction page",
            "return Math.hypot(n, 1); }\nfunction page",
        ),
    ] {
        let why = asked(PAGE, &[(from, to)]);
        assert!(why[0].is_some(), "{to}");
    }
}

/// Lines come and go at random in the places of a page's functions, a method, a constructor, a getter and a `catch`:
/// each version is what a cold build makes, and many of them stay within their functions.
#[test]
fn random_lines_give_the_cold_program() {
    random_lines(false, 40);
}

/// Likewise, each on top of the one before, where the kept check is made again after every save that said something
/// new (`Differential::renew`).
#[test]
fn random_lines_after_a_check_made_again_give_the_cold_program() {
    random_lines(true, 30);
}

fn random_lines(renews: bool, edits: usize) {
    let lines = [
        "",
        "n += 1;",
        "n = n * 2 - k;",
        "const by = n > 3 ? k : 1; n += by;",
        "s.value += n;",
        "s.value = k;",
        "if (s.value > n) { n = s.value; } else { s.value = n; }",
        "for (let i = 0; i < 3; i++) { if (i === k) continue; n += i; }",
        "while (n > 40) n -= 7;",
        "t = `${n} of ${k}`;",
        "t = t + \"x\";",
        "if (t.length > 30) t = \"short again\";",
        "console.log(t, n);",
        "rows.push({ id: n, name: t });",
        "n += rows.length;",
        "n += rows[0].id;",
        "const last = rows[rows.length - 1]; n += last.id;",
        "t = rows[0].name;",
        "n = add(n, k);",
        "s.hear(() => { s.value; });",
        "{ const n = k + 1; t = `${n}`; }",
        "try { n = late(n); } catch { n = 0; }",
        "n = Math.floor(n / 3);",
        "switch (n) { case 1: n = 5; break; default: n += 1; }",
    ];
    let src = "class Signal<T> {
  private heard: (() => void)[] = [];
  runs = 0;
  constructor(private current: T) {}
  get value(): T { return this.current; }
  set value(next: T) { this.current = next; this.runs += 1; }
  hear(h: () => void): void { this.heard.push(h); }
}
type Row = { id: number; name: string };
function add(a: number, b: number): number { return a + b; }
function late(n: number): number { if (n > 90) throw new Error(\"late\"); return n + 1; }
function use(n: number, t: string, s: Signal<number>, rows: Row[]): void { console.log(n, t, s.value, s.runs, rows.length); }
class Page {
  n = 0;
  constructor(readonly s: Signal<number>, k: number) { let n = k; let t = \"made\"; const rows: Row[] = [{ id: 7, name: \"a\" }]; /*0*/ this.n = n; use(n, t, s, rows); }
  go(k: number): number { const s = this.s; let n = this.n; let t = \"go\"; const rows: Row[] = [{ id: 1, name: \"b\" }]; /*1*/ use(n, t, s, rows); return n; }
}
function part(k: number): () => void {
  const s = new Signal<number>(k);
  let timer: Timer | null = null;
  const rows: Row[] = [{ id: k, name: \"first\" }];
  let t = \"part\";
  const press = () => { let n = k; /*2*/ use(n, t, s, rows); timer = setTimeout(() => { let n = 1; /*5*/ use(n, t, s, rows); }, 1); };
  s.hear(press);
  return () => { let n = 2; press(); try { /*3*/ n = late(n * 50); } catch (e) { /*4*/ t = \"caught\"; } use(n, t, s, rows); };
}
function main() {
  const p = new Page(new Signal<number>(4), 2);
  const f = part(3);
  for (let i = 0; i < 2; i++) { f(); console.log(p.go(i)); }
}
main();
";
    let mut state = 23u64;
    let mut random = move |below: usize| {
        state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (state >> 33) as usize % below
    };
    // Each place has two lines, so that one may come where the other says the same already.
    // (The first place is in a constructor, which is always asked of the whole program.)
    let mut begun = [[4usize, 9], [2, 14], [5, 11], [12, 1], [13, 18], [4, 1]];
    let text = |at: &[[usize; 2]; 6]| {
        (at.iter().enumerate()).fold(src.to_string(), |text, (i, [a, b])| {
            text.replace(&format!("/*{i}*/"), &format!("{} {}", lines[*a], lines[*b]))
        })
    };
    let mut d = Differential::start(&[("main.velt", &text(&begun))]).expect("the program builds");
    let edits_asked = (std::env::var("VELT_WITHIN_EDITS").ok()).and_then(|n| n.parse().ok());
    let edits = edits_asked.unwrap_or(edits);
    let (mut refused, mut within, mut values) = (0, 0usize, 0usize);
    for _ in 0..edits {
        // Each from the version the check is kept of: an edit that says something new stays one.
        let mut at = begun;
        for _ in 0..=random(2) {
            // Most of them such as handlers and helpers are edited with.
            let line = match random(4) {
                0 => random(lines.len()),
                _ => [1, 2, 4, 5, 6, 7, 8, 12, 15, 18, 22, 23][random(12)],
            };
            at[1 + random(5)][random(2)] = line;
        }
        if let Reload::Refused(why) = d.reload(&[("main.velt", &text(&at))]) {
            println!("refused: {why}: {at:?}");
            refused += 1;
            let begun = [("main.velt", &*text(&begun))];
            values += d.literals;
            d = Differential::start(&begun).expect("the program builds");
            continue;
        }
        let why = d.kept.as_ref().and_then(|k| k.not_within_its_functions());
        println!("{at:?}: {why:?}");
        within += usize::from(why.is_none());
        if renews {
            begun = at;
            if why.is_some() {
                let renewed = d.renew(&Default::default());
                assert_eq!(renewed, Some(Ok(())), "{at:?}");
            }
        }
    }
    within -= values;
    values += d.literals;
    println!("{within} within, {values} values, {refused} refused of {edits}");
    assert!(within > edits / 10, "{within} of {edits}");
}

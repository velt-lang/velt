//! Closures of one function are told by where they stand among its others (velt_sema `kept_numbers.rs`): with the
//! first taken out, the next has its place, and so its number. What lowering keeps of a closure by its number (what
//! one owns, for the glue that gives it up and for the collector, velt_vir `glue/trace_env.rs`) is then of another
//! one. `Differential` compares each version with a cold build, its glue too. What is left of one that is
//! gone does nothing: a field its body read was taken for one that a call of any function value may write.

use super::differential::{Differential, Reload};

/// `make` with `closures` in its body. A node may hold a function that holds the node, and one holds another by
/// itself: each version has cycles.
fn program(closures: &str) -> String {
    format!(
        "class Node {{ on: (() => void) | null = null; text: (() => string) | null = null; size: (() => number) | null = null; next: Node | null = null; constructor(public name: string) {{}} }}
const kept: Node[] = [];
function make(n: number): Node {{
  const node = new Node(`n${{n}}`);
  const other = new Node(\"other\");
  {closures}
  kept.push(node);
  return node;
}}
function main() {{
  for (let i = 0; i < 3; i++) {{
    const m = make(i);
    m.on?.();
    console.log(m.name, m.text?.() ?? \"-\", m.size?.() ?? -1);
  }}
  kept.pop();
  console.log(kept.length);
}}
"
    )
}

/// One that holds a number, one that holds the node it is in, one another node, one that changes what it captured.
const NUMBER: &str = "node.size = () => n + 1;";
const ITSELF: &str = "node.text = () => node.name;";
const OTHER: &str = "node.text = () => other.name;";
const CHANGES: &str = "let seen = 0; node.on = () => { seen += n; other.name = `${seen}`; };";

/// Saves each of `versions` after the one before.
fn saves(versions: &[&[&str]]) {
    let of = |v: &[&str]| program(&v.join("\n  "));
    let first = of(versions[0]);
    let mut d = Differential::start(&[("main.velt", &first)]).expect("the program builds");
    for v in &versions[1..] {
        let out = d.reload(&[("main.velt", &of(v))]);
        // Warm and the cold program, or cold for what the edit changes: not for a fault.
        if let Reload::Refused(why) = out {
            assert!(!why.contains("ICE"), "{v:?}: {why}");
        }
    }
}

#[test]
fn a_closure_that_gets_the_place_of_one_taken_out_is_not_taken_for_it() {
    // Each before each, the first taken out and put back.
    for (a, b) in [
        (NUMBER, ITSELF),
        (ITSELF, NUMBER),
        (NUMBER, CHANGES),
        (OTHER, CHANGES),
    ] {
        saves(&[&[a, b], &[b], &[a, b], &[a], &[b]]);
    }
}

#[test]
fn three_closures_move_up_as_the_ones_before_them_go() {
    saves(&[
        &[NUMBER, ITSELF, CHANGES],
        &[ITSELF, CHANGES],
        &[CHANGES],
        &[NUMBER, CHANGES],
        &[CHANGES, ITSELF],
        &[ITSELF, CHANGES],
    ]);
}

/// The same closure, saved in the function, in another closure and in a `read` callback in turn, taken out and put
/// back: what its copy for another thread does goes by where it is made, though its own code is the same.
#[test]
fn a_closure_put_into_another_is_handed_over_as_one_made_there() {
    let app = |body: &str| {
        format!(
            "class Names {{ names: string[] = [\"a\", \"b\"]; }}
type Store = shared<RwLock<Names>>;
class Bag {{ text: string[] = []; }}
function collect(s: Store, n: number): string[] {{
  const out = new Bag();
  const later: (() => void)[] = [];
  s.read(v => {{ if (v.names.length > 1) later.push(() => {{ out.text.push(`first ${{n}}`); }}); }});
  {body}
  for (const f of later) {{ f(); }}
  return out.text;
}}
function main() {{
  const s: Store = shared(new RwLock<Names>(new Names()));
  for (let i = 0; i < 3; i++) {{ console.log(collect(s, i).join(\",\")); }}
}}
"
        )
    };
    let it = "later.push(() => { out.text.push(`n${n}`); });";
    let plain = app(it);
    let nested = app(&format!("const mk = () => {{ {it} }}; mk();"));
    let own = app(&format!(
        "const mk = () => {{ const out = new Bag(); {it} }}; mk();"
    ));
    let read = app(&format!("s.read(v => {{ {it} }});"));
    let none = app("");
    let mut d = Differential::start(&[("main.velt", &plain)]).expect("the program builds");
    let mut warm = 0;
    let saves = [
        &nested, &own, &nested, &plain, &read, &nested, &read, &plain, &none, &nested, &none,
        &plain,
    ];
    for (i, text) in saves.into_iter().enumerate() {
        match d.reload(&[("main.velt", text)]) {
            Reload::Warm => warm += 1,
            Reload::Refused(why) => assert!(!why.contains("ICE"), "{i}: {why}"),
        }
    }
    assert!(warm > 3, "{warm} of the saves were warm");
}

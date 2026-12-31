//! Objects that become an `any` in generic code alone (velt_sema `object_ifaces/any_sources.rs`), over reloads:
//! what a cast sees such an object as is what a fresh check says after each. (Each compares the two programs.)

use super::differential::{Differential, Reload};

/// A program whose `part` is `body`.
fn program(body: &str) -> String {
    format!(
        "type Named = {{ name: string }};
type Loose = {{ name?: string; label?: string }};
class Thing {{ constructor(public name: string, public more: number) {{}} }}
class Box<T> {{ constructor(public v: T) {{}} told(): string {{ return read(this.v); }} }}
function read(v: any): string {{ const s = v as Named; s.name = s.name + \"!\"; return s.name; }}
function mark(v: any): string {{ const s = v as Loose; s.label = \"l\"; return s.label; }}
function pass<T>(t: T): string {{ return read(t); }}
function part(): string {{ {body} }}
function main(): void {{ console.log(part(), pass({{ name: \"a\", at: 1 }})); }}
"
    )
}

/// Reloads the program with each of `bodies` in turn, from the first; whether each reload was a warm one.
fn warm(bodies: &[&str]) -> Vec<bool> {
    let mut d = Differential::start(&[("main.velt", &program(bodies[0]))]).expect("it builds");
    let mut one = |body: &&str| matches!(d.reload(&[("main.velt", &program(body))]), Reload::Warm);
    bodies[1..].iter().map(&mut one).collect()
}

const OBJECT: &str = "const o = { name: \"b\", more: 2 };";

#[test]
fn an_object_generic_code_takes_no_more_is_viewed_no_more() {
    let taken = format!("{OBJECT} return pass(o) + o.more;");
    let again = format!("{OBJECT} return pass(o) + \"-\" + o.more;");
    let kept = format!("{OBJECT} return o.name + o.more;");
    assert_eq!(warm(&[&taken, &again, &kept, &again]), [true, false, false]);
}

#[test]
fn an_object_of_a_type_new_to_generic_code_is_viewed() {
    let bodies = [
        "return \"x\";",
        "const o = { name: \"c\", list: [1] }; return pass(o) + o.name;",
        "const o = new Thing(\"d\", 1); return new Box(o).told() + o.name;",
        "return \"y\";",
        "const o = { name: \"c\", list: [1] }; return o.name;",
    ];
    warm(&bodies);
}

/// Held directly as well, and then only by generic code again: a cast that copies the one views the other.
#[test]
fn an_object_held_in_both_ways_is_viewed_as_the_way_that_is_left_says() {
    let generic = format!("{OBJECT} return pass(o) + o.name;");
    let both = format!("{OBJECT} const l = mark(o); return pass(o) + l + JSON.stringify(o);");
    let direct = format!("{OBJECT} return mark(o) + JSON.stringify(o);");
    warm(&[&generic, &both, &direct, &generic, &both, &generic]);
}

/// The generic function converts nothing any more, or again: its instances stay.
#[test]
fn generic_code_that_converts_no_more_leaves_no_view() {
    let with = |body: &str| {
        format!(
            "type Named = {{ name: string }};
function read(v: any): string {{ const s = v as Named; s.name = s.name + \"!\"; return s.name; }}
function pass<T>(t: T, n: number): string {{ {body} }}
function main(): void {{
  const o = {{ name: \"b\", more: 2 }};
  console.log(pass(o, 1), o.name, read({{ name: \"a\" }}));
}}
"
        )
    };
    let taken = with("return read(t) + n;");
    let mut d = Differential::start(&[("main.velt", &taken)]).expect("it builds");
    let mut warm = |body: &str| matches!(d.reload(&[("main.velt", &with(body))]), Reload::Warm);
    assert!(warm("return read(t) + \"-\" + n;"));
    warm("return \"-\" + n;");
    assert!(warm("return \"+\" + n;"));
    warm("return read(t) + n;");
}

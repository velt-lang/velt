//! A type parameter is renamed where it can be named, and nothing else of its letters is.

use super::{gives, refused};

/// `src` with `«T»` and `«»`: the marks name the uses. Each is renamed from every other's place.
fn marked(src: &str) {
    let before = src.replace(['«', '»'], "");
    let mut after = String::new();
    let mut at = vec![];
    for part in src.split('«').enumerate() {
        match part {
            (0, text) => after.push_str(text),
            (_, text) => {
                let (_, rest) = text.split_once('»').expect("a closing mark");
                at.push(after.len());
                after.push_str("Item");
                after.push_str(rest);
            }
        }
    }
    // Where each stands before: found by what follows it, which has to be one of its kind.
    let shift = |k: usize| at[k] - k * 3;
    let needles: Vec<&str> = (0..at.len())
        .map(|k| {
            let from = &before[shift(k)..];
            let end = (from.char_indices().map(|(i, _)| i))
                .chain([from.len()])
                .find(|&n| n > 0 && before.find(&from[..n]) == Some(shift(k)));
            &from[..end.expect("a text of its own")]
        })
        .collect();
    gives(&before, &needles, "Item", &after);
}

#[test]
fn of_a_function() {
    marked(
        "\
type T = string;
function pick<«T» extends { id: string }, K extends keyof «T»>(from: «T», key: K, or?: «T»[K]): «T»[K] {
  const held: { all: «T»[] } = { all: [] };
  held.all.push(from as «T»);
  const by = (x: «T»): «T» => x;
  const o = { T: 1 };
  return by(from)[key];
}
const t: T = pick({ id: \"a\" }, \"id\");
console.log(t);
",
    );
}

#[test]
fn of_a_class_and_its_methods() {
    marked(
        "\
class Box<«T»> {
  private held: «T»[] = [];
  constructor(first: «T») {
    this.held.push(first);
  }
  map<U>(f: (x: «T») => U): Box<U> {
    return new Box<U>(f(this.held[0]));
  }
  other<T>(x: T): T {
    return x;
  }
  first(): «T» {
    return this.held[0];
  }
}
console.log(new Box(1).map((x) => x + 1).first(), new Box(1).other(\"a\"));
",
    );
    marked(
        "\
class Box<T> {
  constructor(private held: T) {}
  first(): T {
    return this.held;
  }
  other<«T»>(x: «T»): «T» {
    return x;
  }
}
console.log(new Box(1).other(\"a\"), new Box(2).first());
",
    );
}

#[test]
fn of_interfaces_aliases_and_arrows() {
    marked(
        "\
interface Row<«T»> {
  held: «T»;
  give(x: «T»): «T»;
}
type Pair<T, U = T> = { a: T; b: U };
const same = <T,>(x: T): T => x;
const p: Pair<number> = { a: 1, b: 2 };
class R implements Row<number> {
  held = 1;
  give(x: number): number {
    return x;
  }
}
console.log(same(p.a), new R().give(2));
",
    );
    marked(
        "\
type Pair<«T», U = «T»> = { a: «T»; b: U };
const p: Pair<number> = { a: 1, b: 2 };
const same = <T,>(x: T): T => x;
console.log(same(p.b));
",
    );
    marked("const same = <«T»,>(x: «T», or: «T» | null = null as «T» | null): «T» => or ?? x;\nconsole.log(same(1));\n");
}

#[test]
fn of_overloads_each_its_own() {
    marked(
        "\
function f<T>(x: T): T;
function f<«T»>(x: «T», y: «T»): «T»;
function f<T>(x: T, y?: T): T {
  return y ?? x;
}
console.log(f(1), f(1, 2));
",
    );
}

#[test]
fn of_a_this_parameter() {
    marked(
        "\
function first<«T»>(this: «T»[]): «T» {
  return this[0];
}
",
    );
}

#[test]
fn of_an_infer_and_a_mapped_type() {
    marked(
        "\
type Of<T> = T extends (infer «V»)[] ? «V» : T;
type Same<T> = { [K in keyof T]: T[K] };
const v: Of<number[]> = 1;
const s: Same<{ a: number }> = { a: v };
console.log(s.a);
",
    );
    marked(
        "\
type Same<T> = { [«K» in keyof T]: T[«K»] };
const s: Same<{ a: number }> = { a: 1 };
console.log(s.a);
",
    );
}

/// A new name that something there has already, or that would hide what is used there.
#[test]
fn a_name_that_is_taken_there_is_refused() {
    let taken = "would mean something else";
    let src = "\
class Other {
  n = 1;
}
function f<T, U>(x: T, y: U, o: Other): T {
  return x;
}
function g<T>(x: T): T {
  return x;
}
console.log(f(1, 2, new Other()), g(1));
";
    refused(&[("a.velt", src)], "T, U", "U", taken);
    refused(&[("a.velt", src)], "T, U", "Other", taken);
    refused(&[("a.velt", src)], "T, U", "string", "cannot be a name");
    refused(&[("a.velt", src)], "T, U", "let me", "cannot be a name");
    // Where nothing names it, it hides nothing.
    let after = src.replace("g<T>(x: T): T", "g<Other>(x: Other): Other");
    gives(
        src,
        &["T>(x", "T): T {\n  return x;\n}\nconsole"],
        "Other",
        &after,
    );
    let inner = "\
function f<T>(x: T): T {
  type Mine = T;
  const y: Mine = x;
  return y;
}
console.log(f(1));
";
    refused(&[("a.velt", inner)], "T>(x", "Mine", taken);
}

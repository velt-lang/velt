//! A `const` read from a field holds no count while its holder keeps the object: no code its
//! scope runs assigns the field (#5633, velt_vir lent_read.rs). The check: the VIR of each reading
//! function increments no count, and a twin whose holder may let the object go first, or whose
//! scope may assign the field, does.

mod no_window;
mod test_dir;

const SRC: &str = "class P {
  constructor(public x: number, public y: number) {}
}
type S = { p: P | null; n: number };
type W = { q: P | null; n: number };
class H {
  constructor(public p: P, public q: P) {}
}
const log: number[] = [];
function note(n: number): void {
  if (n % 1000 === 0) log.push(n);
}
function field(s: S): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = s.p;
    note(i);
    if (p !== null) t += p.x + p.y;
  }
  return t;
}
function fieldSet(s: W): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = s.q;
    note(i);
    if (p !== null) t += p.x + p.y;
  }
  return t;
}
function setQ(s: W): void {
  if (s.n > 5) s.q = null;
}
function fieldSetHere(s: W): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = s.q;
    setQ(s);
    if (p !== null) t += p.x + p.y;
  }
  return t;
}
function fieldCold(s: W): number {
  const p = s.q;
  if (p === null) throw new Error(`none in ${s.n}`);
  if (p.x < 0) console.log('negative', p.x);
  return p.x + p.y;
}
function fieldGone(s: S, next: S): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = s.p;
    s = next;
    note(i);
    if (p !== null) t += p.x + p.y;
  }
  return t;
}
function held(h: H): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = h.p;
    note(i);
    t += p.x + p.y;
  }
  return t;
}
function heldSet(h: H): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = h.q;
    note(i);
    t += p.x + p.y;
  }
  return t;
}
function heldSetHere(h: H): number {
  let t = 0;
  for (let i = 0; i < 100; i++) {
    const p = h.q;
    h.q = new P(i, i);
    t += p.x + p.y;
  }
  return t;
}
function main() {
  const s: S = { p: new P(1, 2), n: 1 };
  const s2 = s;
  const w: W = { q: new P(1, 2), n: 1 };
  const w2 = w;
  w.q = new P(2, 3);
  const h = new H(new P(1, 2), new P(3, 4));
  const h2 = h;
  h.q = new P(5, 6);
  console.log(s === s2, w === w2, h === h2, s.p === s2.p, h.p === h2.p, w.q === w2.q);
  console.log(field(s), fieldSet(w), fieldSetHere(w), fieldCold(w), fieldGone(s, s2));
  console.log(held(h), heldSet(h), heldSetHere(h));
}
main();
";

fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The body of the function whose header line contains `name`, through its closing brace.
fn body<'a>(v: &'a str, name: &str) -> Vec<&'a str> {
    let mut lines = v
        .lines()
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(name)));
    let mut out = vec![];
    for l in lines.by_ref() {
        out.push(l);
        if l == "}" {
            break;
        }
    }
    assert!(!out.is_empty(), "no function {name} in:\n{v}");
    out
}

/// Count increments in `f`: inline (the word before the object raised by one) or through a
/// share glue function (`_Gshare_…`, an option's).
fn increments(f: &[&str]) -> usize {
    f.iter()
        .filter(|l| {
            l.contains("call fn#") && l.contains(" _Gshare_")
                || l.contains(" as u64), 1_u64") && l.contains("= add (*")
        })
        .count()
}

#[test]
fn a_read_its_holder_outlives_holds_no_count() {
    let v = vir(SRC);
    for (name, twins) in [
        ("_V5field(", &["_V9fieldGone("][..]),
        ("_V8fieldSet(", &["_V12fieldSetHere("][..]),
        ("_V9fieldCold(", &[][..]),
        ("_V4held(", &[][..]),
        ("_V7heldSet(", &["_V11heldSetHere("][..]),
    ] {
        let f = body(&v, name);
        assert_eq!(
            increments(&f),
            0,
            "{name} counts what it reads:\n{}",
            f.join("\n")
        );
        for twin in twins {
            let t = body(&v, twin);
            assert!(
                increments(&t) > 0,
                "{twin} does not keep what it reads:\n{}",
                t.join("\n")
            );
        }
    }
}

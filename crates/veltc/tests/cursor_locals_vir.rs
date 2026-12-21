//! Cursor locals (sema `LocalDef::cursor`, `ForOf::elems_stay`; velt_vir cursor_locals.rs): a
//! variable that walks a structure its function's params keep alive, a `for...of` element of an
//! array reached through an object, and a `const` bound to an element hold no count of their own
//! when nothing in their scope can release what they point to. Each count is an increment where
//! the variable takes the object and a release (for a cycle-capable class, the cycle collector's
//! cold call) where it lets go.
//!
//! The check: the VIR of each walking function increments no count, and a twin that may release
//! what it walks (a `pop` beside it) still does.

mod no_window;
mod test_dir;

const SRC: &str = "class Node {
  v: number = 0;
  up: Node | null = null;
  next: Node[] = [];
}
function walk(leaf: Node): number {
  let s = 0;
  let cur: Node | null = leaf;
  while (cur !== null) {
    s += cur.v;
    cur = cur.up;
  }
  return s;
}
function walkPopping(leaf: Node, others: Node[]): number {
  let s = 0;
  let cur: Node | null = leaf;
  while (cur !== null) {
    s += cur.v;
    others.pop();
    cur = cur.up;
  }
  return s;
}
function bfs(start: Node): number {
  const queue: Node[] = [start];
  let head = 0;
  let s = 0;
  while (head < queue.length) {
    const cur = queue[head];
    head++;
    for (const nb of cur.next) {
      if (nb.v >= 0) {
        s += nb.v;
      }
    }
  }
  return s;
}
function bfsPopping(start: Node, others: Node[]): number {
  const queue: Node[] = [start];
  let head = 0;
  let s = 0;
  while (head < queue.length) {
    const cur = queue[head];
    head++;
    for (const nb of cur.next) {
      if (nb.v >= 0) {
        s += nb.v;
        others.pop();
      }
    }
  }
  return s;
}
function main() {
  const a = new Node();
  const b = new Node();
  b.up = a;
  a.next.push(b);
  console.log(walk(b), walkPopping(b, []), bfs(a), bfsPopping(a, []));
}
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
fn walking_locals_hold_no_count() {
    let v = vir(SRC);
    for (name, twin) in [
        ("_V4walk(", "_V11walkPopping("),
        ("_V3bfs(", "_V10bfsPopping("),
    ] {
        let (f, t) = (body(&v, name), body(&v, twin));
        let (n, m) = (increments(&f), increments(&t));
        assert!(
            n < m,
            "{name} counts what it walks ({n} increments, {m} in {twin}):\n{}",
            f.join("\n")
        );
    }
    assert_eq!(increments(&body(&v, "_V4walk(")), 0);
}

const HELD: &str = "class Node {
  v: number = 0;
  up: Node | null = null;
  next: Node[] = [];
}
function sum(cur: Node): number {
  let s = 0;
  for (const nb of cur.next) {
    s += nb.v;
  }
  return s;
}
function sumUnlinking(cur: Node): number {
  let s = 0;
  for (const nb of cur.next) {
    s += nb.v;
    nb.up = null;
  }
  return s;
}
function main() {
  const a = new Node();
  const b = new Node();
  b.up = a;
  a.next.push(b);
  console.log(sum(a), sumUnlinking(a));
}
";

/// A `for...of` over an array reached through an object (sema `ForOf::array_stays`) reads the
/// array where it is when the body leaves alive everything that holds it; a body that writes a
/// field referring to an object (which may release the array's last holder) holds a reference of
/// its own.
#[test]
fn arrays_their_holders_keep_take_no_count() {
    let v = vir(HELD);
    let (f, t) = (body(&v, "_V3sum("), body(&v, "_V12sumUnlinking("));
    assert_eq!(increments(&f), 0, "{}", f.join("\n"));
    assert_eq!(increments(&t), 1, "{}", t.join("\n"));
}

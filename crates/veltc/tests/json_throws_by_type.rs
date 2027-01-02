//! `JSON.stringify` throws by the type it is given (velt_vir can_throw/generated.rs,
//! std/encoding/json/generate/fault.velt): Node's error for a value inside itself or a bigint in an
//! `any`, and what a `toJSON` or a getter throws. A function that writes plain data returns its result
//! plainly, also in a program that writes the others.

mod no_window;
mod test_dir;

const SRC: &str = "interface Point { x: number; name?: string }
interface Page { title: string; at: Date; points: Point[]; more: Record<string, [Point | null, boolean]>; kind: \"a\" | \"b\" | Point }
class Shape { side = 1; }
class Square extends Shape { corners: Point[] = []; }
class Tree { kids: Tree[] = []; }
class Refuses { toJSON(): string { throw new RangeError(\"refused\"); } }
class World {
  numbers(v: number[]): number { return JSON.stringify(v).length; }
  page(v: Page): number { return JSON.stringify(v).length; }
  shape(v: Shape): number { return JSON.stringify(v).length; }
  map(v: Map<string, Tree>): number { return JSON.stringify(v).length; }
  spaced(v: Point): number { return JSON.stringify(v, null, 2).length; }
  tree(v: Tree): number { return JSON.stringify(v).length; }
  refuses(v: Refuses | null): number { return JSON.stringify([v]).length; }
}
const w = new World();
const p: Point = { x: 1 };
try {
  console.log(w.numbers([1]), w.shape(new Square()), w.map(new Map()), w.spaced(p));
  console.log(w.page({ title: \"t\", at: new Date(0), points: [p], more: { a: [p, true] }, kind: p }));
  console.log(w.tree(new Tree()), w.refuses(null));
} catch { console.log(\"caught\"); }
";

/// With an `any` and an accessor: std's `Proxy` is loaded, and an object may be one.
const HELD: &str = "class World {
  numbers(v: number[]): number { return JSON.stringify(v).length; }
  pairs(v: [string, boolean | null][]): number { return JSON.stringify(v).length; }
  held(v: { x: any }): number { return JSON.stringify(v).length; }
  getter(): number { return JSON.stringify({ get late(): number { throw new RangeError(\"late\"); } }).length; }
}
const w = new World();
try { console.log(w.numbers([1]), w.pairs([[\"a\", null]]), w.held({ x: 1 }), w.getter()); } catch { console.log(\"caught\"); }
";

/// With an `async` function: std's own conversions then keep the keys a type lacks, of any object type as
/// far as the generators know. No object here keeps one.
const ASYNC: &str = "interface User { id: number; name: string }
interface Page { users: User[]; by: Record<string, User>; first: User | null; note?: string }
class World {
  user(v: User): number { return JSON.stringify(v).length; }
  users(v: User[]): number { return JSON.stringify(v).length; }
  page(v: Page): number { return JSON.stringify(v).length; }
}
async function load(): Promise<User> { await Promise.resolve(0); return { id: 1, name: \"a\" }; }
async function main() {
  const w = new World();
  const u = await load();
  console.log(w.user(u), w.users([u]), w.page({ users: [u], by: { a: u }, first: null }));
}
main();
";

/// And where an object the program makes keeps one, a type it may be in may throw.
const KEPT: &str = "interface User { id: number; name: string }
class World {
  user(v: User): number { return JSON.stringify(v).length; }
  users(v: { list: User[] }): number { return JSON.stringify(v).length; }
  texts(v: string[]): number { return JSON.stringify(v).length; }
}
async function load(): Promise<User> {
  await Promise.resolve(0);
  const x: any = JSON.parse(\"{}\");
  x.id = 1;
  x.name = \"a\";
  x.more = { toJSON(): any { throw new RangeError(\"kept\"); } };
  return x as User;
}
async function main() {
  const w = new World();
  const u = await load();
  console.log(w.texts([\"a\"]));
  try { console.log(w.user(u)); } catch { console.log(\"caught\"); }
  try { console.log(w.users({ list: [u] })); } catch { console.log(\"caught\"); }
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

/// Does the method `name` of `World` return its number as one that may throw does?
fn throws(v: &str, name: &str) -> bool {
    let symbol = format!(" _V5WorldM{}{name}(", name.len());
    let f = (v.lines()).find(|l| l.starts_with("fn#") && l.contains(&symbol));
    !f.unwrap_or_else(|| panic!("no method `{name}`"))
        .ends_with("-> f64 {")
}

#[test]
fn a_text_throws_by_what_is_written() {
    for (src, never, may) in [
        (
            SRC,
            &["numbers", "page", "shape", "map", "spaced"][..],
            &["tree", "refuses"][..],
        ),
        (HELD, &["numbers", "pairs"], &["held", "getter"]),
        (ASYNC, &["user", "users", "page"], &[]),
        (KEPT, &["texts"], &["user", "users"]),
    ] {
        let v = vir(src);
        for name in never {
            assert!(!throws(&v, name), "{name}");
        }
        for name in may {
            assert!(throws(&v, name), "{name}");
        }
    }
}

//! The glue of function types is made once for all of them (velt_vir glue/one_for_functions.rs):
//! a program that holds functions of several types as `any` has one copy of what reads, writes,
//! prints and drops one, and one of what calls it for each type.

mod no_window;
mod test_dir;

const SRC: &str = "class A { constructor(public n: number) {} }
const fs: any[] = [
  (x: number): number => x + 1,
  (s: string, n: number): string => s.repeat(n),
  (): number[] => [1, 2],
  (a: A): A => a,
];
fs[0].label = \"first\";
console.log(\"label\" in fs[0], Object.keys(fs[1]).length, fs[1](\"ab\", 2), fs[3](new A(4)).n);
console.log(fs[1].call(undefined, \"cd\", 1));
console.log(fs, fs[0] === fs[1], fs[2].name);
";

/// Every `any` may hold a weak map here, whose trace visits what the functions captured, but for the
/// one kind of function that captures nothing: how a box holds one tells the two apart.
const WEAK: &str = "const seen: any[] = [];
const key = { id: 1 };
const weak = new WeakMap<object, any>();
weak.set(key, 2);
seen.push(weak, (x: any): any => [x, key], (): void => {}, (s: string): any => s + key.id);
seen.push((n: number): number => n);
console.log(seen.length, seen[1](3), seen[3](\"a\"), seen[4](5), weak.get(key));
";

/// Functions that captured what the trace visits, and throw: where every error is an `Error` the
/// type of each says so, and so does that of the one whose glue all share.
const WEAK_THROWS: &str = "const seen: any[] = [];
const key = { id: 1 };
const weak = new WeakMap<object, any>();
function check(n: number): number {
  if (n === 9) throw new Error(\"nine\");
  return n;
}
weak.set(key, 2);
seen.push(weak, (): void => { check(key.id); }, (n: number): any => [check(n), key]);
seen.push((s: string): number => check(s.length + key.id), (n: number): number => check(n));
seen[1]();
console.log(seen.length, seen[2](3).length, seen[3](\"a\"), seen[4](5), weak.get(key));
";

/// Each class holds closures of a function type of its own, one of them optional, and may be on a
/// cycle through what they captured, so the cycle collector traces them.
const CYCLES: &str = "class A {
  on: (x: number) => number = (x) => x;
  maybe: ((x: number) => number) | null = null;
  constructor(public n: number) {}
}
class B {
  on: (s: string) => string = (s) => s;
  maybe: ((s: string) => string) | null = null;
  constructor(public n: number) {}
}
class C {
  on: (b: boolean, n: number) => number = (b, n) => n;
  maybe: ((b: boolean, n: number) => number) | null = null;
  constructor(public n: number) {}
}
function run(): void {
  const a = new A(1);
  a.on = (x) => x + a.n;
  a.maybe = (x) => x - a.n;
  const b = new B(2);
  b.on = (s) => s + b.n;
  b.maybe = (s) => b.n + s;
  const c = new C(3);
  c.on = (t, n) => (t ? n : c.n);
  c.maybe = (t, n) => (t ? c.n : n);
  console.log(a.on(1), b.on(\"b\"), c.on(false, 1), a.maybe?.(1), b.maybe?.(\"b\"), c.maybe?.(true, 1));
}
run();
";

/// How many functions of `vir` are glue `name` of a function type.
fn glue(vir: &str, name: &str) -> usize {
    glue_of(vir, name, "fn_28")
}

/// How many functions of `vir` are glue `name` of a type whose symbol starts with `of`.
fn glue_of(vir: &str, name: &str, of: &str) -> usize {
    vir.lines()
        .filter(|l| l.starts_with("fn#"))
        .filter(|l| {
            let t = l.split(&format!(" _G{name}_")).nth(1);
            // After the length of the type's name: `(` as the symbol writes it.
            t.is_some_and(|t| {
                t.trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(of)
            })
        })
        .count()
}

/// The VIR of the program `src`.
fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn function_types_share_their_glue() {
    let vir = vir(SRC);
    for name in [
        "anyget", "anyset", "anycall", "anyhas", "anykeys", "format", "dyndrop",
    ] {
        assert_eq!(glue(&vir, name), 1, "{name}");
    }
    assert!(
        glue(&vir, "anyapply") >= 4,
        "each type is called its own way"
    );
}

#[test]
fn functions_a_weak_map_s_trace_visits_share_apart() {
    assert_eq!(glue(&vir(WEAK), "dyndrop"), 2);
}

#[test]
fn functions_that_throw_share_their_glue() {
    assert_eq!(glue(&vir(WEAK_THROWS), "dyndrop"), 2);
    assert_eq!(glue(&vir(WEAK_THROWS), "anyget"), 2);
}

#[test]
fn functions_the_collector_traces_share_their_glue() {
    let vir = vir(CYCLES);
    assert!(vir.contains("cycleEnvTrace"), "the program collects cycles");
    for name in ["drop", "clone", "manycheck", "transfer"] {
        assert_eq!(glue(&vir, name), 1, "{name}");
        assert_eq!(glue_of(&vir, name, "Option_3cfn_28"), 1, "optional {name}");
    }
    for of in ["fn_28", "Option_3cfn_28"] {
        assert_eq!(glue_of(&vir, "trace", of), 0, "{of}: traced where it lies");
        assert_eq!(
            glue_of(&vir, "tracein", of),
            0,
            "{of}: traced where it lies"
        );
    }
}

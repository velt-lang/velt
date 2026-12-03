//! Cycles of closures alone (#3310): closures that call each other through the locals that hold
//! them are reported with their own note; a closure that captures a parameter is no cycle of the
//! package's, and one held by the object or array it captures gets the `weak` advice.

use crate::{findings, message, no_fix, package_findings, test_dir, write};

/// Two `const` arrows that call each other hold each other's cell: a cycle of closures alone,
/// with no class, which the package wrote and can fix. It is reported once, at a capture, with
/// or without a rest parameter (#3310); nested `function` declarations make no cycle.
#[test]
fn closures_that_call_each_other_through_consts() {
    let dir = test_dir::TestDir::new();
    for (f, call) in [("(x: number)", "x"), ("(...xs: number[])", "xs[0]")] {
        let src = format!(
            "function run(): number {{
  const f = {f}: number => ({call} <= 0 ? 0 : g({call} - 1) + 1);
  const g = (n: number): number => (n <= 0 ? 0 : f(n - 1) + 1);
  return f(5);
}}

function main() {{
  console.log(run());
}}
"
        );
        let found = findings(dir.path(), &src);
        assert_eq!(found.len(), 1, "{f}: {found:#?}");
        let d = &found[0];
        assert!(
            message(d).starts_with(
                "a closure can be part of a reference cycle through this closure's capture of `"
            ),
            "{d}"
        );
        let notes = d["notes"].to_string();
        assert!(notes.contains("nested `function` declarations"), "{d}");
        assert!(
            !notes.contains("weak C"),
            "no `weak` advice for closures alone: {d}"
        );
        assert!(no_fix(d), "{d}");
    }
    let src = "function run(k: number): number {
  function f(n: number): number {
    return n <= 0 ? k : g(n - 1) + 1;
  }
  function g(n: number): number {
    return n <= 0 ? k : f(n - 1) + 1;
  }
  return f(5);
}

function main() {
  console.log(run(3));
}
";
    assert!(findings(dir.path(), src).is_empty());
}

/// A closure that captures a parameter only shares a type with what it captures: the function
/// that makes it does not close a cycle through it, so nothing is reported (#3310). The
/// middleware wrapper's `next`, a `compose` of an array of functions, a negated predicate.
#[test]
fn a_closure_of_a_parameter_is_no_cycle_of_the_package() {
    let dir = test_dir::TestDir::new();
    let middleware = "type Handler = (req: number) => Promise<number>;

function logged(next: Handler): Handler {
  return async (req: number): Promise<number> => (await next(req)) + 1;
}

async function main() {
  const h = logged(async (req: number): Promise<number> => req * 2);
  console.log(await h(3));
}
";
    let compose = "function compose(fs: ((x: number) => number)[]): (x: number) => number {
  return (x: number): number => {
    let v = x;
    for (const f of fs) {
      v = f(v);
    }
    return v;
  };
}

function main() {
  const inc = compose([(x: number): number => x + 1, (x: number): number => x * 2]);
  console.log(compose([inc, inc])(1));
}
";
    let negated = "function not(test: (c: number) => boolean): (c: number) => boolean {
  return (c: number): boolean => !test(c);
}

function main() {
  const odd = not((c: number): boolean => c % 2 === 0);
  console.log(odd(3), not(odd)(3));
}
";
    for src in [middleware, compose, negated] {
        let found = findings(dir.path(), src);
        assert!(found.is_empty(), "{src}\n{found:#?}");
    }
}

/// A closure that captures a local holding a dependency's class (a test's `close` of the server
/// it started), whose class holds a closure: the cycle goes through the dependency's class, not
/// the package's to fix, as before closures alone were reported (#3310); with `--deps` it is the
/// dependency's, with the `weak` advice and not the note about closures calling each other.
#[test]
fn a_closure_of_a_dependency_class_is_not_the_packages() {
    let dir = test_dir::TestDir::new();
    let pkg = |name: &str, deps: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{deps} }};\n"
        )
    };
    write(dir.path(), "serve/package.velt", &pkg("serve", ""));
    write(
        dir.path(),
        "serve/src/lib.velt",
        "export class Server {
  handler: () => number;
  constructor(handler: () => number) {
    this.handler = handler;
  }
  close(): number {
    return this.handler();
  }
}
",
    );
    let app = dir.path().join("app");
    write(
        &app,
        "package.velt",
        &pkg("app", ", dependencies: { serve: { path: \"../serve\" } }"),
    );
    write(
        &app,
        "src/main.velt",
        "import { Server } from \"serve\";

function main() {
  const server = new Server((): number => 1);
  const close = (): number => server.close();
  console.log(close());
}
",
    );
    let found = package_findings(&app, &[]);
    assert!(found.is_empty(), "{found:#?}");
    for d in package_findings(&app, &["--deps"]) {
        let notes = d["notes"].to_string();
        assert!(!notes.contains("nested `function` declarations"), "{d}");
    }
}

/// A closure kept in an object or an array that it captures holds itself: reported, with the
/// `weak` advice, not the note about closures that call each other (#3310).
#[test]
fn a_closure_held_by_what_it_captures_gets_the_weak_advice() {
    let dir = test_dir::TestDir::new();
    let object = "function run(): number {
  const o = { n: 1, f: (): number => 0 };
  o.f = (): number => o.n + 1;
  return o.f();
}

function main() {
  console.log(run());
}
";
    let array = "function run(): number {
  const hs: (() => number)[] = [];
  const h = (): number => hs.length;
  hs.push(h);
  return hs[0]();
}

function main() {
  console.log(run());
}
";
    for src in [object, array] {
        let found = findings(dir.path(), src);
        assert_eq!(found.len(), 1, "{src}\n{found:#?}");
        let d = &found[0];
        let notes = d["notes"].to_string();
        assert!(!notes.contains("nested `function` declarations"), "{d}");
        assert!(notes.contains("weak C"), "{d}");
        assert!(no_fix(d), "{d}");
    }
}

/// A closure that captures a local holding a function, where no closure put in that local holds
/// it back: a test's `afterAll` calling the `stop` its `beforeAll` sets, at the type level a
/// closure holding a closure of its own type, is no cycle and is not reported (#3310).
#[test]
fn a_closure_of_a_local_whose_closures_never_hold_it_is_no_cycle() {
    let dir = test_dir::TestDir::new();
    let src = "function call(f: () => number): number {
  return f();
}

function run(): number {
  let stop = (): number => 0;
  call((): number => {
    stop = (): number => 1;
    return 0;
  });
  return call((): number => stop());
}

function main() {
  console.log(run());
}
";
    let found = findings(dir.path(), src);
    assert!(found.is_empty(), "{found:#?}");
}

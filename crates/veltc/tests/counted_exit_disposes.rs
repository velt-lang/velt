//! A run with the debug counters on (`VELT_RC_STATS=1`) drops the module state at its end. A
//! `[Symbol.dispose]` that runs then sees the module's variables declared before the one that held
//! its object, as they are (#7662; std/lang/hooks/module_blocks.velt `dropAll`).

mod no_window;
mod rc_stats;
mod test_dir;

/// Imported by each program. `log starts` is printed once: the initializers don't run again.
const LOG: &str = "console.log(\"log starts\");
let count = 0;
const lines: string[] = [];
export class Item {
  constructor(readonly name: string) {}
  [Symbol.dispose](): void {
    count += 1;
    lines.push(this.name);
    console.log(\"disposed\", count, lines.join());
  }
}
const items: Item[] = [];
export function keep(name: string): number {
  return items.push(new Item(name));
}
";

/// The root file's variables, whose statements initialize them.
const ROOT: &str = "import { keep } from \"./log\";
let freed = 0;
class Own {
  [Symbol.dispose](): void {
    freed += 1;
    keep(\"late\");
    console.log(\"own\", freed);
  }
}
const own = new Map<string, Own>();
function hold(): number {
  own.set(\"a\", new Own());
  return own.size;
}
keep(\"a\");
console.log(hold(), keep(\"b\"), freed);
";

const OUT: &str = "log starts
1 2 0
own 1
disposed 1 a
disposed 2 a,b
disposed 3 a,b,late
";

/// The same on the executor, whose module lock `main`'s end holds.
const TASKS: &str = "import { keep } from \"./log\";
async function main() {
  keep(\"a\");
  await sleep(1);
  console.log(keep(\"b\"));
}
";

const TASKS_OUT: &str = "log starts
2
disposed 1 a
disposed 2 a,b
";

/// A constant that nothing but such a dispose reads: it is not one that nothing reads (#7647).
const JOIN: &str = "class Item {
  [Symbol.dispose](): void {
    console.log(\"gone\", NAME[0], label());
  }
}
const NAME = [\"x\"];
const label = (): string => PARTS.get(\"a\")!;
const PARTS = new Map<string, string>([[\"a\", \"b\"]]);
const kept: Item[] = [];
function keep(): number {
  return kept.push(new Item());
}
console.log(keep());
";

/// A native handle's release is the program's function, which std's dispose calls. `early` is
/// declared before the variable that holds the handle, `late` after it.
const HANDLE: &str = "import { NativeHandle, Ptr } from \"velt/ffi\";
declare c(\"c\") function malloc(n: usize): Ptr<u8>;
declare c(\"c\") function free(p: Ptr<u8>): void;
const early: string[] = [];
const kept: NativeHandle<u8>[] = [];
const late: string[] = [\"late\"];
function keep(name: string): number {
  // SAFETY: a fresh block, whose only owner is the handle.
  const p = unsafe { malloc(16) };
  return kept.push(new NativeHandle<u8>(p, (q) => {
    // SAFETY: the block from `malloc`, freed once: the handle runs its release once.
    unsafe { free(q) };
    early.push(name);
    console.log(\"released\", early.join(), LIST.length);
  }));
}
console.log(keep(\"a\"), keep(\"b\"), late.length);
";

/// A scope and signals kept in module variables, which std's own disposes let go. They hold no function
/// of the program's.
const SCOPE: &str = "import { TaskScope, taskScope } from \"velt/task\";
let scope: TaskScope<unknown> | null = null;
const aborts = new AbortController();
const signals: AbortSignal[] = [];
async function main() {
  await taskScope(async (s) => {
    scope = s;
    signals.push(s.signal);
  });
  signals.push(aborts.signal);
  aborts.abort();
  console.log(scope !== null, signals.length, signals[1].aborted);
}
";

/// A dispose that reads a variable declared after the one that held its object.
const LATER: &str = "class Item {
  [Symbol.dispose](): void {
    console.log(names.length);
  }
}
const items: Item[] = [];
const names: string[] = [\"a\"];
function keep(): number {
  return items.push(new Item()) + names.length;
}
console.log(keep());
";

/// Only a package may declare a C function.
const PACKAGE: &str = "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"p\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };
";

fn run(main: &str, release: bool, counted: bool) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("package.velt"), PACKAGE).unwrap();
    std::fs::write(dir.path().join("log.velt"), LOG).unwrap();
    std::fs::write(dir.path().join("main.velt"), main).unwrap();
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "-o", "out"]);
    if release {
        cmd.arg("--release");
    }
    let built = cmd.current_dir(dir.path()).output().unwrap();
    let said = String::from_utf8_lossy(&built.stderr).into_owned();
    assert!(built.status.success(), "{said}");
    let mut program = crate::no_window::command(dir.path().join("out"));
    if counted {
        program
            .env("VELT_RC_STATS", "1")
            .env("VELT_DEBUG_ALLOC", "1");
    }
    let out = program.current_dir(dir.path()).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_dispose_at_a_counted_end_sees_the_module_s_variables() {
    for release in [false, true] {
        let early = HANDLE.replace("LIST", "early");
        for (main, expected) in [
            (ROOT, OUT),
            (TASKS, TASKS_OUT),
            (JOIN, "1\ngone x b\n"),
            (&early, "1 2 1\nreleased a 1\nreleased a,b 2\n"),
            (SCOPE, "true 2 true\n"),
        ] {
            let (out, err) = run(main, release, true);
            assert_eq!(out, expected, "{err}");
            let blocks = rc_stats::balance(&err);
            assert!(blocks.is_some_and(|(a, f)| a == f), "{err}");
        }
    }
}

/// The variables after it, and the one that held its object, are gone by then: the error of one not
/// initialized, not freed memory.
#[test]
fn a_dispose_at_a_counted_end_can_t_read_a_variable_that_is_gone() {
    let late = HANDLE.replace("LIST", "late");
    for (main, expected, name) in [(LATER, "2\n", "names"), (&late, "1 2 1\n", "late")] {
        let (out, err) = run(main, false, true);
        assert_eq!(out, expected, "{err}");
        let stops = format!("ReferenceError: Cannot access '{name}' before initialization");
        assert!(err.contains(&stops), "{err}");
        assert!(!err.contains("use after free"), "{err}");
    }
}

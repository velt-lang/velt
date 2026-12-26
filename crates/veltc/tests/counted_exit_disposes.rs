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

fn run(main: &str, release: bool, counted: bool) -> (String, String) {
    let dir = test_dir::TestDir::new();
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
        for (main, expected) in [(ROOT, OUT), (TASKS, TASKS_OUT)] {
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
    let (out, err) = run(LATER, false, true);
    assert_eq!(out, "2\n");
    assert!(
        err.contains("ReferenceError: Cannot access 'names' before initialization"),
        "{err}"
    );
    assert!(!err.contains("use after free"), "{err}");
}

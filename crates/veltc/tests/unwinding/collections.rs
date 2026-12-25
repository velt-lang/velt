//! Panics out of disposes, and the cycle collector: one a drop runs and one a collection runs.

use super::{test_dir, velt, velt_env};

/// A panic out of a dispose a drop runs lets go of what holds collections off (std's `cycleHold`,
/// glue/cycle_desc.rs `held_from_collecting`): cyclic garbage made after the catch is collected
/// while the program runs, not only at its end.
#[test]
fn a_caught_dispose_panic_leaves_the_cycle_collector_running() {
    let dir = test_dir::TestDir::new();
    let main = r#"
import { catchVeltPanic } from "velt/zz_unwind";

let disposed = 0;
class Bad { v = 1; [Symbol.dispose](): void { panic("in dispose"); } }
class Q { o: Q | null = null; [Symbol.dispose](): void { disposed++; } }
function bad(): void { const b = new Bad(); console.log(b.v); }
function junk(): void { const a = new Q(); const b = new Q(); a.o = b; b.o = a; }

function main() {
  console.log(catchVeltPanic(() => { bad(); }));
  for (let i = 0; i < 6000; i++) { junk(); }
  console.log(disposed > 0);
}
"#;
    for args in [&["run"][..], &["run", "--release"][..]] {
        let out = velt(&dir, main, args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stdout.starts_with("1\nin dispose"),
            "{args:?}: {stdout}{stderr}"
        );
        assert!(stdout.ends_with("true\n"), "{args:?}: {stdout}{stderr}");
    }
}

/// A panic out of a dispose a collection runs reaches the catch through the collector's frames,
/// compiled with the program or in the collector's prebuilt object, and a task that collects
/// after it does so.
#[test]
fn a_dispose_panic_in_a_collection_reaches_the_catch() {
    let dir = test_dir::TestDir::new();
    let main = r#"
import { catchVeltPanic } from "velt/zz_unwind";

const disposed = new Atomic<i64>(0);
class Q {
  o: Q | null = null;
  bad = false;
  [Symbol.dispose](): void {
    if (this.bad) panic("in a collection");
    disposed.add(1);
  }
}
function junk(bad: boolean): void {
  const a = new Q();
  const b = new Q();
  a.bad = bad;
  a.o = b;
  b.o = a;
}
async function clean(): Promise<void> {
  for (let i = 0; i < 6000; i++) junk(false);
}

async function main() {
  console.log(catchVeltPanic(() => { for (let i = 0; i < 6000; i++) junk(i === 5); }));
  const before = disposed.load();
  await spawn(clean());
  console.log(before < 12000, disposed.load() - before);
}
"#;
    let cache = dir.path().join("cache");
    for (n, hooks) in ["0", "fill", "1"].into_iter().enumerate() {
        for args in [&["run"][..], &["run", "--release"][..]] {
            let env = [
                ("VELT_PREBUILT_HOOKS", hooks),
                ("VELT_BUILD_CACHE", cache.to_str().unwrap()),
                ("VELT_STD_OBJECT_STATS", "1"),
            ];
            let out = velt_env(&dir, &format!("{main}// {n}\n"), args, &env);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let what = format!("{args:?}, hooks {hooks}: {stdout}{stderr}");
            assert!(stdout.starts_with("in a collection"), "{what}");
            assert!(stdout.ends_with("true 12000\n"), "{what}");
            let object = stderr.contains("lang/hooks/cycles: object found");
            assert!(object || hooks != "1", "{what}");
        }
    }
}

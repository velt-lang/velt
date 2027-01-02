//! A promise one task leaves in module state and another takes out of there in the same turn: its
//! rejection is the other's to catch, as in Node, whatever way it is taken. Nothing hands such a
//! promise over, so nothing but the program's `main` says that the executor needs the code for it
//! (std/lang/hooks/sched.velt `schedModulePromises`). A build from nothing mostly had it by
//! accident. One that starts from what an earlier build counted had not, where that one had linked
//! std's executor: so each program is built that way first.

mod no_window;
mod test_dir;

use std::path::Path;

/// How the task that waits takes the promise out of `held`, and what that is.
const WAYS: [(&str, &str, &str, &str); 10] = [
    (
        "pop",
        "const held: Promise<number>[] = [];",
        "held.push(soon());",
        "held.pop()",
    ),
    (
        "shift",
        "const held: Promise<number>[] = [];",
        "held.push(soon());",
        "held.shift()",
    ),
    (
        "splice",
        "const held: Promise<number>[] = [];",
        "held.push(soon());",
        "held.splice(0, 1).pop()",
    ),
    (
        "a variable",
        "let held: Promise<number> | undefined = undefined;",
        "held = soon();",
        "taken()",
    ),
    (
        "a field",
        "class Box { p: Promise<number> | undefined = undefined; }\nconst held = new Box();",
        "held.p = soon();",
        "held.p",
    ),
    (
        "a map",
        "const held = new Map<string, Promise<number>>();",
        "held.set(\"a\", soon());",
        "held.get(\"a\")",
    ),
    (
        "an object of a list",
        "const held: { p: Promise<number> }[] = [];",
        "held.push({ p: soon() });",
        "held.pop()?.p",
    ),
    (
        "any",
        "const held: any[] = [];",
        "held.push(soon());",
        "(held.pop() as Promise<number> | undefined)",
    ),
    (
        "a record, which shares it",
        "const held: Record<string, Promise<number>> = {};",
        "held[\"a\"] = soon();",
        "held[\"a\"]",
    ),
    (
        "a list that has it twice",
        "const held: Promise<number>[] = [];",
        "const p = soon(); held.push(p, p);",
        "held.pop()",
    ),
];

fn program(state: &str, leave: &str, take: &str) -> String {
    let taken = match take {
        "taken()" => "function taken(): Promise<number> | undefined { const p = held; held = undefined; return p; }\n",
        _ => "",
    };
    format!(
        "{state}
{taken}async function soon(): Promise<number> {{
  await Promise.resolve(0);
  throw new Error(\"soon\");
}}
async function tick(): Promise<void> {{ await yieldNow(); }}
async function leave(): Promise<void> {{ {leave} }}
async function main(): Promise<void> {{
  const t = tick();
  await spawn(leave());
  const q = {take};
  if (q !== undefined) {{
    try {{ await q; }} catch (e) {{ console.log(\"caught\"); }}
  }}
  await t;
  console.log(\"done\");
}}
await main();
"
    )
}

/// What `velt run` of `main.velt` in `dir` prints, and its exit code, with `hooks` for
/// `VELT_PREBUILT_HOOKS`.
fn run(dir: &Path, hooks: &str) -> (String, Option<i32>) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_PREBUILT_HOOKS", hooks)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    (text, out.status.code())
}

/// A shared promise nobody takes in that turn is still reported, and so is one taken a turn later.
#[test]
fn a_rejection_left_in_module_state_is_reported() {
    for take in ["sleep(20)", "sleep(20).then(() => held[\"a\"])"] {
        let dir = test_dir::TestDir::new();
        let state = "const held: Record<string, Promise<number>> = {};";
        let source = program(state, "held[\"a\"] = soon();", "undefined")
            .replace("  await t;\n", &format!("  await t;\n  await {take};\n"));
        std::fs::write(dir.path().join("main.velt"), source).unwrap();
        assert_eq!(run(dir.path(), "0"), (String::new(), Some(1)), "{take}");
    }
}

#[test]
fn a_rejection_taken_out_of_module_state_is_caught() {
    let mut wrong = vec![];
    for (way, state, leave, take) in WAYS {
        let dir = test_dir::TestDir::new();
        let dir = dir.path();
        std::fs::write(dir.join("main.velt"), program(state, leave, take)).unwrap();
        // The first stores std's executor, the second links it, the last compiles it in.
        for hooks in ["fill", "1", "0"] {
            let (text, code) = run(dir, hooks);
            if (text.as_str(), code) != ("caught\ndone\n", Some(0)) {
                wrong.push(format!("{way}, objects {hooks}: {code:?} {text}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

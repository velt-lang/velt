//! What std does only for some programs waits for a name (`stdUsed`, `noteStdUse`;
//! docs/internals/design/lazy-std.md), and what a program asks the executor for by name waits for
//! that. No body of such code is checked for a program without it: one call left outside its guard
//! had hundreds checked for every program with an `await` (#7066).

mod no_window;
mod test_dir;

const PLAIN: &str = "async function main() {\n  await yieldNow();\n  console.log(1);\n}\n";
const TIMER: &str = "async function main() {\n  const done = new Promise<void>((resolve) => {\n    setTimeout(() => resolve(), 1);\n  });\n  await done;\n}\n";
const INSTALL: &str = "import { installOnWorkers } from \"velt/task\";\nasync function main() {\n  await yieldNow();\n  const n = installOnWorkers(() => 1);\n  console.log(n !== undefined);\n}\n";
const SPAWN: &str = "async function two() {\n  await yieldNow();\n}\nasync function main() {\n  await spawn(two());\n}\n";
const SLEEP: &str = "async function main() {\n  await sleep(1);\n}\n";

/// A name, code only a program with it needs, and a program with it.
const NAMES: &[(&str, &[&str], &str)] = &[
    (
        "nodeTimers",
        &[
            "std/lang/hooks/sched_order::timerNew",
            "std/lang/hooks/sched_order_pass::",
            "std/lang/hooks/sched_order_move::",
            "std/lang/hooks/sched_timers::",
        ],
        TIMER,
    ),
    (
        "isolates",
        &[
            "std/lang/hooks/sched_isolate::",
            "std/lang/hooks/sched_isolate_blocks::",
            "std/lang/hooks/fn_props_isolate::",
        ],
        INSTALL,
    ),
    (
        "spawns",
        &[
            "std/lang/hooks/sched_spawn::",
            "std/lang/hooks/sched_workers::startWorkers",
            "std/lang/hooks/sched_monitor_lazy::",
        ],
        SPAWN,
    ),
    ("sleep", &["std/lang/hooks/sched::schedSleep"], SLEEP),
];

/// The functions of std a release build of `src` checks: `VELT_SEMA_TIMINGS=bodies` says each.
fn checked(src: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "bodies")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    (said.lines())
        .filter_map(|l| l.strip_prefix("velt-sema: checks "))
        .map(str::to_string)
        .collect()
}

/// Those of `all` that start with `code`.
fn of<'a>(all: &'a [String], code: &str) -> Vec<&'a String> {
    all.iter().filter(|f| f.starts_with(code)).collect()
}

#[test]
fn what_waits_for_a_name_is_checked_only_with_it() {
    let plain = checked(PLAIN);
    assert!(!of(&plain, "std/lang/hooks/sched_run::").is_empty());
    for (name, code, with) in NAMES {
        let with = checked(with);
        for code in *code {
            let found = of(&plain, code);
            assert!(found.is_empty(), "without {name}: {found:?}");
            assert!(!of(&with, code).is_empty(), "with {name}: no {code}");
        }
    }
}

/// The executor of a program that only awaits holds no value as `any`, so none of std's code for
/// one is checked.
#[test]
fn the_executor_holds_no_any() {
    let plain = checked(PLAIN);
    for code in ["std/lang/hooks/any_methods::", "std/lang/hooks/any_ops::"] {
        let found = of(&plain, code);
        assert!(found.is_empty(), "{found:?}");
    }
}

const SUM: &str = r#"import { channel } from "velt/sync";

class Message {
  constructor(public kind: string, public data: any) {}
}

async function main() {
  let clicks = 0;
  const props: any = {
    onClick: () => {
      clicks += 1;
    },
  };
  const m = new Message("a", 1);
  m.data = m.data + 1;
  const ch = channel<Message>(1);
  await ch.send(SENT);
  props.onClick();
  console.log((await ch.receive())?.data, clicks);
}
"#;

/// What a release build of `src` says, and whether it built.
fn built(src: &str) -> (bool, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// `any + 1` calls std's `anyAdd`, whose block for a bigint waits for a name and calls a function
/// that is then never checked. That call gives nothing: the sum stored in a field that is sent
/// is no closure of the program's, and a closure that is stored there still is one.
#[test]
fn a_call_that_waits_for_a_name_gives_the_program_nothing() {
    let (ok, said) = built(&SUM.replace("SENT", "m"));
    assert!(ok, "{said}");
    let (ok, said) = built(&SUM.replace("SENT", "new Message(\"b\", props)"));
    assert!(!ok && said.contains("modifies captured `clicks`"), "{said}");
}

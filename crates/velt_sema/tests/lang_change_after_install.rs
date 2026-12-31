//! The warning for a change that may come after an install on the workers (#7376): once for an object, and none
//! where nothing on another thread can miss it.

mod common;

use common::programs::load_src;

/// The lines warned of in `body`, of a function that has `cfg`.
fn warned(body: &str) -> Vec<String> {
    let src = format!(
        "import {{ installOnWorkers }} from \"velt/task\";
type Values = {{ v: number }};
function set(c: Values): void {{ c.v = 2; }}
function read(c: Values): number {{ return c.v; }}
async function run(): Promise<string> {{
  const cfg = {{ v: 1 }};
  {body}
}}
async function main() {{ console.log(await run()); }}
"
    );
    let loaded = load_src(&src);
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    let said = loaded.render(&diags);
    let lines = said
        .lines()
        .filter(|l| l.contains("may be changed after the install"));
    lines.map(String::from).collect()
}

const INSTALL: &str = "const inst = installOnWorkers(async (n: number) => `${cfg.v}`);";
const USE: &str = "return await inst.spawnOn(0, async (h) => await h(1));";

#[test]
fn a_change_through_something_else_is_warned_of_once() {
    for change in [
        "set(cfg);",
        "set(cfg); set(cfg);",
        "[cfg].forEach((c) => { c.v = 2; });",
        "for (const c of [cfg]) c.v = 2;",
        "const a: any = cfg; a.v = 2;",
        "setTimeout(() => { cfg.v = 2; }, 1);",
        "if (read(cfg) > 1) set(cfg);",
    ] {
        let said = warned(&format!("{INSTALL} {change} {USE}"));
        assert_eq!(said.len(), 1, "{change}: {said:?}");
    }
}

#[test]
fn what_no_worker_can_miss_is_not() {
    for body in [
        // Before the install, of another object, and a call that only reads.
        format!("set(cfg); {INSTALL} {USE}"),
        format!("{INSTALL} const other = {{ v: 1 }}; set(other); {USE}"),
        format!("{INSTALL} read(cfg); {USE}"),
        // No task is started any more.
        format!("{INSTALL} const r = await inst.spawnOn(0, async (h) => await h(1)); set(cfg); return r;"),
        // The handler doesn't have it.
        format!("const inst = installOnWorkers(async (n: number) => `${{n}}`); set(cfg); {USE}"),
        // What a lock shares is one for all.
        "const held = shared(new Mutex({ v: 1 })); const inst = installOnWorkers(async (n: number) => `${held.with((h) => h.v)}`); held.with((h) => set(h)); return await inst.spawnOn(0, async (h) => await h(1));".to_string(),
    ] {
        let said = warned(&body);
        assert!(said.is_empty(), "{body}: {said:?}");
    }
}

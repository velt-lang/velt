//! The warning for a change that may come after an install on the workers (#7376): once for an object, and none
//! where nothing on another thread can miss it.

mod common;

use common::programs::load_src;

/// The lines warned of in `body`, of a function that has `cfg`.
fn warned(body: &str) -> Vec<String> {
    let loaded = program(body);
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    let said = loaded.render(&diags);
    let lines = said
        .lines()
        .filter(|l| l.contains("may be changed after the install"));
    lines.map(String::from).collect()
}

fn program(body: &str) -> common::programs::Loaded {
    let src = format!(
        "import {{ installOnWorkers }} from \"velt/task\";
type Values = {{ v: number }};
function set(c: Values): void {{ c.v = 2; }}
class Row {{ name = \"a\"; }}
class Data {{ rows: Row[] = [new Row()]; }}
function rename(r: Row): void {{ r.name = \"b\"; }}
function copy(d: Data): Data {{ return d.clone(); }}
function put(c: Data, d: Data): void {{ c.rows = d.rows; }}
function same(c: Data): Data {{ return c; }}
class Pair {{ other: Data | null = null; constructor(public one: Data) {{}} }}
function read(c: Values): number {{ return c.v; }}
async function run(): Promise<string> {{
  const cfg = {{ v: 1 }};
  {body}
}}
async function main() {{ console.log(await run()); }}
"
    );
    load_src(&src)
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
        // Used above it, in a loop that comes round.
        "for (let i = 0; i < 2; i++) { await inst.spawnOn(0, async (h) => await h(1)); set(cfg); }",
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
        // Installed anew each time round.
        format!("for (let i = 0; i < 2; i++) {{ {INSTALL} await inst.spawnOn(0, async (h) => await h(1)); set(cfg); }} return `x`;"),
        // The handler doesn't have it.
        format!("const inst = installOnWorkers(async (n: number) => `${{n}}`); set(cfg); {USE}"),
        // What a lock shares is one for all.
        "const held = shared(new Mutex({ v: 1 })); const inst = installOnWorkers(async (n: number) => `${held.with((h) => h.v)}`); held.with((h) => set(h)); return await inst.spawnOn(0, async (h) => await h(1));".to_string(),
    ] {
        let said = warned(&body);
        assert!(said.is_empty(), "{body}: {said:?}");
    }
}

/// What changes nothing of `d`, though it goes by deep copies of it.
const OF_A_COPY: &[&str] = &[
    "const c = d.clone(); rename(c.rows[0]);",
    "for (const r of d.clone().rows) rename(r);",
    "rename(d.rows.clone()[0]);",
    "rename(d.rows.map((r) => r.clone())[0]);",
    "rename(copy(d).rows[0]);",
];

/// What changes it: by another copy, which has the same elements, and by a deep one that some of `d` is put into.
const OF_THE_OBJECT: &[&str] = &[
    "rename(d.rows.slice()[0]);",
    "rename(d.rows.map((r) => r)[0]);",
    "const c = d.clone(); c.rows = d.rows; rename(c.rows[0]);",
    "const c = d.clone(); c.rows.push(d.rows[0]); rename(c.rows[1]);",
    // By another name, in a function or a closure, by a part, a function's result, and what holds the copy.
    "const c = d.clone(); const e = c; e.rows = d.rows; rename(c.rows[0]);",
    "const c = d.clone(); put(c, d); rename(c.rows[0]);",
    "const c = d.clone(); const f = () => { c.rows = d.rows; }; f(); rename(c.rows[0]);",
    "const c = d.clone(); const f = (x: Row[]) => { c.rows = x; }; f(d.rows); rename(c.rows[0]);",
    "const c = d.clone(); const f = (x: Data) => { x.rows = d.rows; }; f(c); rename(c.rows[0]);",
    "const c = d.clone(); const rs = c.rows; rs.push(d.rows[0]); rename(c.rows[1]);",
    "const c = d.clone(); same(c).rows = d.rows; rename(c.rows[0]);",
    "const cs = [d.clone()]; cs[0].rows = d.rows; rename(cs[0].rows[0]);",
    "const b = new Pair(d.clone()); b.other = d; rename(b.other.rows[0]);",
];

#[test]
fn a_part_of_a_deep_copy_is_not_of_the_object() {
    let on = |change: &str| {
        warned(&format!(
            "const d = new Data(); const inst = installOnWorkers(async (n: number) => `${{d.rows.length}}`); {change} {USE}"
        ))
    };
    for change in OF_A_COPY {
        let said = on(change);
        assert!(said.is_empty(), "{change}: {said:?}");
    }
    for change in OF_THE_OBJECT {
        let said = on(change);
        assert_eq!(said.len(), 1, "{change}: {said:?}");
    }
}

/// The same in the handler, whose own changes are lost: an error.
#[test]
fn a_handler_may_change_its_deep_copies_alone() {
    let refused = |change: &str| {
        let handler = format!("async (n: number) => {{ {change} return `${{d.rows.length}}`; }}");
        let body = format!("const d = new Data(); const inst = installOnWorkers({handler}); {USE}");
        let loaded = program(&body);
        let said = loaded.render(&loaded.check().1);
        said.lines()
            .any(|l| l.contains("error") && l.contains("captured `d`"))
    };
    for change in OF_A_COPY {
        assert!(!refused(change), "{change}");
    }
    for change in OF_THE_OBJECT {
        assert!(refused(change), "{change}");
    }
}

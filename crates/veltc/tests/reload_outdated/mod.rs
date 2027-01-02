//! `velt/dev`'s `outdated(f, since)` (std/dev/outdated.velt): what it says of the functions a component keeps, of
//! its setup and of a helper's, after each kind of save.

use super::*;

const SWAPPED: &str = "velt dev: hot-swapped";
const RESTARTED: &str = "velt dev: restarted (";

/// The old code is looked at here, not ended.
const STAYS: (&str, &str) = ("VELT_DEV_OLD_CODE_MS", "600000");

/// A component whose setup makes `render` and keeps what the helper `useCount` of `from` made; the program says
/// again and again what `outdated` answers of each.
fn main_of(from: &str, setup: &str, label: &str) -> String {
    format!(
        "import {{ outdated, swaps }} from \"velt/dev\";
import {{ useCount }} from \"{from}\";
type Setup = (n: number, m: number) => () => string;
type Wide = (n: number, m: number, more: number) => () => string;
const kept: (() => number)[] = [];
class Component {{
  render: () => string;
  constructor(readonly setup: Setup) {{ this.render = setup(1, 2); }}
}}
function page(n: number, m: number): () => string {{
  kept.push(useCount(n, m));
  {setup}
}}
function label(): string {{ return \"{label}\"; }}
function calm(n: number, m: number): () => string {{ return () => `calm ${{n}} ${{m}}`; }}
function say(c: Component, wide: Wide, named: Wide, calm: Wide): void {{
  console.log(`${{label()}} swaps ${{swaps()}} setup ${{outdated(c.setup)}} since0 ${{outdated(c.setup, 0)}} render \
         ${{outdated(c.render)}} helper ${{outdated(kept[0])}} its ${{outdated(useCount)}} wide ${{outdated(wide)}} \
         named ${{outdated(named)}} calm ${{outdated(calm)}}`);
}}
const says = [say];
async function main() {{
  const d = new Component(page);
  const still: Setup = calm;
  const made = still(1, 2);
  while (true) {{
    says[0](d, d.setup, page, still);
    if (made().length === 0) break;
    await sleep(10);
  }}
}}
"
    )
}

fn helper(body: &str) -> String {
    format!(
        "export function useCount(n: number, m: number): () => number {{\n  let count = n;\n  \
         return () => {body};\n}}\n"
    )
}

/// [`helper`] as an arrow.
fn arrow_helper(body: &str) -> String {
    format!(
        "export const useCount = (n: number, m: number): () => number => {{\n  let count = n;\n  \
         return () => {body};\n}};\n"
    )
}

const RENDER: &str = "return () => `one ${n}`;";
const RENDER_MORE: &str = "return () => `two ${n} ${m}`;";
const RENDER_OTHER_BODY: &str = "return () => `other ${n}`;";
struct Case {
    // (Dropped first: Windows removes no directory that a program runs in.)
    dev: Dev,
    dir: TestDir,
}

impl Case {
    fn start(files: &[(&str, &str)]) -> Case {
        let dir = TestDir::new();
        for (name, text) in files {
            let at = dir.path().join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            save(&at, text);
        }
        let dev = Dev::start_with_env(dir.path(), &["-v"], &[STAYS]);
        let case = Case { dir, dev };
        case.says(Mark::default(), "velt dev: started");
        case
    }

    fn save(&self, name: &str, text: &str) -> Mark {
        let mark = self.dev.mark();
        save(&self.dir.path().join(name), text);
        mark
    }

    fn says(&self, mark: Mark, line: &str) {
        (self.dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// The program says `line` with what `outdated` answers: of the setup, of it since the start, of the render
    /// function, of the helper's function, of the helper, and of the setup as another
    /// type. The setup named where another type is asked for is as the setup, and a function whose own functions
    /// stay as they are is never outdated, as another type either.
    fn answers(&self, mark: Mark, start: &str, answers: [bool; 6]) {
        let [setup, since0, render, helper, its, wide] = answers;
        let line = format!(
            "{start} setup {setup} since0 {since0} render {render} helper {helper} its {its} wide {wide} \
             named {setup} calm false"
        );
        (self.dev.wait_stdout(mark, &line)).unwrap_or_else(|e| panic!("{e}"));
    }
}

const ALL_NEW: [bool; 6] = [false; 6];

/// The render function captures more: it runs old code, and the setup made it. After the next swap, which leaves
/// nothing, the setup says so only of what is asked since before.
#[test]
fn what_captures_something_else_is_outdated_and_so_is_what_made_it() {
    let main = |setup: &str, label: &str| main_of("./helper", setup, label);
    let case = Case::start(&[
        ("main.velt", &main(RENDER, "a")),
        ("helper.velt", &helper("count + n")),
    ]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("main.velt", &main(RENDER_MORE, "a"));
    case.says(mark, SWAPPED);
    case.answers(mark, "a swaps 1", [true, true, true, false, false, true]);
    // Another swap before anything was made anew: the render function still runs old code.
    let mark = case.save("main.velt", &main(RENDER_MORE, "b"));
    case.says(mark, SWAPPED);
    case.answers(mark, "b swaps 2", [false, true, true, false, false, false]);
}

/// Setups written in every way there is, most of them arrows, each making a function whose captures the save
/// changes: each is outdated since the start and since the last swap. A function that only calls one of them, or
/// is a method bound to its object, is another function, and says no.
#[test]
fn a_maker_is_found_however_it_is_written() {
    const OF: &[(&str, &str)] = &[
        ("function", "function a0(a: string, b: string): () => string { return () => @; }\nconst c0 = component(a0);"),
        ("const", "const a1 = (a: string, b: string): (() => string) => () => @;\nconst c1 = component(a1);"),
        ("typed", "const a2: Setup = (a, b) => () => @;\nconst c2 = component(a2);"),
        ("given", "function m3(): C { return component((a, b) => () => @); }\nconst c3 = m3();"),
        ("module", "const c4 = component((a, b) => () => @);"),
        ("block", "const c5 = component((a, b) => { const n = a.length; return () => `${n}` + @; });"),
        ("captures", "function m6(): C { const pre = \"p\".repeat(2); return component((a, b) => () => pre + @); }\nconst c6 = m6();"),
        ("local", "function m7(): C { const s: Setup = (a, b) => () => @; return component(s); }\nconst c7 = m7();"),
        ("field", "class K8 { on: Setup = (a, b) => () => @; }\nconst c8 = component(new K8().on);"),
        ("static", "class K9 { static on: Setup = (a, b) => () => @; }\nconst c9 = component(K9.on);"),
        ("object", "const t10: { s: Setup } = { s: (a, b) => () => @ };\nconst c10 = component(t10.s);"),
        ("deep", "const c11 = component((a, b) => { const g = () => () => @; return g(); });"),
        ("bound", "class K12 { t = \"t\"; mk(a: string, b: string): () => string { return () => this.t + @; } }\nconst k12 = new K12();\nconst c12 = component(k12.mk.bind(k12));"),
        ("caller", "const c13 = component((a, b) => k12.mk(a, b));"),
    ];
    let source = |body: &str| {
        let of: Vec<&str> = OF.iter().map(|(_, of)| *of).collect();
        let all: Vec<String> = (0..OF.len()).map(|i| format!("c{i}")).collect();
        format!(
            "import {{ outdated, swaps }} from \"velt/dev\";
type Setup = (a: string, b: string) => () => string;
interface C {{ setup: Setup; render: () => string }}
function component(s: Setup): C {{ return {{ setup: s, render: s(\"x\", \"y\") }}; }}
{}
async function main() {{
  const all = [{}];
  while (true) {{
    const says = all.map((c) => `${{outdated(c.setup)}}/${{outdated(c.setup, 0)}}/${{outdated(c.render)}}`);
    console.log(`swaps ${{swaps()}} ${{says.join(\" \")}} end`);
    await sleep(10);
  }}
}}
",
            of.join("\n").replace('@', body),
            all.join(", ")
        )
    };
    let case = Case::start(&[("main.velt", &source("a"))]);
    let says = |mark: Mark, swaps: u32, of: &dyn Fn(&str) -> &'static str| {
        let each: Vec<&str> = OF.iter().map(|(name, _)| of(name)).collect();
        let line = format!("swaps {swaps} {} end", each.join(" "));
        (case.dev.wait_stdout(mark, &line)).unwrap_or_else(|e| panic!("{e}"));
    };
    says(Mark::default(), 0, &|_| "false/false/false");
    let mark = case.save("main.velt", &source("a + b"));
    case.says(mark, SWAPPED);
    says(mark, 1, &|name| match name {
        "bound" | "caller" => "false/false/true",
        _ => "true/true/true",
    });
}

/// Two swaps leave functions of two components before the program asks once: with the number of the last swap it had
/// seen it finds both setups, without only the one of the last.
#[test]
fn swaps_that_were_not_asked_about_are_found_with_since() {
    let main = |one: &str, two: &str| {
        format!(
            "import {{ outdated, swaps }} from \"velt/dev\";
type Setup = (n: number, m: number) => () => string;
class Component {{
  render: () => string;
  constructor(readonly setup: Setup) {{ this.render = setup(1, 2); }}
}}
function first(n: number, m: number): () => string {{ return () => `${{n}}{one}`; }}
function second(n: number, m: number): () => string {{ return () => `${{n}}{two}`; }}
async function main() {{
  const all = [new Component(first), new Component(second)];
  while (true) {{
    const last = all.map((c) => outdated(c.setup));
    const since = all.map((c) => outdated(c.setup, 0));
    const renders = all.map((c) => outdated(c.render));
    console.log(`swaps ${{swaps()}} last ${{last}} since ${{since}} renders ${{renders}}`);
    await sleep(10);
  }}
}}
"
        )
    };
    let more = " ${m}";
    let case = Case::start(&[("main.velt", &main("", ""))]);
    let says = |mark: Mark, line: &str| {
        (case.dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    };
    says(
        Mark::default(),
        "swaps 0 last false,false since false,false renders false,false",
    );
    let mark = case.save("main.velt", &main(more, ""));
    says(
        mark,
        "swaps 1 last true,false since true,false renders true,false",
    );
    let mark = case.save("main.velt", &main(more, more));
    says(
        mark,
        "swaps 2 last false,true since true,true renders true,true",
    );
}

/// Only the body is another: every function runs the new one.
#[test]
fn a_function_with_another_body_is_not_outdated() {
    let main = |setup: &str| main_of("./helper", setup, "a");
    let case = Case::start(&[
        ("main.velt", &main(RENDER)),
        ("helper.velt", &helper("count + n")),
    ]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("main.velt", &main(RENDER_OTHER_BODY));
    case.says(mark, SWAPPED);
    case.answers(mark, "a swaps 1", ALL_NEW);
}

/// The function a component keeps is written there no more.
#[test]
fn what_is_taken_out_is_outdated() {
    let main = |setup: &str| main_of("./helper", setup, "a");
    let case = Case::start(&[
        ("main.velt", &main(RENDER)),
        ("helper.velt", &helper("count + n")),
    ]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("main.velt", &main("return other(n);\n}\nfunction other(n: number): () => string {\n  const s = `else ${n}`;\n  return s.length > 99 ? () => s : named;\n}\nfunction named(): string { return \"\";"));
    case.says(mark, SWAPPED);
    case.answers(mark, "a swaps 1", [true, true, true, false, false, true]);
}

/// A helper in another file made it: the setup doesn't say so, the function that is kept does, and the helper.
#[test]
fn a_helpers_function_is_found_by_itself() {
    let main = main_of("./helper", RENDER, "a");
    let case = Case::start(&[("main.velt", &main), ("helper.velt", &helper("count + n"))]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("helper.velt", &helper("count + n + m"));
    case.says(mark, SWAPPED);
    case.answers(mark, "a swaps 1", [false, false, false, true, true, false]);
}

/// The same where the helper is of a package that is edited where it lies.
#[test]
fn a_packages_function_is_found_as_the_programs() {
    for helper in [helper, arrow_helper] {
        in_a_package(helper);
    }
}

fn in_a_package(helper: fn(&str) -> String) {
    let main = main_of("kit", RENDER, "a");
    let kit = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"kit\",\n  version: \"0.0.0\",\n};\n";
    let app = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.0.0\",\n  dependencies: { kit: { path: \"./kit\" } },\n};\n";
    let case = Case::start(&[
        ("kit/package.velt", kit),
        ("kit/src/lib.velt", &helper("count + n")),
        ("package.velt", app),
        ("main.velt", &main),
    ]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("kit/src/lib.velt", &helper("count + n + m"));
    case.says(mark, SWAPPED);
    case.answers(mark, "a swaps 1", [false, false, false, true, true, false]);
}

/// A function without captures that calls something in a loop, so that it may run at the save, restarts the
/// program, after which nothing is outdated.
#[test]
fn after_a_restart_nothing_is_outdated() {
    let main = |setup: &str| main_of("./helper", setup, "a");
    let looping = "return () => { let t = \"\"; for (const f of [() => \"o\", () => \"ne\"]) t += f(); return t; };";
    let case = Case::start(&[
        ("main.velt", &main(looping)),
        ("helper.velt", &helper("count + n")),
    ]);
    case.answers(Mark::default(), "a swaps 0", ALL_NEW);
    let mark = case.save("main.velt", &main(RENDER));
    case.says(mark, RESTARTED);
    case.answers(mark, "a swaps 0", ALL_NEW);
}

/// The next start of an unchanged program runs the version kept on disk (`reload_kept`), and no build of it: what
/// stands in it for a function as another type is known once that version is checked. The first save takes out the
/// place that made such a value, which the program still has.
#[test]
fn a_start_from_the_kept_version_says_the_same() {
    let main = |held: &str, render: &str| {
        format!(
            "import {{ outdated, swaps }} from \"velt/dev\";
type Wide = (n: number, m: number, more: number) => () => string;
const held: Wide[] = [];
function page(n: number, m: number): () => string {{
  {render}
}}
function hold(): void {{ {held} }}
function other(n: number, m: number): () => string {{ return () => `other ${{n}} ${{m}}`; }}
function say(): void {{
  const is = held.length === 0 ? \"none\" : `${{outdated(held[0])}}`;
  console.log(`swaps ${{swaps()}} held ${{is}} its ${{outdated(page)}}`);
}}
const says = [say];
const holds = [hold];
const made: (() => string)[] = [];
async function main() {{
  made.push(page(1, 2));
  holds[0]();
  while (true) {{
    says[0]();
    await sleep(10);
  }}
}}
"
        )
    };
    let (dir, cache) = (TestDir::new(), TestDir::new());
    save(
        &dir.path().join("main.velt"),
        main("held.push(page);", RENDER),
    );
    let at = cache.path().to_string_lossy().into_owned();
    let env = [
        STAYS,
        ("VELT_BUILD_CACHE", at.as_str()),
        ("VELT_PREBUILT_HOOKS", "0"),
        ("VELT_DEV_KEEP", "100"),
    ];
    let start = || Dev::start_with_env(dir.path(), &["-v"], &env);
    let says = |dev: &Dev, mark: Mark, line: &str| {
        (dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    };
    let edited = |dev: &Dev| {
        (dev.wait_stdout(Mark::default(), "swaps 0 held false its false"))
            .unwrap_or_else(|e| panic!("{e}"));
        let mark = dev.mark();
        save(
            &dir.path().join("main.velt"),
            main("held.push(other);", RENDER_MORE),
        );
        says(dev, mark, SWAPPED);
        (dev.wait_stdout(mark, "swaps 1 held true its true")).unwrap_or_else(|e| panic!("{e}"));
    };
    let first = start();
    says(
        &first,
        Mark::default(),
        "velt dev: kept this version for the next start",
    );
    drop(first);
    let second = start();
    for line in [
        "velt dev: runs the version kept from the last start",
        "velt dev: the version handed over is checked",
    ] {
        says(&second, Mark::default(), line);
    }
    edited(&second);
}

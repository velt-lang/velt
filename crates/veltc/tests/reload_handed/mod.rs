//! A restart runs the version the last process built (docs/internals/design/hot-reload.md, "A version handed
//! over"), and checks it behind the program.

use super::*;

const RUNS: &str = "velt dev: runs the version handed over";
const CHECKED: &str = "velt dev: the version handed over is checked";
/// (Said for the tests alone.)
const WAITS: &str = "velt dev: the check of the version handed over waits";
const UNLIKE: &str =
    "the running version did not match its sources (a fault in velt: please report it, with `";
const RESTARTED: &str = "velt dev: restarted (";

/// A program that says `text` as it starts, then what `part` gives, again and again.
fn program(classes: &str, text: &str, more: &str) -> String {
    format!(
        "import {{ part }} from \"./part\";\n{classes}function own(): string {{ return \"own1\"; }}\nasync function main() {{\n  console.log(\"{text}\");\n{more}  while (true) {{\n    console.log(own(), part());\n    await sleep(10);\n  }}\n}}\n"
    )
}

fn part(text: &str) -> String {
    format!("export function part(): string {{ return \"{text}\"; }}\n")
}

struct Case {
    // (Dropped first: Windows removes no directory that a program runs in.)
    dev: Dev,
    dir: TestDir,
}

impl Case {
    /// `velt dev -v` of `main`, with `env`.
    fn start(main: &str, env: &[(&str, &str)]) -> Case {
        Case::start_with(main, &["-v"], env)
    }

    fn start_with(main: &str, args: &[&str], env: &[(&str, &str)]) -> Case {
        let dir = TestDir::new();
        save(&dir.path().join("part.velt"), part("part1"));
        save(&dir.path().join("main.velt"), main);
        let dev = Dev::start_with_env(dir.path(), args, env);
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

    fn prints(&self, mark: Mark, line: &str) {
        (self.dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    }

    fn said(&self, mark: Mark, line: &str) -> usize {
        let said = self.dev.stderr_since(mark);
        said.iter().filter(|l| l.contains(line)).count()
    }

    /// Nothing was found wrong with a version that was handed over.
    fn was_right(&self) {
        let said = self.dev.stderr_since(Mark::default());
        assert!(!said.iter().any(|l| l.contains(UNLIKE)), "{said:?}");
    }
}

/// Edits of `main`, one after another: each version is the one the process before it built, and is found to
/// be what its sources give. Started twice with one build cache: the first time std's hook library is linked
/// while the program runs, so that its versions keep std's hooks compiled in though the library is there
/// from the second on; the second time they all have it.
#[test]
fn a_restart_runs_what_the_last_process_built() {
    let dir = TestDir::new();
    let cache = dir.path().join("cache").to_string_lossy().into_owned();
    std::fs::write(dir.path().join("fill.velt"), "console.log(\"filled\");\n").unwrap();
    // The objects the library is linked from.
    let filled = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "fill.velt"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .expect("velt runs");
    assert!(filled.status.success(), "{filled:?}");
    for has_library in [false, true] {
        let case = Case::start(&program("", "one", ""), &[("VELT_BUILD_CACHE", &cache)]);
        let first = Mark::default();
        if !has_library {
            case.says(first, "hook library is linked and open");
        }
        let compiled_in = case.said(first, "hook modules are compiled in") > 0;
        assert_eq!(
            compiled_in,
            !has_library,
            "{:?}",
            case.dev.stderr_since(first)
        );
        edits_are_handed_over(&case);
    }
}

const ROW: &str = "type Row = { n: number };\n";

fn edits_are_handed_over(case: &Case) {
    // (With code a generator writes, for the type's JSON.)
    let row = "  console.log(JSON.parse<Row>(`{\"n\":7}`).n);\n";
    let mark = case.save("main.velt", &program(ROW, "json", row));
    case.says(mark, CHECKED);
    for text in ["two", "three", "four"] {
        let mark = case.save("main.velt", &program(ROW, text, row));
        case.says(mark, RESTARTED);
        assert_eq!(
            case.said(mark, RUNS),
            1,
            "{:?}",
            case.dev.stderr_since(mark)
        );
        case.prints(mark, text);
        case.says(mark, CHECKED);
    }
    // From the check it made, the last one swaps a body, and restarts for a class and `main`.
    let own = program(ROW, "four", row).replace("own1", "own2");
    let mark = case.save("main.velt", &own);
    case.says(mark, "velt dev: hot-swapped 1 ");
    case.prints(mark, "own2 part1");
    let more = program(
        "class A { x = 1; }\n",
        "five",
        "  console.log(new A().x);\n",
    );
    let mark = case.save("main.velt", &more);
    case.says(mark, RESTARTED);
    assert_eq!(
        case.said(mark, RUNS),
        1,
        "{:?}",
        case.dev.stderr_since(mark)
    );
    case.prints(mark, "five");
    case.says(mark, CHECKED);
    case.was_right();
}

/// A handler goes in, is swapped in, and is taken out, which restarts the program, as a value may still call it.
/// The version that is handed over then is the one its sources give: how the gone function took its arguments is
/// no part of it.
#[test]
fn a_handler_that_was_taken_out_is_no_other_program() {
    let part = |more: &str| {
        format!("const all: (() => string)[] = [];\nfunction add(f: () => string): void {{ all.push(f); }}\nexport function part(): string {{\n  if (all.length < 1) {{ add(() => \"part1\"); }}\n{more}  return all.map((f) => f()).join(\" \");\n}}\n")
    };
    let case = Case::start(&program("", "one", ""), &[]);
    let mark = case.save("part.velt", &part(""));
    case.says(mark, CHECKED);
    let taken_out = "was removed, but live values may still call it";
    for _ in 0..2 {
        let more = "  if (all.length < 2) { add(() => \"more\"); }\n";
        let mark = case.save("part.velt", &part(more));
        case.says(mark, "velt dev: hot-swapped");
        case.prints(mark, "own1 part1 more");
        let mark = case.save("part.velt", &part(""));
        case.says(mark, taken_out);
        case.says(mark, CHECKED);
    }
    case.was_right();
}

/// What a use of std counted stays counted in the running program when the use is taken out. The version that is
/// handed over then is still the one its sources give, which have no type of that name.
#[test]
fn a_use_of_std_that_was_taken_out_is_no_other_program() {
    let part = |more: &str| {
        format!("export function part(): string {{\n  const out = [\"part1\"];\n  {more}\n  return out.join(\" \");\n}}\n")
    };
    let sort = "out.push(\"a\"); out.sort((a, b) => a < b ? -1 : 1);";
    let any = "const a: any = { n: out[0] }; out.push(String(a.n));";
    let map =
        "const m = new Map<string, number>([[\"m\", 1]]); m.forEach((v, k) => { out.push(k); });";
    let number = "out.push(String(out.length * 1.5));";
    for (use_it, prints) in [
        (sort, "own1 a part1"),
        (any, "own1 part1 part1"),
        (map, "own1 part1 m"),
        (number, "own1 part1 1.5"),
    ] {
        let case = Case::start(&program("", "one", ""), &[]);
        let mark = case.save("part.velt", &part(use_it));
        case.prints(mark, prints);
        let mark = case.save("part.velt", &part(""));
        case.prints(mark, "own1 part1");
        let mark = case.save("main.velt", &program("", "two", ""));
        case.prints(mark, "two");
        case.says(mark, CHECKED);
        case.was_right();
    }
}

/// Closures the cycle collector looks into are in its list of types in the same order, whether the version was
/// made from the one before or anew: one that comes between others, goes and comes again.
#[test]
fn a_closure_that_comes_and_goes_is_no_other_program() {
    const NODE: &str =
        "class Node { next: Node | null = null; run: (() => void) | null = null; }\n";
    let rows = |more: &str| {
        let row = |name: &str| {
            format!("  const {name} = new Node();\n  {name}.run = () => {{ {name}.next = {name}; }};\n  {name}.run?.();\n")
        };
        let more = if more.is_empty() {
            String::new()
        } else {
            row(more)
        };
        format!("{}{more}{}", row("a"), row("c"))
    };
    let case = Case::start(&program(NODE, "one", &rows("")), &[]);
    for (text, more) in [("two", "b"), ("three", ""), ("four", "b")] {
        let mark = case.save("main.velt", &program(NODE, text, &rows(more)));
        case.says(mark, RESTARTED);
        case.prints(mark, text);
        case.says(mark, CHECKED);
    }
    case.was_right();
}

/// Saves while the check behind the program is not done: one of a body waits for it, and is swapped in
/// from what it leaves; one of a class stops it and is built at once.
#[test]
fn a_save_while_the_version_is_checked_is_taken() {
    let gate = TestDir::new();
    let gate = gate.path().join("go");
    let name = gate.to_string_lossy().into_owned();
    let env = [("VELT_DEV_BEHIND_AFTER", name.as_str())];
    let case = Case::start(&program("", "one", ""), &env);
    let mark = case.save("main.velt", &program("", "two", ""));
    case.says(mark, WAITS);
    let class = program("class A {}\n", "two", "").replace("own1", "own2");
    let mark = case.save("main.velt", &class);
    case.says(
        mark,
        "the check of the version handed over stopped for a save",
    );
    case.prints(mark, "own2 part1");
    assert_eq!(case.said(mark, CHECKED), 0);
    // The version after it is checked warm: nothing half made was kept.
    let mark = case.save("main.velt", &class.replace("own2", "own3"));
    case.prints(mark, "own3 part1");
    case.dev.wait_outcome(mark);
    assert_eq!(
        case.said(mark, "the cold front end"),
        0,
        "{:?}",
        case.dev.stderr_since(mark)
    );

    let mark = case.save("main.velt", &class.replace("two", "three"));
    case.says(mark, RUNS);
    case.says(mark, WAITS);
    let mark = case.save("part.velt", &part("part2"));
    std::thread::sleep(Duration::from_millis(500));
    let early = case.dev.stderr_since(mark);
    assert!(
        !early
            .iter()
            .any(|l| l.contains("hot-swapped") || l.contains("stopped")),
        "{early:?}"
    );
    std::fs::write(&gate, "").unwrap();
    case.says(mark, CHECKED);
    case.prints(mark, "own2 part2");
    assert_eq!(
        case.said(mark, "the cold front end"),
        0,
        "{:?}",
        case.dev.stderr_since(mark)
    );
    case.was_right();
}

/// A file saved after the running process built the version and before the next one runs it: that save is
/// not lost. And of saves in a row the last is what runs.
#[test]
fn a_save_during_the_hand_over_is_not_missed() {
    let case = Case::start(&program("", "one", ""), &[]);
    for n in 2..6 {
        let mark = case.save("main.velt", &program("", &format!("text{n}"), ""));
        case.says(mark, "velt dev: handed over in ");
        let mark = case.save("part.velt", &part(&format!("part{n}")));
        case.prints(mark, &format!("own1 part{n}"));
    }
    let mark = case.dev.mark();
    for text in ["six", "seven", "eight"] {
        case.save("main.velt", &program("", text, ""));
        std::thread::sleep(Duration::from_millis(120));
    }
    case.prints(mark, "eight");
    case.was_right();
}

/// A version that ends as it starts, as a panic does, is started again from what was handed over, and says
/// what it says once each time.
#[test]
fn a_version_that_panics_at_its_start_is_started_again_as_it_was() {
    let case = Case::start(&program("", "one", ""), &[]);
    let panics = program(
        "",
        "two",
        "  if (part() == \"part1\") { console.error(\"at the start\"); process.exit(101); }\n",
    );
    let mark = case.save("main.velt", &panics);
    case.says(mark, "restarting in 2 s");
    assert_eq!(
        case.said(mark, RUNS),
        2,
        "{:?}",
        case.dev.stderr_since(mark)
    );
    assert_eq!(
        case.said(mark, "at the start"),
        2,
        "{:?}",
        case.dev.stderr_since(mark)
    );
    let mark = case.save("part.velt", &part("part2"));
    case.prints(mark, "own1 part2");
    case.dev.wait_outcome(mark);
    assert_eq!(
        case.said(mark, RUNS),
        0,
        "{:?}",
        case.dev.stderr_since(mark)
    );
    case.was_right();
}

/// `velt dev` that ends, asked to or killed, takes every process of its own with it, also while a version is
/// handed over and while it is checked.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn nothing_is_left_of_a_hand_over() {
    for (step, line) in [
        ("is handed over", "velt dev: handed over in"),
        ("is checked", WAITS),
    ] {
        for killed in [false, true] {
            let gate = TestDir::new();
            let gate = gate.path().join("never").to_string_lossy().into_owned();
            let env = [("VELT_DEV_BEHIND_AFTER", gate.as_str())];
            let mut case = Case::start(&program("", "one", ""), &env);
            assert_eq!(case.dev.processes().len(), 1);
            let mark = case.save("main.velt", &program("", "two", ""));
            case.says(mark, line);
            match killed {
                true => case.dev.kill_hard(),
                false => case.dev.stop_only(),
            }
            // timing: a limit on processes that don't end.
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !case.dev.processes().is_empty() {
                assert!(
                    std::time::Instant::now() < limit,
                    "killed: {killed}, while a version {step}: {}",
                    case.dev.described()
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

/// Uses of std that come and go: what the code taken out counted is no other program, and no version that runs
/// loses its state for it (#7066).
#[test]
fn uses_of_std_that_come_and_go_stop_no_program() {
    let main = |text: &str, body: &str| {
        format!(
            "function use(n: number): string {{
  const out: string[] = [];
  {body}
  return out.join();
}}
async function main() {{
  console.log(\"{text}\");
  let count = 0;
  while (true) {{ use(3); count += 1; if (count == 40) console.log(\"forty\"); await sleep(10); }}
}}
"
        )
    };
    let map = "const m = new Map<string, number>([[\"k\", n]]); m.forEach((v, k) => { out.push(k + v); });";
    let any = "const a: any = [n, \"b\"]; a.push(1); out.push(String(a.length) + a.map((x: any) => String(x)).join());";
    let sorted = "const s = [n, 1]; s.sort((a, b) => a - b); out.push(String(s));";
    let caught =
        "try { throw new RangeError(\"far\"); } catch (e) { out.push((e as Error).name); }";
    // It brings in classes that extend and override std's others.
    let bytes = "out.push(String(new TextEncoder().encode(\"ab\").length));";
    let case = Case::start(&main("start", ""), &[]);
    for (text, body) in [
        ("one", map),
        ("two", ""),
        ("three", any),
        ("four", ""),
        ("five", sorted),
        ("six", caught),
        ("seven", ""),
        ("eight", any),
        ("nine", ""),
        ("ten", bytes),
        ("eleven", ""),
    ] {
        let mark = case.save("main.velt", &main(text, body));
        case.prints(mark, text);
        case.says(mark, RESTARTED);
        // (Checked, where it was handed over.)
        if case.said(mark, RUNS) > 0 {
            case.says(mark, "velt dev: the version handed over is ");
        }
        // The program that began then goes on.
        case.dev
            .wait_stdout(mark, "forty")
            .unwrap_or_else(|e| panic!("{e}"));
        let starts = case.dev.stdout_since(mark);
        assert_eq!(
            starts.iter().filter(|l| *l == text).count(),
            1,
            "{text}: {starts:?}"
        );
        case.was_right();
        assert_eq!(
            case.said(Mark::default(), "stays as it was made"),
            0,
            "{text}"
        );
        // What the next save builds on is there.
        let next = case.save(
            "main.velt",
            &main(text, &format!("{body} out.push(\"next\");")),
        );
        case.says(next, "velt dev: hot-swapped");
        assert_eq!(case.said(next, "the cold front end"), 0, "{text}");
    }
}

/// What a use of std left over counts a type that no version without it does, so the version built from nothing
/// can't be swapped in: the one that runs goes on, and nobody is told of a fault.
#[test]
fn a_version_with_left_overs_goes_on_without_a_word() {
    let main = |text: &str, body: &str| {
        format!(
            "class State {{ a: any = {{ n: 6, s: \"st\" }}; xs: any[] = [1, \"two\", null, {{ t: 1 }}]; }}
function use(n: number, z: State): string {{
  const out: string[] = [String(z.xs.length), String(z.a.n)];
  {body}
  return out.join();
}}
async function main() {{
  const z = new State();
  console.log(\"{text}\");
  while (true) {{ console.log(use(3, z)); await sleep(10); }}
}}
"
        )
    };
    let weak = "const w = new WeakMap<object, number>(); const k = {}; w.set(k, n); out.push(String(w.get(k)));";
    for args in [&[][..], &["-v"]] {
        let case = Case::start_with(&main("start", ""), args, &[]);
        let mark = case.save("main.velt", &main("one", weak));
        case.prints(mark, "4,6,3");
        if !args.is_empty() {
            case.says(mark, "velt dev: the version handed over is ");
        }
        let mark = case.save("main.velt", &main("two", ""));
        case.prints(mark, "4,6");
        if !args.is_empty() {
            case.says(
                mark,
                "velt dev: the version handed over is more than its sources give",
            );
        }
        let mark = case.save("main.velt", &main("two", "out.push(String(n + 4));"));
        case.prints(mark, "4,6,7");
        case.was_right();
    }
}

/// A version that isn't what its sources give, which no program should have: it is said, also without `-v`, and
/// the program starts again from a build at once. Nothing is handed over any more.
#[test]
fn a_version_that_is_another_program_is_said_and_replaced() {
    let gate = TestDir::new();
    let gate = gate.path().join("go");
    std::fs::write(&gate, "another").unwrap();
    let name = gate.to_string_lossy().into_owned();
    let env = [("VELT_DEV_BEHIND_AFTER", name.as_str())];
    for args in [&[][..], &["-v"]] {
        let case = Case::start_with(&program("", "one", ""), args, &env);
        let mark = case.save("main.velt", &program("", "two", ""));
        case.says(mark, UNLIKE);
        case.says(mark, "velt dev: started again from a build in ");
        let starts = |mark| {
            let printed = case.dev.stdout_since(mark);
            printed.iter().filter(|l| *l == "two").count()
        };
        // Both say so. (It is ready before its first line is here.)
        let twice = case.dev.wait_stdout_times(mark, "two", 2);
        twice.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(starts(mark), 2);
        let own = program("", "two", "").replace("own1", "own2");
        let next = case.save("main.velt", &own);
        case.prints(next, "own2 part1");
        assert_eq!(starts(next), 0, "it is swapped in");
        let next = case.save("main.velt", &own.replace("two", "three"));
        case.prints(next, "three");
        case.prints(next, "own2 part1");
        case.says(next, RESTARTED);
        let said = case.dev.stderr_since(mark);
        assert_eq!(case.said(mark, UNLIKE), 1, "{said:?}");
        let runs = usize::from(!args.is_empty());
        assert_eq!(case.said(mark, RUNS), runs, "{said:?}");
    }
}

/// Such a version doesn't run on where what replaces it doesn't build, as a version does that is right.
#[test]
fn a_version_that_is_another_program_is_stopped_first() {
    let gate = TestDir::new();
    let gate = gate.path().join("go");
    let env = [("VELT_DEV_BEHIND_AFTER", gate.to_str().unwrap())];
    let runs = |case: &Case| {
        let mark = case.dev.mark();
        std::thread::sleep(std::time::Duration::from_millis(500));
        !case.dev.stdout_since(mark).is_empty()
    };
    let bad = "export function part(): string { return 1; }\n";
    for (told, still) in [("another", false), ("", true)] {
        let case = Case::start(&program("", "one", ""), &env);
        let mark = case.save("main.velt", &program("", "two", ""));
        case.says(mark, WAITS);
        // It waits for the check, and doesn't build.
        let bad = case.save("part.velt", bad);
        std::fs::write(&gate, told).unwrap();
        case.says(bad, "velt dev: build failed");
        if !still {
            case.says(bad, "it is stopped, and starts again from a build");
            case.says(bad, "velt dev: build failed; waiting for changes");
        }
        // timing: a program that runs prints every 10 ms.
        assert_eq!(runs(&case), still, "{:?}", case.dev.stderr_since(mark));
        let good = case.save("part.velt", &part("part2"));
        case.prints(good, "own1 part2");
        std::fs::remove_file(&gate).unwrap();
    }
}

/// Such a version ends also where its supervisor doesn't hear of it.
#[test]
fn a_version_that_is_another_program_ends_unheard() {
    let gate = TestDir::new();
    let gate = gate.path().join("go");
    std::fs::write(&gate, "another").unwrap();
    let env = [
        ("VELT_DEV_BEHIND_AFTER", gate.to_str().unwrap()),
        ("VELT_DEV_UNHEARD", "1"),
    ];
    let case = Case::start(&program("", "one", ""), &env);
    let mark = case.save("main.velt", &program("", "two", ""));
    case.says(mark, UNLIKE);
    case.says(mark, "program exited with code 70; waiting for changes");
    let next = case.save("part.velt", &part("part2"));
    case.prints(next, "own1 part2");
    case.dev.wait_outcome(next);
    assert_eq!(case.said(next, RUNS), 0);
}

/// Such a version that ends in a panic, before the check is through or after: what starts then is built.
#[test]
fn a_version_that_is_another_program_and_panics_is_built() {
    let dir = TestDir::new();
    let (gate, ends) = (dir.path().join("go"), dir.path().join("ends"));
    let env = [("VELT_DEV_BEHIND_AFTER", gate.to_str().unwrap())];
    let case = Case::start(&program("", "one", ""), &env);
    let panics = program(
        "",
        "two",
        &format!(
            "  while (!existsSync(\"{}\")) await sleep(5);\n  console.log(\"ends\");\n  process.exit(101);\n",
            ends.display().to_string().replace('\\', "/")
        ),
    );
    let panics = format!("import {{ existsSync }} from \"velt/fs\";\n{panics}");
    let mark = case.save("main.velt", &panics);
    case.says(mark, WAITS);
    std::fs::write(&gate, "another").unwrap();
    case.says(mark, UNLIKE);
    std::fs::write(&ends, "").unwrap();
    case.says(mark, "restarting in 2 s");
    let said = case.dev.stderr_since(mark);
    assert_eq!(case.said(mark, RUNS), 1, "{said:?}");
    assert_eq!(case.said(mark, UNLIKE), 1, "{said:?}");
}

/// An edit of a generator alone starts nothing. The next restart runs what it writes now, not what the last
/// process has of it.
#[test]
fn a_generator_that_changed_since_writes_again() {
    let dir = TestDir::new();
    let gen = |says: &str| {
        format!("import {{ InstanceRequest, Output }} from \"velt/generate\";\nexport function made(req: InstanceRequest, out: Output): void {{ out.line(\"return \\\"{says}\\\";\"); }}\n")
    };
    save(&dir.path().join("gen.velt"), gen("first"));
    let main = |text: &str| {
        format!("declare generated(\"./gen\") function made<T>(): string;\nasync function main() {{\n  console.log(\"{text}\", made<number>());\n  await sleep(1000000000);\n}}\n")
    };
    save(&dir.path().join("main.velt"), main("one"));
    let case = Case {
        dev: Dev::start_with_env(dir.path(), &["-v"], &[]),
        dir,
    };
    case.says(Mark::default(), "velt dev: started");
    case.prints(Mark::default(), "one first");
    let mark = case.save("main.velt", &main("two"));
    case.prints(mark, "two first");
    case.says(mark, CHECKED);
    assert_eq!(case.said(mark, RUNS), 1);
    save(&case.dir.path().join("gen.velt"), gen("second"));
    let mark = case.save("main.velt", &main("three"));
    case.prints(mark, "three second");
    case.says(mark, RESTARTED);
    case.was_right();
}

/// A program that changes the directory or the environment that the compiler in its process reads, while its
/// version is checked: what is built there says nothing of it, so nobody is told of a fault.
#[test]
fn a_program_that_changes_its_surroundings_is_not_judged_by_them() {
    for moves in ["setEnv(\"VELT_TOLD\", \"1\")", "chdir(\"data\")"] {
        let dir = TestDir::new();
        let (gate, now) = (dir.path().join("go"), dir.path().join("now"));
        let env = [("VELT_DEV_BEHIND_AFTER", gate.to_str().unwrap())];
        let case = Case::start(&program("", "one", ""), &env);
        std::fs::create_dir(case.dir.path().join("data")).unwrap();
        let waits = format!(
            "  while (!existsSync(\"{}\")) await sleep(5);\n",
            now.display().to_string().replace('\\', "/")
        );
        let moved = program(
            "",
            "two",
            &format!("{waits}  {moves};\n  console.log(\"moved\");\n"),
        );
        let called = moves.split_once('(').unwrap().0;
        let moved = format!(
            "import {{ existsSync }} from \"velt/fs\";\nimport {{ {called} }} from \"velt/process\";\n{moved}"
        );
        let mark = case.save("main.velt", &moved);
        case.says(mark, WAITS);
        std::fs::write(&now, "").unwrap();
        case.prints(mark, "moved");
        // (What it finds then would be a fault.)
        std::fs::write(&gate, "another").unwrap();
        case.says(
            mark,
            "velt dev: the version handed over can't be checked: the program changed its directory or environment",
        );
        assert_eq!(case.said(mark, UNLIKE), 0);
        assert_eq!(case.said(mark, "error"), 0);
        let next = case.save("part.velt", &part("part2"));
        case.prints(next, "own1 part2");
        let printed = case.dev.stdout_since(next);
        assert!(!printed.iter().any(|l| l == "two"), "it is swapped in");
    }
}

/// A version that can't be taken is built by the process it is for, while the one before runs on: nothing
/// is lost, and `-v` says why.
#[test]
fn a_version_that_is_damaged_is_built_instead() {
    let env = [("VELT_DEV_DAMAGE_HANDED", "1")];
    let case = Case::start(&program("", "one", ""), &env);
    for text in ["two", "three"] {
        let mark = case.save("main.velt", &program("", text, ""));
        case.says(
            mark,
            "velt dev: the version handed over is built here: it is damaged",
        );
        case.says(mark, RESTARTED);
        case.prints(mark, text);
        // The one before was not stopped for it.
        let printed = case.dev.stdout_since(mark);
        let before = printed.iter().take_while(|l| *l != text);
        assert!(before.count() > 5, "{printed:?}");
        assert_eq!(case.said(mark, RUNS), 0);
    }
    case.was_right();
}

/// Turned off, and where the program changed what the compiler in its process reads: it is built again.
#[test]
fn a_version_is_built_where_it_is_not_handed_over() {
    let set = "import { setEnv } from \"velt/process\";\n";
    let sets = "  setEnv(\"VELT_TOLD\", \"1\");\n";
    for (import, more, env) in [("", "", &[("VELT_DEV_HANDS", "off")][..]), (set, sets, &[])] {
        let case = Case::start(&program(import, "one", more), env);
        case.prints(Mark::default(), "own1 part1");
        let mark = case.save("main.velt", &program(import, "two", more));
        case.prints(mark, "two");
        case.dev.wait_outcome(mark);
        assert_eq!(
            case.said(mark, "handed over in "),
            0,
            "{:?}",
            case.dev.stderr_since(mark)
        );
        assert_eq!(case.said(mark, RUNS), 0);
    }
}

/// What the program starts has no end of the channel its versions come through.
#[cfg(target_os = "linux")]
#[test]
fn a_child_of_the_program_has_no_dev_channel() {
    let list =
        "  console.log(execSync(\"ls\", [\"-l\", \"/proc/self/fd\"]).stdout, \"\\nlisted\");\n";
    let import = "import { execSync } from \"velt/process/child\";\n";
    let case = Case::start(&program(import, "one", list), &[]);
    case.prints(Mark::default(), "listed");
    let mark = case.save("main.velt", &program(import, "two", list));
    case.says(mark, RUNS);
    case.prints(mark, "listed");
    let printed = case.dev.stdout_since(Mark::default());
    assert!(printed.iter().any(|l| l.contains("-> ")), "{printed:?}");
    assert!(
        !printed.iter().any(|l| l.contains("socket:")),
        "{printed:?}"
    );
}

/// A type that the code of one version alone made counted (an array a closure changes, one held twice) is counted by
/// none that comes after it, though it keeps its number in them: the version handed over is what its sources give.
#[test]
fn a_version_handed_over_counts_no_type_of_the_one_before() {
    let main = |body: &str, text: &str| {
        format!(
            "import {{ part }} from \"./part\";
function use(n: number): number {{
  {body}
}}
async function main() {{
  console.log(\"{text}\");
  while (true) {{ console.log(part(), use(3)); await sleep(10); }}
}}
"
        )
    };
    let changed =
        "const xs: number[][] = [[n]]; const f = () => { xs.push([1]); }; f(); return xs.length;";
    let held = "const xs: number[][] = [[n]]; const ys = xs; ys.push([1]); return xs.length + 5;";
    let plain = "return n;";
    let case = Case::start(&main(plain, "one"), &[]);
    case.prints(Mark::default(), "part1 3");
    for (body, prints) in [(changed, "part1 2"), (held, "part1 7")] {
        let mark = case.save("main.velt", &main(body, "one"));
        case.prints(mark, prints);
        let mark = case.save("main.velt", &main(plain, "one"));
        case.prints(mark, "part1 3");
        // (Neither the closure, of which none is left, nor the array that is gone restarts anything.)
        case.says(mark, "velt dev: hot-swapped");
        let mark = case.save("main.velt", &main(plain, "two"));
        case.prints(mark, "two");
        case.says(mark, CHECKED);
        case.was_right();
        let mark = case.save("main.velt", &main(plain, "one"));
        case.prints(mark, "one");
        case.says(mark, CHECKED);
    }
    // One type, then another of its name.
    let mut last = Mark::default();
    let named = |field: &str| {
        format!("class Box {{ {field} = 0; }} const b = new Box(); b.{field} = n; const f = () => {{ b.{field} += 1; }}; f(); return b.{field};")
    };
    for (body, text, prints) in [
        (named("a"), "one", "part1 4"),
        (plain.into(), "one", "part1 3"),
        (named("b"), "one", "part1 4"),
        (named("b"), "two", "two"),
    ] {
        last = case.save("main.velt", &main(&body, text));
        case.prints(last, prints);
    }
    case.says(last, CHECKED);
    case.was_right();
}

//! Prebuilt hook modules (velt_common `std_hooks/prebuilt.rs`, veltc `std_cache/prebuilt.rs`): a
//! `hookCall` of a `prebuilt` hook calls its module's object where the build cache holds it, and
//! loads the module where it doesn't, with the same output. The test hooks
//! (`std/lang/hooks/prebuilt_probe.velt`) are called by role from a module of a std copied for
//! the test (`velt/zz_prebuilt`), as no program can name them.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// The module the programs import: the test hooks by role.
const PROBE: &str = r#"import { hookCall } from "velt/lang/intrinsics";
import { STR_EPOCH } from "velt/lang/hooks/process_statics";

/** `probeText` by role. */
export function digits(x: f64, n: i64): string {
  return hookCall("prebuilt_probe_text", x, n);
}

/** `probeValue` by role. */
export function value(s: string, start: usize, end: usize): f64 {
  return hookCall("prebuilt_probe_value", s, start, end, false);
}

/** `probeValue` by role, negated: a `bool` crosses. */
export function negated(s: string, start: usize, end: usize): f64 {
  return hookCall("prebuilt_probe_value", s, start, end, true);
}

/** `probeEpoch` by role: `STR_EPOCH` as the hook reads it. */
export function epoch(): u64 {
  return hookCall("prebuilt_probe_epoch");
}

/** `STR_EPOCH` as the program reads it. */
export function ownEpoch(): u64 {
  return STR_EPOCH.load();
}

/** Bump `STR_EPOCH` by `n`, as the runtime does. */
export function bump(n: u64): void {
  STR_EPOCH.add(n);
}
"#;

/// A program calling both hooks, the second with a `bool` either way.
const FIRST: &str = r#"import { digits, negated, value } from "velt/zz_prebuilt";

function main() {
  console.log(digits(9876543.5, 4), digits(-42, 9), digits(0, 1));
  const s = "ab12c3d4" + "5";
  console.log(value(s, 2, s.length as usize), value(s, 0, 3), negated(s, 0, 4));
}
"#;
const FIRST_OUT: &str = "9876 -42 0\n12345 1 -12\n";

/// Another program: its own `u8[]`s, classes held in arrays and a sorted array of objects
/// holding strings (whole-program facts that change how `u8[]` and `string` parameters are
/// compiled), then the same hooks.
const SECOND: &str = r#"import { digits, value } from "velt/zz_prebuilt";

class Row {
  name: string;
  bytes: u8[];
  constructor(name: string, bytes: u8[]) {
    this.name = name;
    this.bytes = bytes;
  }
}

function main() {
  const rows: Row[] = [];
  for (let i = 0; i < 5; i++) {
    const b: u8[] = [];
    b.push(i as u8);
    rows.push(new Row(`r${5 - i}`, b));
  }
  rows.sort((a, b) => a.name.localeCompare(b.name));
  let text = "";
  for (const r of rows) {
    text += r.name + r.bytes.length;
  }
  console.log(text, digits(123456, 3), value(text, 0, text.length as usize));
}
"#;
const SECOND_OUT: &str = "r11r21r31r41r51 123 1121314151\n";

/// A program bumping std's process static `STR_EPOCH` and reading it through the hook: the
/// object reads the program's word, which the runtime bumps (`prebuilt.rs` "State").
const EPOCH: &str = r#"import { bump, epoch, ownEpoch } from "velt/zz_prebuilt";

function main() {
  const before = epoch();
  bump(3);
  const after = epoch();
  console.log(after - before, after == ownEpoch());
  bump(1);
  console.log(epoch() - after, epoch() == ownEpoch());
}
"#;
const EPOCH_OUT: &str = "3 true\n1 true\n";

/// A std with `velt/zz_prebuilt` added, in `dir` (made once).
fn std_in(dir: &Path) -> PathBuf {
    let std = dir.join("std");
    if !std.exists() {
        wasm_tools::copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            &std,
        );
        std::fs::create_dir_all(std.join("zz_prebuilt")).unwrap();
        std::fs::write(std.join("zz_prebuilt/index.velt"), PROBE).unwrap();
    }
    std
}

/// `velt <args> <file>` in `dir`, whose `src` is written to `file`, with the copied std, the build
/// cache `dir/cache` and the stats of the std cache; `env` adds variables.
fn velt(dir: &Path, file: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let out = velt_output(dir, file, src, args, env);
    assert!(out.status.success(), "{}", text(&out.stderr));
    out
}

/// [`velt`], whose run may fail.
fn velt_output(dir: &Path, file: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    std::fs::write(dir.join(file), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .arg(file)
        .current_dir(dir)
        .env("VELT_STD", std_in(dir))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        // A build the stamp finds up to date checks nothing: every build here compiles.
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// What the std cache's stats say of the test hooks' module.
fn found(o: &Output) -> &'static str {
    let err = text(&o.stderr);
    if err.contains("prebuilt_probe: object found") {
        "object"
    } else if err.contains("prebuilt_probe: no object") {
        "module"
    } else {
        panic!("no stats of the hooks in\n{err}")
    }
}

const FILL: (&str, &str) = ("VELT_PREBUILT_HOOKS", "fill");

/// Without the object the module is loaded (and, filling, the object stored); with it the program
/// calls the object. Same output, in debug and release builds, and `velt check` takes it too.
#[test]
fn a_prebuilt_hook_calls_its_object_and_loads_its_module_without_one() {
    // Release builds for the default CPU link what debug builds do: a cache each.
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let off = velt(dir, "a.velt", FIRST, mode, &[("VELT_PREBUILT_HOOKS", "0")]);
        assert_eq!(text(&off.stdout), FIRST_OUT);
        assert!(!text(&off.stderr).contains("prebuilt_probe"));
        let filled = velt(dir, "a.velt", FIRST, mode, &[FILL]);
        assert_eq!(
            (found(&filled), text(&filled.stdout).as_str()),
            ("module", FIRST_OUT)
        );
        let served = velt(dir, "a.velt", FIRST, mode, &[]);
        assert_eq!(
            (found(&served), text(&served.stdout).as_str()),
            ("object", FIRST_OUT)
        );
        // The probe's object, std's float printer's (`number_shortest`): the program writes
        // the f64s `value` returns; std's writer's (`out_native`); the string core's (`str_core`),
        // whose copy and drop every program's strings call; and, its first line's first argument a
        // string known only as it runs (a format string, #4542), the formatter's string quoting
        // (`inspect_quote`) and number parsing (`number_parse`); and the start-up check's work
        // (`cpu_found`), which every native program calls.
        let err = text(&served.stderr);
        assert!(err.contains("number_shortest: object found"), "{err}");
        assert!(err.contains("cpu_found: object found"), "{err}");
        assert!(err.contains("prebuilt hooks: 7 objects linked"), "{err}");
        if mode == ["run"] {
            let check = velt(dir, "a.velt", FIRST, &["check"], &[]);
            assert_eq!(found(&check), "object");
        }
    }
}

/// Standard output and standard error, the exit's flush among them, from several threads.
const WRITES: &str = r#"async function main() {
  console.log("one", 2, true);
  process.stdout.write("partial ");
  console.error("err", 4);
  const lines = await Promise.all([1, 2, 3].map(async (i) => {
    console.log("task", i);
    return i;
  }));
  console.log(lines.length);
  process.stdout.write("tail");
  process.exit(0);
}
"#;
const WRITES_OUT: &str = "one 2 true\npartial task 1\ntask 2\ntask 3\n3\ntail";

/// std's writer of stdout and stderr is a prebuilt module (#2196), its buffers private to its
/// object: a program that links the object writes what one compiling the writer does, stdout
/// before stderr, and what an exit finds buffered, in debug and release builds.
#[test]
fn the_writer_s_object_writes_as_its_module_does() {
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "w.velt", WRITES, mode, &[FILL]);
        let err = text(&filled.stderr);
        assert!(err.contains("out_native: no object"), "{err}");
        assert_eq!(text(&filled.stdout), WRITES_OUT);
        let served = velt(dir, "w.velt", WRITES, mode, &[]);
        let err = text(&served.stderr);
        assert!(err.contains("out_native: object found"), "{mode:?}: {err}");
        assert_eq!(text(&served.stdout), WRITES_OUT);
        assert!(err.contains("err 4\n"), "{err}");
    }
}

/// A program with an `RwLock` that writes a byte only inside a `read` callback, and prints an
/// array through the objects: the objects call the writer's hooks by their plain symbols, which
/// such a program lowers only in their checked and read versions of its own.
const LOCKED: &str = r#"function main() {
  const rw = new RwLock<number[]>([1, 2]);
  const seen: number[][] = [];
  rw.read((c) => {
    seen.push(structuredClone(c));
  });
  console.log(seen);
  rw.read((c) => console.log(c.length));
}
"#;

/// A program with a lock set links the objects: the writer's call-outs are defined and exported
/// in their plain versions, in debug and release builds.
#[test]
fn a_program_with_a_lock_set_links_the_objects() {
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "l.velt", LOCKED, mode, &[FILL]);
        assert_eq!(text(&filled.stdout), "[ [ 1, 2 ] ]\n2\n");
        let served = velt(dir, "l.velt", LOCKED, mode, &[]);
        let err = text(&served.stderr);
        assert!(err.contains(": object found"), "{mode:?}: {err}");
        assert_eq!(text(&served.stdout), "[ [ 1, 2 ] ]\n2\n");
    }
}

/// A hook that may panic is one entry point (lowering gives it no instance per call site, as other
/// std code that panics gets): its object is built, and a panic in it reports the hook's own site,
/// as the module loaded in its place does.
#[test]
fn a_hook_that_may_panic_has_an_object_and_reports_its_own_site() {
    let src = r#"import { value } from "velt/zz_prebuilt";

function main() {
  const s = "12";
  console.log(value(s, 0, 2));
  console.log(value(s, 0, 3));
}
"#;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let mut outs = vec![];
    for env in [&[FILL][..], &[]] {
        let o = velt_output(dir, "p.velt", src, &["run", "--release"], env);
        let err = text(&o.stderr);
        let panic = (err.lines())
            .find(|l| l.contains("the end is past the string"))
            .unwrap_or_else(|| panic!("{err}"))
            .to_string();
        assert!(panic.contains("prebuilt_probe.velt:"), "{err}");
        outs.push((found(&o), o.status.code(), text(&o.stdout), panic));
    }
    assert_eq!((outs[0].0, outs[1].0), ("module", "object"), "{outs:#?}");
    assert_eq!(outs[0].1, outs[1].1);
    assert_eq!(outs[0].2, "12\n");
    assert_eq!(outs[0].2, outs[1].2);
    assert_eq!(outs[0].3, outs[1].3);
}

/// Two threads panicking in the object at once: the object calls the program's end of a panic
/// (`prebuilt::calls_out`), whose guard is the program's value per thread, so each thread reports
/// its own panic at most once, after what stdout holds, and the process ends with code 101, as
/// with the module loaded in the object's place.
#[test]
fn two_threads_panicking_in_an_object_end_the_process() {
    let src = r#"import { value } from "velt/zz_prebuilt";
import { workerCount } from "velt/task";

async function hit(s: string): Promise<f64> {
  return value(s, 0, 3);
}

async function main() {
  console.log("before");
  const a = spawn(hit("12"), { worker: workerCount() > 1 ? 1 : 0 });
  const b = spawn(hit("34"), { worker: 0 });
  console.log(await a, await b);
}
"#;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let threads = ("VELT_THREADS", "2");
    let mut found_in = vec![];
    for env in [&[FILL, threads][..], &[threads]] {
        let o = velt_output(dir, "t.velt", src, &["run", "--release"], env);
        let err = text(&o.stderr);
        let reports: Vec<&str> = (err.lines())
            .filter(|l| l.contains("the end is past the string"))
            .collect();
        assert!(matches!(reports.len(), 1 | 2), "{err}");
        assert!(
            reports.iter().all(|l| l.contains("prebuilt_probe.velt:")),
            "{err}"
        );
        assert_eq!(o.status.code(), Some(101), "{err}");
        assert_eq!(text(&o.stdout), "before\n", "{err}");
        found_in.push(found(&o));
    }
    assert_eq!(found_in, ["module", "object"]);
}

/// The object's key holds no program facts: the object stored for one program serves another
/// whose own code changes how `u8[]` and `string` are compiled.
#[test]
fn an_object_built_for_one_program_serves_another() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let filled = velt(dir, "a.velt", FIRST, &["run", "--release"], &[FILL]);
    assert_eq!(found(&filled), "module");
    let other = velt(dir, "b.velt", SECOND, &["run", "--release"], &[]);
    assert_eq!(
        (found(&other), text(&other.stdout).as_str()),
        ("object", SECOND_OUT)
    );
    // The module as a program loads it gives the same.
    let loaded = velt(
        dir,
        "b.velt",
        SECOND,
        &["run", "--release"],
        &[("VELT_PREBUILT_HOOKS", "0")],
    );
    assert_eq!(text(&loaded.stdout), SECOND_OUT);
}

/// A changed std file the object was compiled from makes it stale: the build loads the module
/// (and its result follows the change).
#[test]
fn an_edited_std_file_retires_the_object() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let run: &[&str] = &["run"];
    velt(dir, "a.velt", FIRST, run, &[FILL]);
    // With the build stamp: the std files the object came from are its inputs too.
    let on = ("VELT_BUILD_STAMP", "on");
    let served = velt(dir, "a.velt", FIRST, run, &[on]);
    assert_eq!(found(&served), "object");
    let hooks = std_in(dir).join("lang/hooks/prebuilt_probe.velt");
    let src = std::fs::read_to_string(&hooks).unwrap();
    // Another time, the same contents: the same object.
    let file = std::fs::File::options().write(true).open(&hooks).unwrap();
    let time = file.metadata().unwrap().modified().unwrap();
    file.set_modified(time + std::time::Duration::from_secs(5))
        .unwrap();
    drop(file);
    let touched = velt(dir, "a.velt", FIRST, run, &[]);
    assert_eq!(found(&touched), "object");
    let edited = src.replace(
        "let text = x < 0 ? \"-\" : \"\";",
        "let text = x < 0 ? \"~\" : \"\";",
    );
    assert_ne!(src, edited);
    std::fs::write(&hooks, edited).unwrap();
    let stale = velt(dir, "a.velt", FIRST, run, &[on]);
    assert_eq!(found(&stale), "module");
    assert_eq!(text(&stale.stdout), FIRST_OUT.replace("-42", "~42"));
}

/// `velt cache warm --all` stores the object of every prebuilt hook module, also one no warm-up
/// program calls: a first build of a program calling the hooks finds it, in debug and release,
/// for the default CPU and `--cpu native`.
#[test]
fn cache_warm_stores_every_prebuilt_module() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    warm(dir);
    for mode in [
        &["run"][..],
        &["run", "--release"],
        &["run", "--release", "--cpu", "native"],
    ] {
        let served = velt(dir, "a.velt", FIRST, mode, &[]);
        assert_eq!(
            (found(&served), text(&served.stdout).as_str()),
            ("object", FIRST_OUT),
            "{mode:?}"
        );
    }
}

/// Per native module with prebuilt hooks, a program that runs nothing on the executor, reads no
/// clock and reaches that module's object, and what it prints. An object may need what the
/// program's own code doesn't reach (a process static it imports).
const ALONE: &[(&str, &str, &str)] = &[
    // The start-up check's work, which every native program reaches.
    ("lang_hooks_cpu_found", "console.log(text);", "été\n"),
    (
        "lang_hooks_inspect_layout_text",
        "const a = [1, 2, 3, 4, 5, 6, 7, 8];\n  console.log(a.map((x) => x * 100));",
        "[\n  100, 200, 300,\n  400, 500, 600,\n  700, 800\n]\n",
    ),
    (
        "lang_hooks_inspect_quote",
        "console.log([text]);",
        "[ 'été' ]\n",
    ),
    (
        "lang_hooks_module_blocks",
        "count += 1;\n  console.log(count);",
        "4\n",
    ),
    (
        "lang_hooks_mutex_slow",
        "const m = new Mutex<i32>(1);\n  m.with((v) => {\n    v += 1;\n  });\n  \
         console.log(m.with((v) => v));",
        "2\n",
    ),
    (
        "lang_hooks_mutex_slow",
        "const l = new RwLock<i32>(1);\n  l.write((v) => {\n    v += 1;\n  });\n  \
         console.log(l.read((v) => v));",
        "2\n",
    ),
    (
        "lang_hooks_number_digits",
        "console.log((text.length / 8).toFixed(1));",
        "0.4\n",
    ),
    (
        "lang_hooks_number_parse",
        "console.log(Number([\"0.1234567890\", \"1234567890123\"].join(\"\")) > 0.1);",
        "true\n",
    ),
    (
        "lang_hooks_number_shortest",
        "const xs = [0.1, 2.5];\n  console.log(xs[xs.length - 1]);",
        "2.5\n",
    ),
    ("lang_hooks_out_native", "console.log(text);", "été\n"),
    (
        "lang_hooks_str_core",
        "const kept = [text, text];\n  console.log(kept[1]);",
        "été\n",
    ),
    (
        "lang_hooks_process_argv",
        "console.log(args().length);",
        "0\n",
    ),
    (
        "lang_hooks_str_order",
        "console.log(text < \"z\", text > \"e\");",
        "false true\n",
    ),
    (
        "lang_hooks_cycles",
        "for (let i = 0; i < 5000; i++) {\n    const a = new Ring();\n    a.next = new Ring();\n    \
         a.next.next = a;\n  }\n  console.log(\"rings\");",
        "rings\n",
    ),
    (
        "lang_hooks_weak",
        "const k = { a: 1 };\n  const w = new WeakMap<object, number>();\n  w.set(k, 7);\n  \
         console.log(w.get(k));",
        "7\n",
    ),
    (
        "lang_string_case",
        "console.log(text.toUpperCase());",
        "ÉTÉ\n",
    ),
    (
        "lang_string_fill",
        "console.log(text.padStart(5, \"-\"));",
        "--été\n",
    ),
    (
        "lang_string_join",
        // Kept in a variable: a literal joined in place needs no `join`.
        "const both = [text, text];\n  console.log(both.join(\"-\"));",
        "été-été\n",
    ),
    (
        "lang_string_half_pos",
        "console.log(text.split(\"\").length);",
        "3\n",
    ),
    (
        "lang_string_long_piece",
        "console.log(`${text},b`.split(\",\")[0]);",
        "été\n",
    ),
    (
        "lang_string_positions",
        "console.log(text.charCodeAt(2));",
        "233\n",
    ),
    (
        "lang_string_replace",
        "console.log(text.replaceAll(\"t\", \"-\"));",
        "é-é\n",
    ),
    (
        "lang_string_trim",
        "console.log(` ${text} `.trim());",
        "été\n",
    ),
    (
        "lang_string_two_way",
        "console.log(text.indexOf(\"té\"));",
        "1\n",
    ),
];

/// A program that reaches one module's object links it, and needs nothing else of std.
#[test]
fn a_program_reaching_one_module_links_its_object() {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    let tested = |m: &str| m == "lang_hooks_prebuilt_probe" || ALONE.iter().any(|(t, ..)| *t == m);
    // The executor's object needs others' (tests/prebuilt_executor_native.rs), and programs reach the
    // TLS engine's with it (tests/prebuilt_tls.rs).
    let native = |m: &'static str| {
        let object = prebuilt::object_of(m, false);
        ![prebuilt::EXECUTOR, prebuilt::TLS, prebuilt::REGEX].contains(&object)
            && prebuilt::for_target(object, false, false)
    };
    for h in (HOOKS.iter()).filter(|h| h.prebuilt && native(h.module_entry)) {
        assert!(tested(h.module_entry), "add {} to ALONE", h.module_entry);
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    warm(dir);
    for (n, (module, body, out)) in ALONE.iter().enumerate() {
        let name = module.trim_start_matches("lang_hooks_");
        let name = name.trim_start_matches("lang_string_");
        let import = match *module {
            "lang_hooks_process_argv" => "import { args } from \"velt/process\";\n",
            "lang_hooks_module_blocks" => "let count = Number(\"3\");\n",
            "lang_hooks_cycles" => "class Ring {\n  next: Ring | null = null;\n}\n",
            _ => "",
        };
        let src = format!(
            "{import}function word(): string {{\n  const parts = [\"é\", \"t\", \"é\"];\n  \
             return parts.join(\"\");\n}}\n\
             function main() {{\n  const text = word();\n  {body}\n}}\n"
        );
        let both = *module == "lang_hooks_mutex_slow";
        for mode in [&["run"][..], &["run", "--release"]] {
            if mode.len() > 1 && !both {
                continue;
            }
            let o = velt(dir, &format!("p{n}.velt"), &src, mode, &[]);
            let err = text(&o.stderr);
            let has = format!("/{name}: object found");
            assert!(err.contains(&has), "{module} {mode:?}: {src}{err}");
            assert!(
                err.contains("objects linked"),
                "{module} {mode:?}: {src}{err}"
            );
            assert_eq!(text(&o.stdout), *out, "{module} {mode:?}: {src}");
        }
    }
}

/// `velt cache warm --all` with the copied std and the build cache `dir/cache`.
fn warm(dir: &Path) {
    let share = dir.join("share");
    std::fs::create_dir_all(share.join("warm")).unwrap();
    std::fs::write(
        share.join("warm/hello.velt"),
        "function main() {\n  console.log(\"hi\");\n}\n",
    )
    .unwrap();
    let warm = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["cache", "warm", "--all"])
        .current_dir(dir)
        .env("VELT_UNITS", "off")
        .env("VELT_STD", std_in(dir))
        .env("VELT_SHARE", &share)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS")
        .output()
        .unwrap();
    assert!(warm.status.success(), "{}", text(&warm.stderr));
}

/// An object reading a process static imports the program's word: it sees each bump, in debug and
/// release builds, where a copy of its own would stay at 0.
#[test]
fn an_object_reads_the_programs_process_static() {
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "e.velt", EPOCH, mode, &[FILL]);
        assert_eq!(
            (found(&filled), text(&filled.stdout).as_str()),
            ("module", EPOCH_OUT)
        );
        let served = velt(dir, "e.velt", EPOCH, mode, &[]);
        assert_eq!(
            (found(&served), text(&served.stdout).as_str()),
            ("object", EPOCH_OUT),
            "{mode:?}"
        );
    }
}

/// A program reading `charCodeAt` of non-ASCII heap strings, each freed before the next is built
/// (often at the same address): the translation's cache (std/lang/string/positions.velt, the
/// object of `lang_string_positions`) keeps an entry only under the program's `STR_EPOCH`, which
/// the runtime bumps when such a buffer is freed. Node 22 prints the same.
const CODE_UNITS: &str = r#"function built(piece: string, n: i64): string {
  let s = "";
  for (let i: i64 = 0; i < n; i++) {
    s += piece;
  }
  return s;
}

function readAt(piece: string, n: i64, at: i64): string {
  const s = built(piece, n);
  return `${s.charCodeAt(at)} ${s.charCodeAt(at + 1)} ${s.charCodeAt(at - 1)}`;
}

function main() {
  const out: string[] = [];
  for (let round: i64 = 0; round < 2; round++) {
    out.push(readAt("é日😀a", 100, 250));
    out.push(readAt("😀é日a", 100, 250));
    out.push(readAt("a😀日é", 100, 251));
  }
  console.log(out.join("|"));
}
"#;
const CODE_UNITS_OUT: &str =
    "233 26085 97|55357 56832 97|55357 56832 97|233 26085 97|55357 56832 97|55357 56832 97\n";

/// `charCodeAt` of non-ASCII text calls the object of positions.velt where the cache holds it,
/// with the output of the module loaded, in debug and release builds.
#[test]
fn char_code_at_calls_the_positions_object() {
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "c.velt", CODE_UNITS, mode, &[FILL]);
        assert_eq!(text(&filled.stdout), CODE_UNITS_OUT, "{mode:?}");
        let served = velt(dir, "c.velt", CODE_UNITS, mode, &[]);
        let err = text(&served.stderr);
        assert!(
            err.contains("std/lang/string/positions: object found"),
            "{err}"
        );
        assert_eq!(text(&served.stdout), CODE_UNITS_OUT, "{mode:?}");
    }
}

/// The same kind of program cutting its strings with `slice`, `charAt` and `substring` (#2816):
/// the object's `sliceWide` translates both ends through the same cache, and its cut of a pair's
/// half is a lone surrogate. Node 22 prints the same.
const SLICES: &str = r#"function built(piece: string, n: i64): string {
  let s = "";
  for (let i: i64 = 0; i < n; i++) {
    s += piece;
  }
  return s;
}

function codes(s: string): string {
  const out: string[] = [];
  for (let i = 0; i < s.length; i++) {
    out.push(`${s.charCodeAt(i)}`);
  }
  return out.join(" ");
}

function cut(piece: string, n: i64, at: i64): string {
  const s = built(piece, n);
  return `${codes(s.slice(at, at + 3))} ${codes(s.charAt(at + 1))} ${s.substring(at, 0).length}`;
}

function main() {
  const out: string[] = [];
  for (let round: i64 = 0; round < 2; round++) {
    out.push(cut("é日😀a", 100, 250));
    out.push(cut("😀é日a", 100, 250));
    out.push(cut("a😀日é", 100, 251));
  }
  console.log(out.join("|"));
}
"#;
const SLICES_OUT: &str = "233 26085 55357 26085 250|55357 56832 233 56832 250|55357 56832 26085 56832 251|\
                          233 26085 55357 26085 250|55357 56832 233 56832 250|55357 56832 26085 56832 251\n";

/// `slice` of non-ASCII text calls the object of positions.velt where the cache holds it, with
/// the output of the module loaded, in debug and release builds.
#[test]
fn slice_calls_the_positions_object() {
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "s.velt", SLICES, mode, &[FILL]);
        assert_eq!(text(&filled.stdout), SLICES_OUT, "{mode:?}");
        let served = velt(dir, "s.velt", SLICES, mode, &[]);
        let err = text(&served.stderr);
        assert!(
            err.contains("std/lang/string/positions: object found"),
            "{err}"
        );
        assert_eq!(text(&served.stdout), SLICES_OUT, "{mode:?}");
    }
}

/// An async function loads std/lang/string/positions after `codePointAt` declared its prebuilt
/// hook (`charCodeAtWide`): lowering then calls the module's function, which sema checks (#4215:
/// `charCodeAtWide was left unchecked`). Node prints 233.
#[test]
fn a_module_loaded_after_its_hook_was_declared_is_checked() {
    let src = "async function work(): Promise<void> {}
function main(): void {
  console.log(\"é\".repeat(5).codePointAt(2));
}
main();
";
    for mode in [&["run", "--release"][..], &["run"]] {
        let tmp = test_dir::TestDir::new();
        let dir = tmp.path();
        let filled = velt(dir, "p.velt", src, mode, &[FILL]);
        assert_eq!(text(&filled.stdout), "233\n", "{mode:?}");
        let served = velt(dir, "p.velt", src, mode, &[]);
        assert_eq!(text(&served.stdout), "233\n", "{mode:?}");
    }
}

/// WebAssembly links objects of its own: a native build's don't serve it, so it loads the module
/// (and, filling, stores the object); then it calls the object, std's number printer's too, which
/// call the program's writer and end of a panic. Same output each time, under WASI and on a JS
/// host.
#[test]
fn webassembly_calls_its_own_objects() {
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if wasm_tools::missing_tools(target, runner).is_some() {
            continue;
        }
        wasm_tools::build_runtime(&wasm_tools::root(), target);
        let dir = test_dir::TestDir::new();
        wasm_calls_its_own_objects(dir.path(), target);
    }
}

fn wasm_calls_its_own_objects(dir: &Path, target: &str) {
    let wasm = ["run", "--target", target];
    velt(dir, "a.velt", FIRST, &["run", "--release"], &[FILL]);
    let native_filled = velt(dir, "a.velt", FIRST, &wasm, &[]);
    assert_eq!(
        (found(&native_filled), text(&native_filled.stdout).as_str()),
        ("module", FIRST_OUT)
    );
    let filled = velt(dir, "a.velt", FIRST, &wasm, &[FILL]);
    assert_eq!(
        (found(&filled), text(&filled.stdout).as_str()),
        ("module", FIRST_OUT)
    );
    let served = velt(dir, "a.velt", FIRST, &wasm, &[]);
    assert_eq!(
        (found(&served), text(&served.stdout).as_str()),
        ("object", FIRST_OUT),
        "{target}"
    );
    let err = text(&served.stderr);
    assert!(
        err.contains("number_shortest: object found"),
        "{target}: {err}"
    );
    assert!(err.contains("objects linked"), "{target}: {err}");
}

/// Every object a WebAssembly build may link compiles for its target (`velt cache hooks`, which
/// writes one manifest per object and fails when any doesn't): an object that stops compiling
/// there fails here, not when a build fills the cache and quietly loads the module instead.
#[test]
fn every_webassembly_object_compiles() {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if wasm_tools::missing_tools(target, runner).is_some() {
            continue;
        }
        let host = target == "wasm32-unknown-unknown";
        let mut objects: Vec<&str> = (HOOKS.iter())
            .filter(|h| h.prebuilt && h.module_entry != "lang_hooks_prebuilt_probe")
            .map(|h| prebuilt::object_of(h.module_entry, true))
            .filter(|&o| prebuilt::for_target(o, true, host))
            .collect();
        objects.sort_unstable();
        objects.dedup();
        let tmp = test_dir::TestDir::new();
        let out = tmp.path().join("hooks");
        let made = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["cache", "hooks", "--target", target, "--out"])
            .arg(&out)
            .env(
                "VELT_STD",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            )
            .env("VELT_BUILD_CACHE", "off")
            .output()
            .unwrap();
        assert!(made.status.success(), "{target}: {}", text(&made.stderr));
        for o in &objects {
            let manifest = out.join(target).join(format!("{o}.manifest"));
            assert!(manifest.is_file(), "{target}: no object of {o}");
        }
    }
}

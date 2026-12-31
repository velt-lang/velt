//! std's checking allocator (std/lang/hooks/heap_check.velt): what a build that links a debug
//! runtime allocates with. Run with `VELT_DEBUG_ALLOC=1`, a misused block aborts with its
//! report, byte for byte as the runtime's `DebugAlloc` wrote it; with `VELT_RC_STATS=1`, the
//! program's end reports the block counts. The hooks are std-only, so a golden can't misuse a
//! block: std is copied with a probe module added that exports them, and `velt` uses it through
//! `$VELT_STD` (as heap_hooks.rs does). The runtime these tests link is the profile's own: a debug
//! one under `cargo test`.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

const PROBE: &str = r#"
import {
  addressLoad,
  addressStore,
  identity,
  strDataAddress,
  strWord2,
} from "velt/lang/intrinsics";
import { heapAlloc, heapFree } from "velt/lang/hooks/heap";
import { free as freeBuffer } from "velt/lang/string/buffer_count";

export function alloc(size: u64, align: u64): u64 {
  return heapAlloc(size, align);
}

export function free(p: u64, size: u64, align: u64): void {
  heapFree(p, size, align);
}

/**
 * Changes the byte at `p`, whatever it holds: a freed block is filled with a random address, so
 * a fixed value written there is now and then the one it had, which no check can find.
 */
export function poke(p: u64): void {
  // SAFETY: none: the tests write where they must not.
  unsafe {
    addressStore<u8>(p as usize, addressLoad<u8>(p as usize) ^ 1);
  }
}

/**
 * Frees the buffer of the heap string `s` (ASCII, not a slice: its third word is its capacity)
 * while `s` still names it.
 */
export function freeBufferOf(s: string): void {
  freeBuffer(strDataAddress(s), strWord2(s) as usize, false);
}

/**
 * One release of the counted object `o` too many, as a compiler bug would make it (#657): its
 * count word, the word before the address its identity is, one less.
 */
export function overRelease<T>(o: T): void {
  const p = (identity(o) as usize) - 8;
  // SAFETY: none: the tests take a reference the program still holds.
  unsafe {
    addressStore<u64>(p, addressLoad<u64>(p) - 1);
  }
}

/** Makes the first word of the block at `p` the count of its last reference. */
export function count(p: u64): void {
  // SAFETY: a block of the test's, of a word or more.
  unsafe {
    addressStore<u64>(p as usize, 1);
  }
}

/** A reference to the counted block at `p` (`size` bytes) taken and given up, as compiled code does. */
export function takeAndGive(p: u64, size: u64): void {
  // SAFETY: none: the tests do it to a freed block.
  unsafe {
    addressStore<u64>(p as usize, addressLoad<u64>(p as usize) + 1);
    if (addressLoad<u64>(p as usize) == 1) {
      heapFree(p, size, 8);
    } else {
      addressStore<u64>(p as usize, addressLoad<u64>(p as usize) - 1);
    }
  }
}

/** The word at `p`. */
export function peek(p: u64): u64 {
  // SAFETY: none: the tests read where they must not.
  return unsafe { addressLoad<u64>(p as usize) };
}
"#;

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// The repository's std, or `$VELT_STD` when set (a mutated copy, to see these tests fail), copied
/// into `dir` with the probe module added.
fn probe_std(dir: &test_dir::TestDir) {
    let std = dir.path().join("std");
    let from = std::env::var_os("VELT_STD").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        std::path::PathBuf::from,
    );
    copy_tree(&from, &std);
    std::fs::create_dir_all(std.join("zz_probe")).unwrap();
    std::fs::write(std.join("zz_probe/index.velt"), PROBE).unwrap();
}

/// `velt run <args>` of a `main` whose body is `body`, with the probe std and the variables
/// `vars` (the others unset).
fn run(dir: &test_dir::TestDir, name: &str, body: &str, args: &[&str], vars: &[&str]) -> Output {
    let main = format!(
        "import {{ alloc, count, free, freeBufferOf, peek, poke, takeAndGive }} from \"velt/zz_probe\";\n\
         function main() {{\n  {body}\n  console.log(\"after\");\n}}\n"
    );
    run_source(dir, name, &main, args, vars)
}

/// `velt run <args>` of the program `main`, as `run`.
fn run_source(
    dir: &test_dir::TestDir,
    name: &str,
    main: &str,
    args: &[&str],
    vars: &[&str],
) -> Output {
    let file = format!("{name}.velt");
    std::fs::write(dir.path().join(&file), main).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.arg("run")
        .args(args)
        .arg(&file)
        .env("VELT_STD", dir.path().join("std"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path());
    for v in vars {
        cmd.env(v, "1");
    }
    cmd.output().unwrap()
}

/// The `velt debug-alloc:` line of `stderr`.
fn report(stderr: &str) -> Option<&str> {
    stderr.lines().find(|l| l.starts_with("velt debug-alloc: "))
}

/// Is `text` `0x` and hex digits as Rust's `{:#x}` writes an address: lowercase, no padding?
fn hex(text: &str) -> bool {
    text.strip_prefix("0x").is_some_and(|h| {
        !h.is_empty()
            && (h == "0" || !h.starts_with('0'))
            && h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// `body` aborts under `VELT_DEBUG_ALLOC=1` (built with `args`) with the report
/// `velt debug-alloc: <what> (block 0x…, size <size>)`, before the line after it.
fn aborts(dir: &test_dir::TestDir, name: &str, args: &[&str], body: &str, what: &str, size: u64) {
    let out = run(dir, name, body, args, &["VELT_DEBUG_ALLOC"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{name}: {stderr}");
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("after"),
        "{name}: ran on"
    );
    let line = report(&stderr).unwrap_or_else(|| panic!("{name}: no report in\n{stderr}"));
    let rest = (line.strip_prefix(&format!("velt debug-alloc: {what} (block ")))
        .unwrap_or_else(|| panic!("{name}: {line}"));
    let (at, tail) = rest
        .split_once(", ")
        .unwrap_or_else(|| panic!("{name}: {line}"));
    assert!(hex(at), "{name}: {line}");
    assert_eq!(tail, format!("size {size})"), "{name}: {line}");
}

/// Each misuse of a block aborts with the runtime's report of it, debug and release.
#[test]
fn each_misuse_aborts_with_its_report() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    for args in [&[][..], &["--release"][..]] {
        let mode = if args.is_empty() { "debug" } else { "release" };
        let cases = [
            (
                "double",
                "const p = alloc(24, 8);\n  free(p, 24, 8);\n  free(p, 24, 8);",
                "double free",
                24,
            ),
            (
                // Balanced, so no word of the block tells: its count starts at 0 then.
                "taken_again",
                "const p = alloc(24, 8);\n  count(p);\n  free(p, 24, 8);\n  takeAndGive(p, 24);",
                "double free",
                24,
            ),
            (
                "not_here",
                "const p = alloc(64, 8);\n  free(p + 32, 16, 8);",
                "free of a block that was not allocated here, or its header was overwritten \
                 (buffer underflow)",
                16,
            ),
            (
                // The size it was allocated with is the one reported.
                "size",
                "const p = alloc(24, 8);\n  free(p, 16, 8);",
                "freed with a different size than it was allocated with",
                24,
            ),
            (
                // Over 16-aligned, the canaries before the header.
                "underflow",
                "const p = alloc(24, 32);\n  poke(p - 20);\n  free(p, 24, 32);",
                "buffer underflow: the bytes before the block were overwritten",
                24,
            ),
            (
                "overflow",
                "const p = alloc(24, 8);\n  poke(p + 24);\n  free(p, 24, 8);",
                "buffer overflow: the bytes after the block were overwritten",
                24,
            ),
            (
                // Found when the block leaves the quarantine (16,384 blocks later).
                "evicted",
                "const p = alloc(24, 8);\n  free(p, 24, 8);\n  poke(p + 3);\n  \
                 for (let i = 0; i < 16400; i++) {\n    free(alloc(24, 8), 24, 8);\n  }",
                "write after free: a freed block was modified",
                24,
            ),
        ];
        for (name, body, what, size) in cases {
            aborts(&dir, &format!("{name}_{mode}"), args, body, what, size);
        }
    }
}

/// A write into a block still in the quarantine is found when the program ends: at the end of
/// `main`, and at `process.exit` (the runtime's exit).
#[test]
fn a_write_after_free_is_found_at_the_end() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let modified = "write after free: a freed block was modified";
    let body = "const p = alloc(40, 8);\n  free(p, 40, 8);\n  poke(p + 3);";
    for (name, tail) in [("at_end", ""), ("at_exit", "\n  process.exit(3);")] {
        let body = format!("{body}{tail}");
        let out = run(&dir, name, &body, &[], &["VELT_DEBUG_ALLOC"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{name}: {stderr}");
        let line = report(&stderr).unwrap_or_else(|| panic!("{name}: no report in\n{stderr}"));
        assert!(
            line.starts_with(&format!("velt debug-alloc: {modified} (block 0x")),
            "{line}"
        );
        assert!(line.ends_with(", size 40)"), "{line}");
    }
}

/// One release of an object too many (#657's shape, #662): balanced block counts can't show it,
/// since the block is freed once, too early. The holder's last release then lowers the count word
/// of the freed block, which the checking allocator reports, debug and release; the golden
/// harness fails a run on that report (golden_checks `alloc_report`).
#[test]
fn a_release_too_many_is_reported() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let main = "import { overRelease } from \"velt/zz_probe\";\n\
                class Box {\n  n: number = 1;\n}\n\
                function main() {\n  const a = new Box();\n  const b = a;\n  \
                overRelease(a);\n  console.log(\"held\", a.n, b.n);\n}\n\
                main();\n";
    for args in [&[][..], &["--release"][..]] {
        let name = format!("over_release{}", args.len());
        let out = run_source(
            &dir,
            &name,
            main,
            args,
            &["VELT_DEBUG_ALLOC", "VELT_RC_STATS"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{name}: {stderr}");
        // The counts balance: only the allocator's report shows it.
        assert!(stderr.contains("blocks=1/1"), "{name}: {stderr}");
        let line = report(&stderr).unwrap_or_else(|| panic!("{name}: no report in\n{stderr}"));
        assert!(
            line.starts_with("velt debug-alloc: write after free: a freed block was modified"),
            "{name}: {line}"
        );
    }
}

/// A pointer read from a freed block points into the guard's range, which nobody can access:
/// following it is reported where it happens (#872).
#[test]
fn following_a_pointer_from_a_freed_block_is_reported() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let body = "const p = alloc(8, 8);\n  free(p, 8, 8);\n  console.log(peek(peek(p) + 16));";
    let out = run(&dir, "followed", body, &[], &["VELT_DEBUG_ALLOC"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    let line = report(&stderr).unwrap_or_else(|| panic!("no report in\n{stderr}"));
    let at = (line.strip_prefix(
        "velt debug-alloc: use after free: followed a pointer read from a freed block (address ",
    ))
    .and_then(|r| r.strip_suffix(')'))
    .unwrap_or_else(|| panic!("{line}"));
    assert!(hex(at), "{line}");
}

/// A copy of a string whose buffer was freed reads the poison as its count: the retain reports it
/// (std/lang/hooks/heap_check.velt).
#[test]
fn a_string_whose_buffer_was_freed_is_reported() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let body = "const s = \"ab\".repeat(50);\n  freeBufferOf(s);\n  const a = [s, s];\n  \
                console.log(a.length, s.length);";
    for args in [&[][..], &["--release"][..]] {
        let out = run(&dir, "freed_string", body, args, &["VELT_DEBUG_ALLOC"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?}: {stderr}");
        let line = report(&stderr).unwrap_or_else(|| panic!("{args:?}: no report in\n{stderr}"));
        let at = (line.strip_prefix(
            "velt debug-alloc: use after free: a string whose buffer was freed (address ",
        ))
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{line}"));
        assert!(hex(at), "{line}");
    }
}

/// Without the variables nothing is checked, counted or reported: a block freed with another
/// size is mimalloc's to free.
#[test]
fn without_the_variables_nothing_is_checked() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let body = "const p = alloc(24, 8);\n  free(p, 16, 8);";
    let out = run(&dir, "unchecked", body, &[], &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "after\n");
    assert!(
        !stderr.contains("velt debug-alloc") && !stderr.contains("rc stats"),
        "{stderr}"
    );
}

/// The counts of `rc stats:` (`VELT_RC_STATS=1`): every block made and freed, so one left
/// unfreed shows, at the end of `main` and at `process.exit`; with the checks on too.
#[test]
fn the_counters_report_the_blocks() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let line = |out: &Output| {
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let found = stderr.lines().find(|l| l.starts_with("rc stats: retain="));
        let line = found
            .unwrap_or_else(|| panic!("no report in\n{stderr}"))
            .to_string();
        let blocks = (line.strip_prefix("rc stats: retain=0 release=0 alloc=0 free=0 blocks="))
            .unwrap_or_else(|| panic!("{line}"));
        let (a, f) = blocks.split_once('/').unwrap_or_else(|| panic!("{line}"));
        (a.parse::<u64>().unwrap(), f.parse::<u64>().unwrap())
    };
    let leaky = "for (let i = 0; i < 10; i++) {\n    free(alloc(24, 8), 24, 8);\n  }\n  \
                 poke(alloc(24, 8));";
    for vars in [
        &["VELT_RC_STATS"][..],
        &["VELT_RC_STATS", "VELT_DEBUG_ALLOC"][..],
    ] {
        for args in [&[][..], &["--release"][..]] {
            let out = run(&dir, "leaky", leaky, args, vars);
            assert!(out.status.success(), "{:?}", out);
            let (a, f) = line(&out);
            assert!(a >= 11 && a == f + 1, "{a}/{f} {vars:?} {args:?}");
        }
        let exits = format!("{leaky}\n  process.exit(0);");
        let out = run(&dir, "exits", &exits, &[], vars);
        let (a, f) = line(&out);
        assert!(a >= 11 && a == f + 1, "{a}/{f} at exit");
        let out = run(&dir, "balanced", "free(alloc(24, 8), 24, 8);", &[], vars);
        let (a, f) = line(&out);
        assert!(a >= 1 && a == f, "{a}/{f} balanced");
    }
}

/// A debug build links std functions compiled once, from the build cache (`velt cache warm`'s
/// objects, `VELT_STD_OBJECT_FILL`): their blocks come from the program's allocator too, through
/// the hooks they declare, so the program frees them, checks and counts them. An object that
/// called the runtime's allocator instead would not link. `process.exit` reports there as at the end
/// of `main`: std's own function that ends the process is one of those linked.
#[test]
fn served_std_functions_allocate_from_the_programs_heap() {
    if std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipped: no clang to fill the build cache with");
        return;
    }
    let dir = test_dir::TestDir::new();
    let source = |end: &str| {
        let main = "function main() {\n  const parts: string[] = [];\n  \
                for (let i = 0; i < 2000; i++) {\n    parts.push(`n${i}`.padStart(12, \"-\"));\n  }\n  \
                const text = parts.join(\",\");\n  console.log(text.split(\",\").length, text.length);\n";
        std::fs::write(dir.path().join("served.velt"), format!("{main}{end}}}\n")).unwrap();
    };
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let velt = |args: &[&str], vars: &[(&str, &str)]| {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args)
            .env("VELT_STD", &std)
            .env("VELT_BUILD_CACHE", dir.path().join("cache"))
            .env("VELT_STD_OBJECT_FILL", "1")
            .env_remove("VELT_RC_STATS")
            .env_remove("VELT_DEBUG_ALLOC")
            .current_dir(dir.path());
        for (k, v) in vars {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    };
    let exe = dir
        .path()
        .join(format!("served{}", std::env::consts::EXE_SUFFIX));
    for end in ["", "  process.exit(0);\n"] {
        source(end);
        let built = velt(&["build", "served.velt", "-o", exe.to_str().unwrap()], &[]);
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let stats = [("VELT_STD_OBJECT_STATS", "1")];
        let linked = velt(
            &["build", "served.velt", "-o", exe.to_str().unwrap()],
            &stats,
        );
        let said = String::from_utf8_lossy(&linked.stderr);
        assert!(
            said.contains("std cache: links"),
            "no std function served:\n{said}"
        );
        let ran = no_window::command(&exe)
            .env("VELT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{stderr}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "2000 25999\n");
        let line = (stderr.lines())
            .find(|l| l.starts_with("rc stats: retain="))
            .unwrap_or_default();
        let blocks = line
            .split_once("blocks=")
            .map(|(_, b)| b)
            .unwrap_or_default();
        let (a, f) = blocks.split_once('/').unwrap_or(("0", "1"));
        // What the frames hold at `process.exit` stays, as in Node.
        assert!(a == f || !end.is_empty(), "{stderr}");
        assert!(a.parse::<u64>().unwrap() > 0, "{stderr}");
    }
}

/// What a debug build with std functions from the build cache (as the test above) finds of a misused
/// block is what one that compiles all of std finds: `velt cache warm` fills a user's cache, and
/// the other tests here build without one.
#[test]
fn misuses_are_reported_with_std_functions_from_the_cache() {
    if std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipped: no clang to fill the build cache with");
        return;
    }
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    // The body, the start of its report ("" for none), and the blocks it leaves unfreed (`None`
    // where the report comes before the program ends, and no count follows it).
    let cases: [(&str, &str, &str, Option<u64>); 8] = [
        (
            "double",
            "const p = alloc(24, 8);\n  free(p, 24, 8);\n  free(p, 24, 8);",
            "double free (block 0x",
            None,
        ),
        (
            "size",
            "const p = alloc(24, 8);\n  free(p, 16, 8);",
            "freed with a different size than it was allocated with (block 0x",
            None,
        ),
        (
            "overflow",
            "const p = alloc(24, 8);\n  poke(p + 24);\n  free(p, 24, 8);",
            "buffer overflow: the bytes after the block were overwritten (block 0x",
            None,
        ),
        (
            "at_end",
            "const p = alloc(40, 8);\n  free(p, 40, 8);\n  poke(p + 3);",
            "write after free: a freed block was modified (block 0x",
            Some(0),
        ),
        (
            "followed",
            "const p = alloc(8, 8);\n  free(p, 8, 8);\n  console.log(peek(peek(p) + 16));",
            "use after free: followed a pointer read from a freed block (address 0x",
            None,
        ),
        (
            "freed_string",
            "const s = \"ab\".repeat(50);\n  freeBufferOf(s);\n  const a = [s, s];\n  \
             console.log(a.length, s.length);",
            "use after free: a string whose buffer was freed (address 0x",
            None,
        ),
        (
            "over_release",
            "const a = new Box();\n  const b = a;\n  overRelease(a);\n  console.log(a.n, b.n);",
            "write after free: a freed block was modified (block 0x",
            Some(0),
        ),
        ("leak", "poke(alloc(24, 8));", "", Some(1)),
    ];
    for (name, body, what, unfreed) in cases {
        let main = format!(
            "import {{ alloc, free, freeBufferOf, overRelease, peek, poke }} from \"velt/zz_probe\";\n\
             class Box {{\n  n: number = 1;\n}}\n\
             function main() {{\n  {body}\n  console.log(\"after\");\n}}\nmain();\n"
        );
        std::fs::write(dir.path().join(format!("{name}.velt")), main).unwrap();
        let exe = dir
            .path()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let build = || {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["build", &format!("{name}.velt"), "-o"])
                .arg(&exe)
                .env("VELT_STD", dir.path().join("std"))
                .env("VELT_BUILD_CACHE", dir.path().join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_STD_OBJECT_FILL", "1")
                .env("VELT_STD_OBJECT_STATS", "1")
                .env_remove("VELT_RC_STATS")
                .env_remove("VELT_DEBUG_ALLOC")
                .current_dir(dir.path())
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{name}: {said}");
            said
        };
        // The first build stores what the cache lacks, the second links it.
        build();
        let said = build();
        // What frees nothing links no `heapFree`.
        let frees = unfreed != Some(1);
        for hook in ["P4heapN9heapAlloc", "P4heapN8heapFree"]
            .into_iter()
            .take(1 + usize::from(frees))
        {
            assert!(
                (said.lines()).any(|l| l.contains("std cache: links") && l.contains(hook)),
                "{name}: {hook} is not from the cache:\n{said}"
            );
        }
        let ran = no_window::command(&exe)
            .env("VELT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&ran.stderr);
        let line = report(&stderr);
        assert_eq!(ran.status.success(), what.is_empty(), "{name}: {stderr}");
        assert_eq!(line.is_some(), !what.is_empty(), "{name}: {stderr}");
        if let Some(line) = line {
            assert!(
                line.starts_with(&format!("velt debug-alloc: {what}")),
                "{name}: {line}"
            );
        }
        let counts = (stderr.lines())
            .find(|l| l.starts_with("rc stats: retain="))
            .and_then(|l| l.split_once("blocks="))
            .and_then(|(_, b)| b.split_once('/'))
            .map(|(a, f)| a.parse::<u64>().unwrap() - f.parse::<u64>().unwrap());
        assert_eq!(counts, unfreed, "{name}: {stderr}");
    }
}

/// A program reports what is left of its heap however it ends, also where the exit and the report
/// are linked from the build cache: `process.exit` and a panic, as the end of `main`.
#[test]
fn every_end_reports_the_heap_with_linked_std_functions() {
    if std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipped: no clang to fill the build cache with");
        return;
    }
    let dir = test_dir::TestDir::new();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let ends = [
        ("exits", "process.exit(0);"),
        ("stops", "panic(\"stop\");"),
        ("returns", ""),
    ];
    for (name, end) in ends {
        let file = format!("{name}.velt");
        let main = format!("function main() {{\n  console.log(\"hi\");\n  {end}\n}}\n");
        std::fs::write(dir.path().join(&file), main).unwrap();
        let build = |vars: &[(&str, &str)]| {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["build", &file, "-o", name])
                .env("VELT_STD", &std)
                .env("VELT_BUILD_CACHE", dir.path().join("cache"))
                .envs(vars.iter().copied())
                .current_dir(dir.path())
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{said}");
            said
        };
        build(&[("VELT_STD_OBJECT_FILL", "1")]);
        let said = build(&[("VELT_STD_OBJECT_STATS", "1"), ("VELT_BUILD_STAMP", "off")]);
        assert!(said.contains("heapExit"), "not linked: {said}");
        let exe = dir.path().join(name);
        let out = no_window::command(exe.with_extension(std::env::consts::EXE_EXTENSION))
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            said.matches("rc stats: retain=").count(),
            1,
            "{name}: {said}"
        );
    }
}

/// The same of a release build, which links of the stored objects those it calls and those they call:
/// the exits of a panic and of an allocation that fails, each in an object of its own, call the
/// report's, though nothing in the program does.
#[test]
fn a_release_build_links_the_report_the_objects_it_links_call() {
    if std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipped: no clang to compile std's functions with");
        return;
    }
    let dir = test_dir::TestDir::new();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let ends = [
        ("stops", "panic(\"stop\");", "stop"),
        (
            "fails",
            "new Uint8Array(2 ** 47);",
            "panic: memory allocation of 140737488355328 bytes failed",
        ),
        ("returns", "", ""),
    ];
    for (name, end, says) in ends {
        let file = format!("{name}.velt");
        let main = format!("function main() {{\n  console.log(\"hi\");\n  {end}\n}}\n");
        std::fs::write(dir.path().join(&file), main).unwrap();
        let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", &file, "--release", "-o", name])
            .env("VELT_STD", &std)
            .env("VELT_BUILD_CACHE", dir.path().join("cache"))
            .env("VELT_STD_OBJECT", "1")
            .env("VELT_STD_OBJECT_MIN_MISSES", "0")
            .env("VELT_STD_OBJECT_STATS", "1")
            // As objects of their own, not from the prebuilt modules'.
            .env("VELT_PREBUILT_HOOKS", "0")
            .current_dir(dir.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{name}: {said}");
        assert!(said.contains("heapExit"), "not linked: {said}");
        let exe = dir.path().join(name);
        let out = no_window::command(exe.with_extension(std::env::consts::EXE_EXTENSION))
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(says), "{name}: {said}");
        assert_eq!(
            said.matches("rc stats: retain=").count(),
            1,
            "{name}: {said}"
        );
    }
}

//! Std's unit kept on disk (`VELT_UNITS_DISK`): which checks load it, which refuse it, and that
//! every program saves the same.

use super::{check_in, error_lines, no_window, test_dir, PROGRAM};

/// `velt check` of `src` with std as a unit of its own kept on disk in `disk`.
fn check_on_disk(disk: &std::path::Path, src: &str) -> std::process::Output {
    check_on_disk_with(disk, src, &[])
}

/// [`check_on_disk`] with more of the environment set (`env`: name, value).
fn check_on_disk_with(
    disk: &std::path::Path,
    src: &str,
    env: &[(&str, &std::path::Path)],
) -> std::process::Output {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env_remove("VELT_UNITS_FREEZE");
    for (name, value) in env {
        cmd.env(name, value);
    }
    cmd.output().unwrap()
}

/// What a check said about std's unit on disk: `Some(true)` loaded, `Some(false)` refused,
/// `None` when it read none.
fn from_disk(o: &std::process::Output) -> Option<bool> {
    let said = String::from_utf8_lossy(&o.stderr);
    match () {
        _ if said.contains("std's unit loaded from disk") => Some(true),
        _ if said.contains("std's unit refused from disk") => Some(false),
        _ => None,
    }
}

/// A program that changes what std's stage makes of std (it augments a std interface) neither
/// loads std's unit from disk nor keeps the one its check made (`units::disk`): a unit made
/// with the augmentation would accept the next program's use of the added field, and one made
/// without it would refuse this program's. Both check as by a whole-program check, in either
/// order.
#[test]
fn a_program_that_changes_std_neither_loads_nor_keeps_std_s_unit() {
    let plain = r#"
import type { DecompressOptions } from "velt/compress";
export function f(s: DecompressOptions): number {
  return s.probeExt ?? 0;
}
function main() {
  console.log("x");
}
"#;
    let block =
        "declare module \"velt/compress\" {\n  interface DecompressOptions {\n    probeExt?: number;\n  }\n}\n";
    let augmenting = plain.replacen("export function", &format!("{block}export function"), 1);
    let whole = check_in(None, &augmenting);
    let said = String::from_utf8_lossy(&whole.stderr).to_string();
    assert!(whole.status.success(), "{said}");
    let refused = error_lines(&check_in(None, plain));
    assert!(
        refused.iter().any(|l| l.contains("probeExt")),
        "{refused:?}"
    );

    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    // The augmenting program first: nothing is kept.
    let first = check_on_disk(&disk, &augmenting);
    assert!(first.status.success());
    assert_eq!(
        units_in(&disk).len(),
        0,
        "a unit made under an augmentation was kept"
    );
    // The plain program makes and keeps std's unit, and is refused.
    let second = check_on_disk(&disk, plain);
    assert_eq!(refused, error_lines(&second));
    assert_eq!(units_in(&disk).len(), 1);
    // The augmenting program does not load it.
    let third = check_on_disk(&disk, &augmenting);
    let said = String::from_utf8_lossy(&third.stderr).to_string();
    assert_eq!(from_disk(&third), None, "{said}");
    assert!(third.status.success(), "{said}");
    // The plain program loads it, and is still refused.
    let fourth = check_on_disk(&disk, plain);
    assert_eq!(from_disk(&fourth), Some(true));
    assert_eq!(refused, error_lines(&fourth));
}

/// A program with an `any`, whose printing makes std's generator write code for std's own
/// declarations.
const ANY_PROGRAM: &str = r#"
const c = new AbortController();
c.abort("why");
const reason = c.signal.reason;
console.log(reason, typeof reason);
console.log(reason instanceof Error ? "error" : "other");
"#;

/// std's unit holds std's own modules only: the module generated for std's declarations
/// (`<generated>/std/encoding/json/generated/1`), which a check is handed once an earlier one
/// made it, is the program's. So the unit a check makes with a warm build cache serves the
/// checks after it: they are handed the same module apart, which no unit holds.
#[test]
fn std_s_unit_on_disk_does_not_depend_on_the_build_cache() {
    let dir = test_dir::TestDir::new();
    let (disk, cache) = (dir.path().join("units"), dir.path().join("cache"));
    // One program file throughout: what a check generated is offered to the next check of the
    // same program.
    let src = test_dir::TestDir::new();
    std::fs::write(src.path().join("main.velt"), ANY_PROGRAM).unwrap();
    let check = |disk: Option<&std::path::Path>| {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["check", "main.velt"])
            .current_dir(src.path())
            .env("VELT_UNITS", "2")
            .env("VELT_BUILD_CACHE", &cache)
            .env_remove("VELT_UNITS_FREEZE");
        match disk {
            Some(d) => cmd.env("VELT_UNITS_DISK", d).env("VELT_UNITS_MAKE", "1"),
            None => cmd.env_remove("VELT_UNITS_DISK"),
        };
        cmd.output().unwrap()
    };
    // A check without the unit on disk warms the build cache with what it generated.
    assert!(check(None).status.success());
    let first = check(Some(&disk));
    let said = String::from_utf8_lossy(&first.stderr).to_string();
    assert!(first.status.success(), "{said}");
    assert_eq!(from_disk(&first), None, "{said}");
    for run in 2..=3 {
        let next = check(Some(&disk));
        let said = String::from_utf8_lossy(&next.stderr).to_string();
        assert!(next.status.success(), "run {run}:\n{said}");
        assert_eq!(from_disk(&next), Some(true), "run {run}:\n{said}");
    }
    assert_eq!(units_in(&disk).len(), 1);
}

/// A changed std is another unit: the key std's unit is kept under covers std's sources, so a
/// check after an edit of one std file reads no unit, checks std again and keeps a second one.
#[test]
fn a_changed_std_does_not_load_the_unit_of_the_std_before() {
    let dir = test_dir::TestDir::new();
    let (disk, std) = (dir.path().join("units"), dir.path().join("std"));
    let repo_std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    copy_dir(&repo_std, &std);
    let env = [("VELT_STD", std.as_path())];
    let ok = "function main() {\n  console.log(\"hi\");\n}\n";
    let first = check_on_disk_with(&disk, ok, &env);
    let said = String::from_utf8_lossy(&first.stderr).to_string();
    assert!(first.status.success(), "{said}");
    assert_eq!(from_disk(&check_on_disk_with(&disk, ok, &env)), Some(true));
    let file = std.join("fs/index.velt");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n// edited\n");
    std::fs::write(&file, text).unwrap();
    let after = check_on_disk_with(&disk, ok, &env);
    let said = String::from_utf8_lossy(&after.stderr).to_string();
    assert!(after.status.success(), "{said}");
    assert_eq!(from_disk(&after), None, "{said}");
    assert_eq!(units_in(&disk).len(), 2);
}

/// Copy the directory `from` to `to`, with everything in it.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_dir(&entry.path(), &target),
            false => {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
}

/// The units kept in `disk`.
fn units_in(disk: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out: Vec<_> = (std::fs::read_dir(disk).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "unit"))
        .collect();
    out.sort();
    out
}

/// std's unit kept on disk (`VELT_UNITS_DISK`) by one program's check serves another's: it
/// is loaded instead of checking std, and the program is refused with the errors of a
/// whole-program check. A damaged unit is refused (its checksum), std is checked again, and the
/// unit is saved again.
#[test]
fn std_s_unit_on_disk_serves_another_program() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let first = check_on_disk(&disk, PROGRAM);
    let said = String::from_utf8_lossy(&first.stderr).to_string();
    assert!(first.status.success(), "{said}");
    assert!(
        !said.contains("from disk"),
        "nothing was on disk yet:\n{said}"
    );
    let saved = units_in(&disk);
    assert_eq!(saved.len(), 1, "std's unit was saved: {saved:?}");
    let bad = "function main() {\n  const n: number = \"text\";\n  console.log(n);\n}\n";
    let whole = check_in(None, bad);
    assert!(!whole.status.success());
    let second = check_on_disk(&disk, bad);
    let said = String::from_utf8_lossy(&second.stderr).to_string();
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert_eq!(whole.status.code(), second.status.code());
    assert_eq!(error_lines(&whole), error_lines(&second));
    // A byte of the unit changed: refused, std checked again, and the unit saved again.
    let mut bytes = std::fs::read(&saved[0]).unwrap();
    let first_bytes = bytes.clone();
    let at = bytes.len() / 2;
    bytes[at] ^= 0x5a;
    std::fs::write(&saved[0], &bytes).unwrap();
    let third = check_on_disk(&disk, bad);
    let said = String::from_utf8_lossy(&third.stderr).to_string();
    assert!(said.contains("std's unit refused from disk"), "{said}");
    assert_eq!(error_lines(&whole), error_lines(&third));
    // The unit saved again is the one this check made (of `bad`): the first one, whatever
    // program saved it (#3907).
    let again = std::fs::read(&saved[0]).unwrap();
    assert!(again != bytes, "the damaged unit was not saved again");
    assert!(again == first_bytes, "another program saved another unit");
    let fourth = check_on_disk(&disk, bad);
    let said = String::from_utf8_lossy(&fourth.stderr).to_string();
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert_eq!(error_lines(&whole), error_lines(&fourth));
}

/// A vector's `/` and `*` throw nothing: the `RangeError` of `BigInt`'s is none of theirs where the
/// program doesn't load `velt/ops`, whose `Div` and `Mul` both implement in std's unit, which has
/// every module. Correct code was refused, by a unit made in the same process and by one on disk.
#[test]
fn a_vector_s_operators_throw_nothing_with_std_s_unit() {
    let src = r#"import { gpu, gpuCode, GpuCode, vec2f, Vec2f, vec2i, vec4f, WritableTexture2D } from "velt/gpu";

function split(f: f32): Vec2f {
  const sum = vec2f(1.0 - f, f);
  return (sum / 4.0) * 2.0;
}

// std's own calls of the operators.
function thrown_back(v: Vec2f): Vec2f throws never {
  return v.normalize().reflect(vec2f(0, 1));
}

@gpu
function all(into: WritableTexture2D): void {
  const s = thrown_back(split(0.5));
  into.store(vec2i(0, 0), vec4f(s.x, s.y, 0.0, 1.0));
}

const ALL: GpuCode<(into: WritableTexture2D) => void> = gpuCode(all);
console.log(ALL.items.length > 0);
"#;
    // Beside it, a division that does throw.
    let big = format!(
        "{src}const over = (n: bigint, m: bigint): bigint => n / m;\n\
         console.log(over(BigInt(6), BigInt(3)));\n"
    );
    for src in [src, &big] {
        let whole = check_in(None, src);
        assert!(whole.status.success(), "{:?}", error_lines(&whole));
        let dir = test_dir::TestDir::new();
        let disk = dir.path().join("units");
        for loaded in [None, Some(true)] {
            let o = check_on_disk(&disk, src);
            assert_eq!(from_disk(&o), loaded);
            let said = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "unit from disk {loaded:?}:\n{said}");
        }
    }
}

/// std's unit on disk is the same for every program under one key (#3907): not numbered in the
/// order the program's imports, or `JSON.parse<T>` of a type of its own, load std's modules, nor
/// its maps sorted by the ids the session gave std's files in that order.
#[test]
fn std_s_unit_on_disk_is_the_same_whatever_program_saved_it() {
    let programs = [
        "function main() {\n  console.log(\"hi\");\n}\n",
        "type Point = { x: number; y: number };\nfunction main() {\n  const p = JSON.parse<Point>(`{\"x\":1,\"y\":2}`);\n  console.log(p.x + p.y);\n}\n",
        "import { sha256Hex } from \"velt/crypto\";\nfunction main() {\n  console.log(sha256Hex(\"a\"));\n}\n",
    ];
    let dir = test_dir::TestDir::new();
    let units: Vec<(String, Vec<u8>)> = (programs.iter().enumerate())
        .map(|(i, src)| {
            let disk = dir.path().join(format!("units{i}"));
            let out = check_on_disk(&disk, src);
            let said = String::from_utf8_lossy(&out.stderr).to_string();
            assert!(out.status.success(), "program {i}:\n{said}");
            let saved = units_in(&disk);
            assert_eq!(saved.len(), 1, "program {i}: {saved:?}");
            let name = saved[0].file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read(&saved[0]).unwrap())
        })
        .collect();
    for (i, (name, bytes)) in units.iter().enumerate().skip(1) {
        assert_eq!(name, &units[0].0, "program {i}: another key");
        assert!(bytes == &units[0].1, "program {i} saved another std unit");
    }
}

/// A unit from disk has no source of std's constructors: what one calls on `this`, which a class of the
/// program may override, is kept in the unit (`Summaries::ctor_calls`), so a field read before it has a
/// value reads as `undefined` by it too.
#[test]
fn a_unit_from_disk_knows_what_std_s_constructors_call() {
    const SRC: &str = r#"
class Failed extends Error {
  code = 1;
}
class Noted extends Map<string, number> {
  seen: string[] = [];
  override set(k: string, v: number): this {
    console.log(k, this.seen === undefined);
    return super.set(k, v);
  }
}
new Noted([["a", 1]]).set("b", 2);
console.log(new Failed("m").message);
"#;
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    for loaded in [None, Some(true)] {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["run", "main.velt"])
            .current_dir(dir.path())
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", &disk)
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_STAMP", "off")
            .env_remove("VELT_UNITS_FREEZE");
        let ran = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(from_disk(&ran), loaded, "{said}");
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            "a true\nb false\nm\n",
            "{said}"
        );
    }
}

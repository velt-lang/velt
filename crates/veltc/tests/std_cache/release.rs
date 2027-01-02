//! Release builds and std's functions marked `@noInline` (`VELT_STD_OBJECT=noinline`), and what a
//! release build takes from the cache by default.

use super::*;

/// A program reaching std functions marked `@noInline`: number formatting (`pushF64`,
/// `f64Text`, `fixedText`), beside URL code, which has none.
const NO_INLINE_PROGRAM: &str = "function main() {
  const x = process.argv.length * 1.5;
  console.log(`x=${x}`, x / 7, (x * 1000).toFixed(3));
  const u = new URL(\"https://example.com:8080/a/b/../c?q=1\");
  console.log(u.href, u.port);
}
";
const NO_INLINE_OUTPUT: &str =
    "x=3 0.42857142857142855 3000.000\nhttps://example.com:8080/a/c?q=1 8080\n";

/// A release build serving the `@noInline` functions (`VELT_STD_OBJECT=noinline`, unless `extra`
/// says otherwise), in `dir`, to `out`.
fn release_no_inline(
    dir: &Path,
    file: &str,
    out: &str,
    cache: &Path,
    extra: &[(&str, &str)],
) -> Output {
    let mut cmd = debug_command(dir, file, out, cache);
    cmd.arg("--release").env("VELT_STD_OBJECT", "noinline");
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{}", text(&o.stderr));
    o
}

/// With `VELT_STD_OBJECT=noinline` a release build links the objects of the `@noInline` std
/// functions a build that fills the cache stored, and prints what a build compiling all of std prints. A build serving everything
/// (`VELT_STD_OBJECT=1`) finds none of them: its objects call the program's copies of what they
/// don't inline, these have their own, so their keys differ. It compiles its own.
#[test]
fn a_release_build_links_the_no_inline_functions_stored() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let fill = [("VELT_STD_OBJECT_FILL", "1")];
    let cold = release_no_inline(dir, "a.velt", "cold", &cache, &[]);
    assert!(
        !text(&cold.stderr).contains("found,"),
        "nothing to look for"
    );
    assert!(entries(&cache).is_empty(), "a release build stores nothing");
    assert_eq!(run(dir, "cold"), NO_INLINE_OUTPUT);
    let filled = release_no_inline(dir, "a.velt", "filled", &cache, &fill);
    let (_, compiled) = counts(&filled);
    assert!(compiled > 0, "{}", text(&filled.stderr));
    assert_eq!(run(dir, "filled"), NO_INLINE_OUTPUT);
    let served = release_no_inline(dir, "a.velt", "served", &cache, &[]);
    assert_eq!(counts(&served), (compiled, 0), "{}", text(&served.stderr));
    let err = text(&served.stderr);
    assert!(err.contains("std cache: links"), "{err}");
    assert_eq!(run(dir, "served"), NO_INLINE_OUTPUT);
    let off = release_no_inline(dir, "a.velt", "off", &cache, &[("VELT_STD_OBJECT", "0")]);
    assert!(!text(&off.stderr).contains("found,"), "the escape hatch");
    assert_eq!(run(dir, "off"), NO_INLINE_OUTPUT);
    let all = build(
        dir,
        "a.velt",
        "all",
        &cache,
        &[("VELT_STD_OBJECT_MIN_MISSES", "1")],
    );
    let (found, more) = counts(&all);
    assert!(found == 0 && more > 0, "{}", text(&all.stderr));
    assert_eq!(run(dir, "all"), NO_INLINE_OUTPUT);
}

/// A miss is no failure: what the cache lacks stays in the program, and the build prints the same.
/// Objects a debug build links are no release build's, nor the other way round.
#[test]
fn a_release_build_compiles_its_misses_and_never_links_a_debug_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let debug = fill(dir, "a.velt", &cache);
    let release = release_no_inline(dir, "a.velt", "r", &cache, &[]);
    let (found, compiled) = counts(&release);
    assert_eq!((found, compiled), (0, 0), "{}", text(&release.stderr));
    assert!(left(&release) > 0, "{}", text(&release.stderr));
    assert_eq!(run(dir, "r"), NO_INLINE_OUTPUT);
    let stored = entries(&cache).len();
    release_no_inline(dir, "a.velt", "f", &cache, &[("VELT_STD_OBJECT_FILL", "1")]);
    assert!(entries(&cache).len() > stored);
    let again = debug_build(dir, "a.velt", "d", &cache, &[]);
    assert_eq!(counts(&again), (debug, 0), "{}", text(&again.stderr));
    for e in entries(&cache) {
        std::fs::write(e, b"damaged").unwrap();
    }
    let damaged = release_no_inline(dir, "a.velt", "x", &cache, &[]);
    assert_eq!(counts(&damaged), (0, 0), "{}", text(&damaged.stderr));
    assert_eq!(run(dir, "x"), NO_INLINE_OUTPUT);
}

/// The symbols a build's stats say it served.
fn served_symbols(o: &Output) -> Vec<String> {
    let err = text(&o.stderr);
    let links = (err.lines()).filter_map(|l| l.strip_prefix("velt: std cache: links "));
    links
        .filter_map(|l| l.split(' ').next())
        .map(str::to_string)
        .collect()
}

/// The functions of `file`'s optimized release VIR, each with whether it is marked `@noInline`.
fn vir_functions(dir: &Path, file: &str) -> std::collections::HashMap<String, bool> {
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let o = (cmd.args(["build", file, "--release", "--emit", "vir"]))
        .current_dir(dir)
        .env("VELT_STD_OBJECT", "0")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o.stderr));
    (text(&o.stdout).lines())
        .filter(|l| l.starts_with("fn#"))
        .filter_map(|l| {
            let symbol = l.split(' ').nth(2)?.split('(').next()?;
            Some((symbol.to_string(), l.contains(" noinline")))
        })
        .collect()
}

/// Every function a release build serves with `noinline` is one std marks `@noInline` (as the
/// program's own VIR shows it), and the rest of std stays in the program (`inlinable`).
#[test]
fn every_function_a_release_build_serves_is_marked_no_inline() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let fill = [("VELT_STD_OBJECT_FILL", "1")];
    release_no_inline(dir, "a.velt", "filled", &cache, &fill);
    let served = release_no_inline(dir, "a.velt", "served", &cache, &[]);
    let err = text(&served.stderr);
    let symbols = served_symbols(&served);
    assert!(!symbols.is_empty(), "{err}");
    // A function marked `@noInline` stays a function in the optimized program, so each one
    // served is there; one served by mistake would likely have been inlined away.
    let vir = vir_functions(dir, "a.velt");
    for s in &symbols {
        let marked = vir.get(s).copied();
        assert_eq!(
            marked,
            Some(true),
            "{s} is served but not marked `@noInline`"
        );
    }
    let by_reason = (err.lines()).find(|l| l.contains("by reason"));
    assert!(by_reason.is_some_and(|l| l.contains("inlinable")), "{err}");
    assert_eq!(run(dir, "served"), NO_INLINE_OUTPUT);
}

/// Objects `VELT_STD_OBJECT=1` stored (compiled with the small functions they call, calling the
/// program's copies of the rest) are not a `noinline` build's, whose objects have their own
/// copies: such a build after one links and prints the same.
#[test]
fn a_no_inline_release_build_links_after_one_serving_everything() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let all = [("VELT_STD_OBJECT_MIN_MISSES", "1")];
    let filled = build(dir, "a.velt", "all", &cache, &all);
    assert!(counts(&filled).1 > 0, "{}", text(&filled.stderr));
    assert_eq!(run(dir, "all"), NO_INLINE_OUTPUT);
    let default = release_no_inline(dir, "a.velt", "default", &cache, &[]);
    assert_eq!(counts(&default).0, 0, "{}", text(&default.stderr));
    assert_eq!(run(dir, "default"), NO_INLINE_OUTPUT);
}

/// A program calling std's `@noInline` `localeOrder` (`localeCompare`), with `string` params.
const LOCALE_PROGRAM: &str = "function main() {
  const a = process.argv.length > 5 ? \"zebra\" : \"apple\";
  console.log(a.localeCompare(\"Banana\"), \"b\".localeCompare(a));
}
";

/// The same, in a program that sorts an array of a class holding a string with a comparator: its
/// `string` params lose `readonly frozen` (the strings are borrowed inside counted objects), whole-
/// program parameter attributes that its code doesn't show.
const LOCALE_SORTING_PROGRAM: &str = "class Row {
  constructor(public id: i64, public name: string) {}
}
function main() {
  const rows: Row[] = [new Row(1, \"pear\"), new Row(2, \"fig\"), new Row(3, \"apple\")];
  rows.sort((x, y) => x.name.compareTo(y.name));
  const a = process.argv.length > 5 ? \"zebra\" : rows[0].name;
  console.log(a.localeCompare(\"Banana\"), \"b\".localeCompare(a), rows[2].id);
}
";

/// A build that fills the cache stores a `@noInline` function twice where its parameter attributes depend on the
/// whole program (#2672): with the filling program's, and without those, compiled with none of
/// them. A program whose attributes differ (one that sorts: here none of them hold) finds the
/// second, which is right in any program, and prints what a build compiling all of std prints;
/// the filling program itself links the first, with its own attributes.
#[test]
fn a_program_with_other_whole_program_attributes_links_the_object_that_assumes_none() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::write(dir.join("a.velt"), LOCALE_PROGRAM).unwrap();
    std::fs::write(dir.join("sorts.velt"), LOCALE_SORTING_PROGRAM).unwrap();
    let off = [("VELT_STD_OBJECT", "0")];
    release_no_inline(dir, "sorts.velt", "sorts_off", &cache, &off);
    let expected = run(dir, "sorts_off");
    assert_eq!(expected, "-1 1 1\n");
    let fill = [("VELT_STD_OBJECT_FILL", "1")];
    let filled = release_no_inline(dir, "a.velt", "filled", &cache, &fill);
    let (_, compiled) = counts(&filled);
    assert!(compiled > 0, "{}", text(&filled.stderr));
    // With their `string` params `readonly frozen`, and without.
    assert!(entries(&cache).len() > compiled, "{}", text(&filled.stderr));
    let served = release_no_inline(dir, "a.velt", "served", &cache, &[]);
    assert_eq!(counts(&served), (compiled, 0), "{}", text(&served.stderr));
    let sorts = release_no_inline(dir, "sorts.velt", "sorts", &cache, &[]);
    let err = text(&sorts.stderr);
    assert_eq!(counts(&sorts), (compiled, 0), "{err}");
    assert!(
        served_symbols(&sorts)
            .iter()
            .any(|s| s.contains("localeOrder")),
        "{err}"
    );
    assert_eq!(run(dir, "sorts"), expected);
}

/// By default a release program is the same whatever the cache holds of std's functions (#7417):
/// it links the prebuilt hook modules, which a toolchain carries, and nothing kept from another
/// program's build.
#[test]
fn a_release_program_does_not_depend_on_the_kept_functions() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let default = |cache: &Path, extra: &[(&str, &str)]| {
        let mut cmd = debug_command(dir, "a.velt", "a", cache);
        cmd.arg("--release").env_remove("VELT_STD_OBJECT");
        let o = (cmd
            .env("VELT_PREBUILT_HOOKS", "fill")
            .envs(extra.iter().copied()))
        .output()
        .unwrap();
        assert!(o.status.success(), "{}", text(&o.stderr));
        o
    };
    let program = |cache: &Path| {
        let o = default(cache, &[]);
        let err = text(&o.stderr);
        assert!(!err.contains("std cache: links"), "{err}");
        if velt_codegen_llvm::available() {
            assert!(err.contains("objects linked"), "{err}");
        }
        assert_eq!(run(dir, "a"), NO_INLINE_OUTPUT);
        let exe = dir
            .join("a")
            .with_extension(std::env::consts::EXE_EXTENSION);
        std::fs::metadata(exe).unwrap().len()
    };
    let (hooks, full) = (dir.join("hooks"), dir.join("full"));
    default(&hooks, &[]);
    assert!(
        entries(&hooks).is_empty(),
        "a release build keeps no function"
    );
    default(&full, &[]);
    let filled = [
        ("VELT_STD_OBJECT", "noinline"),
        ("VELT_STD_OBJECT_FILL", "1"),
    ];
    let filled = default(&full, &filled);
    assert!(counts(&filled).1 > 0, "{}", text(&filled.stderr));
    assert_eq!(program(&hooks), program(&full));
}

/// The stored objects of the prebuilt hook modules (`stdhook` file entries, not their sidecars)
/// that name a function shared between them (`velt_codegen_llvm::SHARED`).
fn sharing_hook_objects(cache: &Path) -> Vec<PathBuf> {
    let shared = velt_codegen_llvm::SHARED.as_bytes();
    let mut out = vec![];
    let mut pending = vec![cache.to_path_buf()];
    while let Some(d) = pending.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                pending.push(p);
            } else if p.components().any(|c| c.as_os_str() == "stdhook")
                && p.extension().is_none()
                && (std::fs::read(&p).unwrap().windows(shared.len())).any(|w| w == shared)
            {
                out.push(p);
            }
        }
    }
    out
}

/// Prebuilt hook objects that define the same std function link into one release program (#7417):
/// the program runs here with several of them, which on Windows is the COFF link. Where
/// `lld-link` is installed, the program's Windows objects are linked too: without a comdat for
/// each shared function it reported them as duplicate symbols.
#[test]
fn hook_objects_that_define_one_function_link_into_a_release_program() {
    if !velt_codegen_llvm::available() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), NO_INLINE_PROGRAM).unwrap();
    let build = |cache: &Path, target: &[&str]| {
        let mut cmd = debug_command(dir, "a.velt", "a", cache);
        cmd.arg("--release").args(target);
        cmd.env("VELT_PREBUILT_HOOKS", "fill").output().unwrap()
    };
    let native = dir.join("native");
    let o = build(&native, &[]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(run(dir, "a"), NO_INLINE_OUTPUT);
    let objects = sharing_hook_objects(&native);
    assert!(objects.len() >= 2, "shared functions in only {objects:?}");
    let lld = std::process::Command::new("lld-link")
        .arg("--version")
        .output();
    if cfg!(windows) || !lld.is_ok_and(|o| o.status.success()) {
        return;
    }
    for target in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
        // The build's own link may fail here for want of the target's runtime: the objects are
        // stored first.
        let cache = dir.join(target);
        build(&cache, &["--target", target]);
        let objects = sharing_hook_objects(&cache);
        assert!(objects.len() >= 2, "{target}: only {objects:?}");
        let o = std::process::Command::new("lld-link")
            .args(["/dll", "/noentry", "/force:unresolved", "/errorlimit:0"])
            .arg(format!("/out:{}", dir.join("check.dll").display()))
            .args(&objects)
            .output()
            .unwrap();
        // The program, which defines the thread-local values, is not in this link.
        let err = text(&o.stderr);
        let other = |l: &&str| l.contains("error:") && !l.contains("SECREL relocation");
        assert_eq!(err.lines().find(other), None, "{target}");
    }
}

/// A `Request` a server received is none the program made, where the code that makes it and the code
/// that checks a URL are in objects of their own: a constant text has a copy in each, so nothing may
/// tell it by its address.
#[test]
fn a_received_request_is_one_in_any_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    std::fs::copy(
        golden.join("http_received_request.velt"),
        dir.join("a.velt"),
    )
    .unwrap();
    let wanted = std::fs::read_to_string(golden.join("http_received_request.out")).unwrap();
    let whole = [("VELT_STD_OBJECT", "0"), ("VELT_CODEGEN_UNITS", "1")];
    build(dir, "a.velt", "whole", &cache, &whole);
    assert_eq!(run(dir, "whole"), wanted);
    let apart = [
        ("VELT_STD_OBJECT_MIN_MISSES", "1"),
        ("VELT_CODEGEN_UNITS", "4"),
    ];
    let built = build(dir, "a.velt", "apart", &cache, &apart);
    assert!(counts(&built).1 > 0, "{}", text(&built.stderr));
    assert_eq!(run(dir, "apart"), wanted);
}

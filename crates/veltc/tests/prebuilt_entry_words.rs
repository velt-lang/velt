//! The words of state std's plain functions share with a program that calls them in the executor's
//! native object (velt_common `std_hooks/prebuilt.rs` "Entries", #5249): a copy of std has a word
//! of each kind in a module with entries, set and read by plain functions, which are the object's,
//! and by generic ones over a class of the program, which are the program's own. With two copies
//! of a word, what one side sets the other does not read.

use std::fmt::Write;
use std::path::Path;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod std_copy;
mod test_dir;

/// As in tests/prebuilt_executor_native.rs: on arm64 Windows the object is a miss.
const SHARES: bool = !cfg!(all(windows, target_arch = "aarch64"));

/// The module with entries that gets the words.
const MODULE: &str = "time/civil";

/// Name, type and first value of each word; what the object sets, and what the program sets.
const ATOMICS: &[[&str; 5]] = &[
    ["a8", "u8", "7", "200", "9"],
    ["a32", "i32", "-70000", "70000", "-5"],
    ["a64", "u64", "5000000000", "6000000000", "1"],
    ["zero", "u64", "0", "3", "4"],
    ["flag", "bool", "true", "false", "true"],
    ["float", "f64", "1.5", "-2.25", "0.125"],
];
const THREAD_LOCALS: &[[&str; 5]] = &[
    ["t64", "u64", "0", "5", "6000000000"],
    ["t32", "i32", "-3", "4", "-5"],
    ["tflag", "bool", "true", "false", "true"],
    ["tfloat", "f64", "2.5", "-0.75", "8.5"],
];

/// What `MODULE` gets, what `velt/probe` exports of it, the program, and what it prints.
fn sources() -> (String, String, String, String) {
    let mut words = String::from(
        "\nfunction mark(): void {}\nexport function address(): usize {\n  return fnAddress(mark);\n}\n\
         export function isMark(a: usize): bool {\n  return a == fnAddress(mark);\n}\n\
         export function addressHere<T>(like: T): usize {\n  return fnAddress(mark);\n}\n",
    );
    let mut names = String::from("address, isMark, addressHere");
    let mut main = String::new();
    let mut out = String::new();
    let kinds = [
        (ATOMICS, "Atomic", "load", "store"),
        (THREAD_LOCALS, "ThreadLocal", "get", "set"),
    ];
    for (list, class, get, set) in kinds {
        for [n, t, first, object, program] in list {
            write!(
                words,
                "const W_{n} = new {class}<{t}>({first});\n\
                 export function get_{n}(): {t} {{\n  return W_{n}.{get}();\n}}\n\
                 export function set_{n}(v: {t}): void {{\n  W_{n}.{set}(v);\n}}\n\
                 export function getHere_{n}<T>(like: T): {t} {{\n  return W_{n}.{get}();\n}}\n\
                 export function setHere_{n}<T>(like: T, v: {t}): void {{\n  W_{n}.{set}(v);\n}}\n"
            )
            .unwrap();
            write!(names, ", get_{n}, set_{n}, getHere_{n}, setHere_{n}").unwrap();
            let both = format!("${{p.get_{n}()}} ${{p.getHere_{n}(here)}}");
            write!(
                main,
                "  console.log(`{n} {both}`);\n  p.set_{n}({object});\n  console.log(`{both}`);\n  \
                 p.setHere_{n}(here, {program});\n  console.log(`{both}`);\n"
            )
            .unwrap();
            writeln!(
                out,
                "{n} {first} {first}\n{object} {object}\n{program} {program}"
            )
            .unwrap();
        }
    }
    let program = format!(
        "import * as p from \"velt/probe\";\nimport {{ listen }} from \"velt/net\";\n\n\
         class Here {{}}\n\nasync function main() {{\n  const here = new Here();\n  \
         const server = await listen(\"127.0.0.1:0\");\n{main}  \
         console.log(p.isMark(p.addressHere(here)), p.addressHere(here) == p.address());\n  \
         server.close();\n}}\n"
    );
    let probe = format!("export {{ {names} }} from \"velt/{MODULE}\";\n");
    (words, probe, program, out + "true true\n")
}

#[test]
fn a_program_and_the_object_share_each_kind_of_word() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let (words, probe, program, out) = sources();
    let std_root = std_copy::with_probe(dir, &probe);
    let module = std_root.join(format!("{MODULE}.velt"));
    let src = std::fs::read_to_string(&module).unwrap();
    let import = "import { fnAddress } from \"velt/lang/intrinsics\";\n";
    std::fs::write(&module, format!("{import}{src}{words}")).unwrap();
    std::fs::write(dir.join("a.velt"), program).unwrap();

    assert_eq!(run(dir, &std_root, Some("0")), (out.clone(), false));
    // The first fills the cache with the objects the executor's calls, the second with its own.
    run(dir, &std_root, Some("fill"));
    run(dir, &std_root, Some("fill"));
    assert_eq!(run(dir, &std_root, None), (out, SHARES));
}

/// The same under `velt dev`, whose library of lasting modules has the object: it defines the words, and the
/// program's code, compiled in this process, takes them from there. So does a later version, whose words are set
/// already.
#[test]
fn a_program_and_the_library_of_velt_dev_share_each_kind_of_word() {
    use reload_support::{Dev, Mark};
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let (words, probe, program, out) = sources();
    let std_root = std_copy::with_probe(dir, &probe);
    let module = std_root.join(format!("{MODULE}.velt"));
    let src = std::fs::read_to_string(&module).unwrap();
    let import = "import { fnAddress } from \"velt/lang/intrinsics\";\n";
    std::fs::write(&module, format!("{import}{src}{words}")).unwrap();
    std::fs::write(dir.join("a.velt"), &program).unwrap();
    for _ in 0..2 {
        run(dir, &std_root, Some("fill"));
    }
    // Set by the program's side in the first version, and read by both in the second.
    let stays = "  while (true) {\n    said(p);\n    await sleep(10);\n  }\n";
    let said = "function said<T>(like: T): void { console.log(`v1 ${p.get_a64()} ${p.getHere_a64(like)}`); }\n";
    let program = program
        .replace(
            "  server.close();\n",
            &format!("  server.close();\n{stays}").replace("(p)", "(here)"),
        )
        .replace("class Here {}\n", &format!("class Here {{}}\n{said}"));
    let file = dir.join("main.velt");
    std::fs::write(&file, &program).unwrap();
    let (std_s, cache) = (std_root.display().to_string(), dir.join("cache"));
    let cache = cache.display().to_string();
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
    ];
    let start = || Dev::start_with_env(dir, &["-v"], &env);
    let first = start();
    if SHARES {
        let linked = "the library of std's lasting modules is linked and open";
        (first.wait_stderr(Mark::default(), linked)).unwrap_or_else(|e| panic!("{e}"));
    }
    drop(first);
    let dev = start();
    let stays = |mark, line: &str| {
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{e}"))
    };
    stays(Mark::default(), "v1 1 1");
    let printed = dev.stdout_since(Mark::default());
    let printed: Vec<&str> = printed.iter().map(String::as_str).collect();
    assert!(
        printed.starts_with(&out.lines().collect::<Vec<_>>()),
        "{printed:?}"
    );
    // (What a start takes is said before.)
    (dev.wait_stderr(Mark::default(), "velt dev: started")).unwrap_or_else(|e| panic!("{e}"));
    let said = dev.stderr_since(Mark::default());
    let took = |l: &String| l.contains("std/lang/hooks/out_native: object found");
    assert_eq!(said.iter().any(took), SHARES, "{said:?}");
    let mark = dev.mark();
    std::fs::write(&file, program.replace("v1 ", "v2 ")).unwrap();
    stays(mark, "v2 1 1");
}

/// What `a.velt` prints, built with `VELT_PREBUILT_HOOKS` as `hooks`, and whether its own code
/// calls an entry of `MODULE`.
fn run(dir: &Path, std_root: &Path, hooks: Option<&str>) -> (String, bool) {
    let exe = dir.join(if cfg!(windows) { "a.exe" } else { "a" });
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "a.velt", "-o"])
        .arg(&exe)
        .current_dir(dir)
        .env("VELT_STD", std_root)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS")
        .envs(hooks.map(|h| ("VELT_PREBUILT_HOOKS", h)));
    let built = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{err}");
    let ran = no_window::command(&exe).current_dir(dir).output().unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{err}");
    let object = std::fs::read(dir.join(if cfg!(windows) { "a.obj" } else { "a.o" })).unwrap();
    let entry = b"velt_obj__V3stdP4timeP5civilN7get__a8";
    let calls = object.windows(entry.len()).any(|w| w == entry);
    let text = String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n");
    (text, calls)
}

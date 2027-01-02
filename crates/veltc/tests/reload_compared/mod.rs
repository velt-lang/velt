//! `VELT_DEV_VERIFY=1` says nothing of a version that is right.

use super::*;

/// A build cache with the objects std's hook library is linked from, and no library yet.
pub(super) fn filled_cache(dir: &TestDir) -> String {
    let cache = dir.path().join("cache").to_string_lossy().into_owned();
    std::fs::write(dir.path().join("fill.velt"), "console.log(\"filled\");\n").unwrap();
    let filled = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "fill.velt"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .expect("velt runs");
    assert!(filled.status.success(), "{filled:?}");
    cache
}

/// The first start of a build cache links std's hook library while the program runs, whose versions keep
/// std's hooks compiled in. The cold build a version is compared with has them there too. (A large program:
/// a small one is checked cold for the library.)
#[test]
fn a_library_linked_since_the_start_makes_no_version_another() {
    let objects = TestDir::new();
    let cache = filled_cache(&objects);
    let dir = TestDir::new();
    let main = |more: &str| {
        let large = "// A line of a large program, of which nothing comes.\n".repeat(2_500);
        format!(
            "{large}function text(n: number): string {{ return `n${{n}}`; }}\n{more}async function main() {{\n  \
             let n = 0;\n  while (true) {{\n    n += 1;\n    console.log(line(n).trim());\n    \
             await sleep(10);\n  }}\n}}\n"
        )
    };
    let plain = "function line(n: number): string { return text(n % 2); }\n";
    let with = "type Of = { kind: string };\nfunction of(n: number): Of { return { kind: text(n) }; }\nconst \
                seven = of(7);\nfunction line(n: number): string { return text(n % 2) + seven.kind; }\n";
    save(&dir.path().join("main.velt"), main(plain));
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_DEV_VERIFY", "1"),
    ];
    let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
    let said = |mark, line| (dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    said(Mark::default(), "hook library is linked and open");
    dev.wait_stdout(Mark::default(), "n1").unwrap();
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), main(with));
    dev.wait_stdout(mark, "n1n7").unwrap();
    dev.wait_outcome(mark);
    let all = dev.stderr_since(mark);
    let has = |line: &str| all.iter().any(|l| l.contains(line));
    assert!(
        !has("is not the cold one") && !has("the cold front end"),
        "{all:?}"
    );
}

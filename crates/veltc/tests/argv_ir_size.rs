//! Reading `process.argv` compiles the arguments' readers into a program (std/process/args_*.velt,
//! std/lang/hooks/process_argv.velt) where no prebuilt object of them is at hand (a fresh build
//! cache, `VELT_PREBUILT_HOOKS=0`). They are kept small (#4664): one byte-at-a-time decoder of
//! the OS's bytes (std/process/args_text.velt), not the general UTF-8 decoder of `utf8Slice` nor
//! the string slicing of `byteSlice`, and no array index, whose bounds check brings its panic's
//! number printing. Hello world reading its arguments was 15,115 to 15,571 lines of release IR
//! over hello world's (13,663 on Windows) before; the budgets keep it from growing back.

mod no_window;
mod test_dir;

/// The release IR lines `process.argv` adds to hello world, per target: 7,134 (x86-64 Linux),
/// 7,132 (arm64 Linux), 6,471 (macOS) and 10,079 (Windows, whose command line is split and
/// decoded from UTF-16: std/process/args_cmdline.velt) when they were set; 8,566, 8,564, 7,903
/// and 13,190 with the string builder in std (std/lang/string/builder_push.velt, text_parts.velt,
/// str_core.velt's `strbufAdopt`), whose pushes, appends and their out-of-memory end were calls
/// of the runtime's builder before: the higher of a Linux and a Windows `velt`'s counts (8,253 and
/// 8,566 for x86-64 Linux, 13,190 and 12,753 for Windows). Windows' is 26,396 since the start-up
/// check of the CPU writes its error as bytes (std/lang/hooks/cpu_found.velt): hello world on
/// Windows then has no heap or string core left (13,159 lines, was 24,815, a release `velt`'s
/// counts), so the arguments' readers bring them; the program reading them grew by what the other
/// targets' did (37,200 to 38,579 lines, x86-64 Linux 31,257 to 32,570: the check's own bytes).
const BUDGETS: [(&str, usize); 4] = [
    ("x86_64-unknown-linux-gnu", 9_100),
    ("aarch64-unknown-linux-gnu", 9_100),
    ("aarch64-apple-darwin", 8_400),
    ("x86_64-pc-windows-msvc", 27_500),
];

/// Functions of the general decoders that reading the arguments must not compile in.
const GENERAL: [&str; 3] = ["M9utf8Slice", "N9byteSlice", "N11pushDecoded"];

fn release_ir(dir: &std::path::Path, file: &str, target: &str) -> String {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args([
            "build",
            file,
            "--release",
            "--emit",
            "llvm",
            "--target",
            target,
        ])
        .current_dir(dir)
        .env("VELT_PREBUILT_HOOKS", "0")
        .env_remove("VELT_CPU")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{target} {file}: {err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The functions `ir` defines whose names hold `part`.
fn defines(ir: &str, part: &str) -> usize {
    ir.lines()
        .filter(|l| l.starts_with("define") && l.contains(part))
        .count()
}

#[test]
fn reading_the_arguments_stays_within_its_budget() {
    let dir = test_dir::TestDir::new();
    let hello = "function main() {\n  console.log(\"hi\");\n}\n";
    let argv =
        "function main() {\n  if (process.argv.length > 5) {\n    console.log(\"many\");\n  }\n  \
                console.log(\"hi\");\n}\n";
    std::fs::write(dir.path().join("hello.velt"), hello).unwrap();
    std::fs::write(dir.path().join("argv.velt"), argv).unwrap();
    for (target, budget) in BUDGETS {
        let base = release_ir(dir.path(), "hello.velt", target);
        let with = release_ir(dir.path(), "argv.velt", target);
        let added = with.lines().count().saturating_sub(base.lines().count());
        assert!(
            added <= budget,
            "{target}: reading process.argv adds {added} lines of release IR, over its budget of \
             {budget}"
        );
        for part in GENERAL {
            assert_eq!(
                defines(&with, part),
                0,
                "{target}: process.argv compiles {part}"
            );
        }
        assert!(
            defines(&with, "_Goob") <= defines(&base, "_Goob"),
            "{target}: process.argv compiles a bounds check's panic"
        );
    }
}

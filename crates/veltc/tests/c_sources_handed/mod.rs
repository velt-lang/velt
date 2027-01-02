//! `velt dev`: a program with C code whose version is handed over on a restart.

use super::*;

/// A program with C code is handed over as others are: the process that runs it loads the library itself, as
/// often as one that builds the program does.
#[test]
fn a_program_with_c_code_is_handed_over() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let app = project(dir.path());
    let mark = dir.path().join("began.txt");
    let began = || {
        std::fs::read_to_string(&mark)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let source = format!(
        "{}#include <stdio.h>\n__attribute__((constructor)) static void began(void) {{\n  FILE *f = fopen(\"{}\", \"a\");\n  if (f) {{ fputs(\"began\\n\", f); fclose(f); }}\n}}\n",
        source(0),
        mark.display().to_string().replace('\\', "/")
    );
    std::fs::write(dir.path().join("tiny/native/tiny.c"), source).unwrap();
    let program = |says: &str| {
        let text = format!("import {{ answer }} from \"tiny\";\nasync function main() {{\n  console.log(\"{says}\", answer());\n  await sleep(1000000000);\n}}\n");
        std::fs::write(app.join("main.velt"), text).unwrap();
    };
    let home = home_with_the_c_runtime(dir.path());
    let mut loads = vec![];
    for hands in ["off", "on"] {
        std::fs::write(&mark, "").unwrap();
        program("one");
        let env = [
            ("VELT_HOME", home.to_str().unwrap()),
            ("VELT_DEV_HANDS", hands),
        ];
        let dev = reload_support::Dev::start_with_env(&app, &["-v"], &env);
        let ok = |r: Result<std::time::Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
        ok(dev.wait_stderr(reload_support::Mark::default(), "velt dev: started"));
        for says in ["two", "three"] {
            let at = dev.mark();
            program(says);
            ok(dev.wait_stderr(at, "velt dev: restarted"));
            dev.wait_stdout(at, &format!("{says} 42"))
                .unwrap_or_else(|e| panic!("{e}"));
            let said = dev.stderr_since(at);
            let handed = said
                .iter()
                .any(|l| l.contains("runs the version handed over"));
            assert_eq!(handed, hands == "on", "{said:?}");
            if handed {
                ok(dev.wait_stderr(at, "velt dev: the version handed over is checked"));
            }
        }
        loads.push(began());
    }
    assert_eq!(loads, [3, 3]);
}

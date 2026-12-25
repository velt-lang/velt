//! `velt native headers`, which `velt publish` runs, checks what the package publishes.

use super::{output, project, test_dir, velt_cli};

#[test]
fn a_package_s_tests_are_not_checked() {
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let lib = "export function len(s: string): i32 {\n  return 1;\n}\n";
    // A program that is meant not to compile, and two modules of one path.
    let wrong = "const n: i32 = \"no\";\n";
    let files = [
        ("tests/errors/wrong.velt", wrong),
        ("tests/dup.velt", ""),
        ("tests/dup.ts", ""),
    ];
    project(dir.path(), "", lib, &files, "");
    let bind = dir.path().join("bind");
    let headers = || {
        velt_cli::command()
            .args(["native", "headers"])
            .current_dir(&bind)
            .env("NO_COLOR", "1")
            .env("VELT_HOME", &home)
            .env("VELT_REGISTRY", home.join("registry"))
            .output()
            .unwrap()
    };
    let o = headers();
    assert!(o.status.success(), "{}", output(&o));
    // Its own modules are, the ones nothing imports too.
    std::fs::write(bind.join("src/other.velt"), wrong).unwrap();
    let o = headers();
    assert!(!o.status.success(), "{}", output(&o));
    assert!(output(&o).contains("other.velt:1:16"), "{}", output(&o));
}

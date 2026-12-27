//! The end of scripts/package.sh, which builds `velt` and the launcher with the compiler just
//! packaged: a build that fails ends it, whatever the shell.

use std::path::Path;
use std::process::Command;

/// Runs the part with a `veltc` that fails for `velt-cli` where `broken`, on a `dist/` an earlier
/// packaging left. Without `set -e`: bash 3.2, macOS's `sh`, doesn't apply it to a failed `( … )`, so
/// the script may not rest on it. Whether it succeeded, and the `velt` it packaged.
fn package(broken: bool) -> (bool, Option<String>) {
    let name = format!("package-script-{}-{broken}", std::process::id());
    let root = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&root);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/package.sh");
    let script = std::fs::read_to_string(script).unwrap();
    let from = script.find("linker=${VELT_LINKER:-}").expect("the part");
    let to = script.find("if [ \"$archive\" = 1 ]").expect("its end");
    let veltc = "#!/bin/sh\ncase \"$PWD\" in *velt-cli) [ -z \"$BROKEN\" ] || exit 1 ;; esac\n\
                 for last; do :; done\necho new >\"$last\"\n";
    for dir in [
        "packages/velt-cli",
        "packages/velt-launcher",
        "dist/programs",
        "out/bin",
    ] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("out/bin/veltc"), veltc).unwrap();
    std::fs::write(root.join("dist/programs/velt"), "old\n").unwrap();
    let run = format!(
        "chmod +x out/bin/veltc; repo=$PWD dist=$PWD/dist out=$PWD/out host=x86_64-linux\n{}\necho done",
        &script[from..to]
    );
    let ran = Command::new("sh")
        .args(["-c", &run])
        .current_dir(&root)
        .env("BROKEN", if broken { "1" } else { "" })
        .output()
        .unwrap();
    let packaged = std::fs::read_to_string(root.join("out/bin/velt")).ok();
    let _ = std::fs::remove_dir_all(&root);
    (ran.status.success(), packaged)
}

#[test]
fn a_velt_that_does_not_build_ends_the_packaging() {
    assert_eq!(package(false), (true, Some("new\n".into())));
    assert_eq!(package(true), (false, None));
}

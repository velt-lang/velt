//! `velt build` ends with the build, so what the check of a small program made is left to the system
//! (`Session::ends`, #7066): only memory is. What a build writes at the end is there, and nothing else is
//! left behind.

mod no_window;
mod test_dir;

use std::path::Path;

/// The files below `dir`, by their paths below it.
fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.path() {
                path if path.is_dir() => walk(root, &path, out),
                path => out.push(path.strip_prefix(root).unwrap().display().to_string()),
            }
        }
    }
    let mut out = vec![];
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn a_build_leaves_no_temporary_file_and_std_s_snapshot_is_written() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let temporary = dir.join("tmp");
    std::fs::create_dir(&temporary).unwrap();
    let small = "import { readFileSync } from \"velt/fs\";\n\
                 console.log(readFileSync(\"small.velt\").length > 0);\n";
    // Larger than what is left to the system.
    let large = format!("{small}{}", "// a line of a large program\n".repeat(1600));
    for (name, text) in [("small", small), ("large", large.as_str())] {
        let file = format!("{name}.velt");
        std::fs::write(dir.join(&file), text).unwrap();
        for more in [&[][..], &["--json"][..]] {
            let edited = format!("{text}console.log({});\n", more.len());
            std::fs::write(dir.join(&file), edited).unwrap();
            let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
            for var in ["TMPDIR", "TMP", "TEMP"] {
                cmd.env(var, &temporary);
            }
            let out = (cmd.args(["build", &file, "-o", name]).args(more))
                .current_dir(dir)
                .env("VELT_BUILD_CACHE", dir.join(format!("cache-{name}")))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{name}: {said}");
            assert_eq!(files(&temporary), Vec::<String>::new(), "{name} {more:?}");
            let kept = files(&dir.join(format!("cache-{name}")));
            let unfinished = kept.iter().find(|f| f.ends_with(".tmp"));
            assert_eq!(unfinished, None, "{name} {more:?}");
            let snapshot = kept.iter().any(|f| f.contains("std-snapshot"));
            assert!(snapshot, "{name}: {kept:?}");
        }
        let run = no_window::command(dir.join(name)).current_dir(dir).output();
        assert_eq!(run.unwrap().stdout, b"true\n1\n");
    }
}

//! `velt run` looks for changes without large memory pages (`small_pages.rs`), a setting a program started
//! from it would inherit: the program has them, whether it was built or was up to date.
#![cfg(target_os = "linux")]

mod no_window;
mod test_dir;

const SHOWS: &str = "import { readFileSync } from \"velt/fs\";\n\
    const lines = readFileSync(\"/proc/self/status\").split(\"\\n\");\n\
    console.log(lines.filter((l) => l.startsWith(\"THP_enabled\")).join());\n";

#[test]
fn a_program_that_velt_runs_has_large_pages() {
    let own = std::fs::read_to_string("/proc/self/status").expect("this process's status");
    let line = own.lines().find(|l| l.starts_with("THP_enabled"));
    // A kernel before 4.19 doesn't say, and a test started without them has none to lose.
    let Some(line) = line.filter(|l| l.ends_with('1')) else {
        eprintln!("skipped: {line:?}");
        return;
    };
    let tmp = test_dir::TestDir::new();
    std::fs::write(tmp.path().join("shows.velt"), SHOWS).expect("write the program");
    for run in ["built", "up to date"] {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "shows.velt"])
            .current_dir(tmp.path())
            .env("VELT_HOME", tmp.path().join("home"))
            .env("VELT_UNITS_SAY", "1")
            .output()
            .expect("run velt");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{run}: {said}");
        assert_eq!(said.contains("used again"), run == "up to date", "{said}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            line,
            "{run}"
        );
    }
}

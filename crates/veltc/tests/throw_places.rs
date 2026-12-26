//! The report of an uncaught error names the place that threw it, or for an error of std's the call
//! in the program, whichever way the error took out: through callbacks of std's, function values,
//! generators, timers, promises and other tasks. A call of the program records its place only where
//! the callee may not have (velt_vir lower/errors.rs `fill_throw_loc`): each case of
//! `throw_places/places.velt` ends the program one of these ways, and `places.txt` has its report.

mod no_window;
mod test_dir;

const REPORTS: &str = include_str!("throw_places/places.txt");

#[test]
fn every_uncaught_error_names_its_place() {
    let dir = test_dir::TestDir::new();
    let src = include_str!("throw_places/places.velt");
    std::fs::write(dir.path().join("places.velt"), src).unwrap();
    let exe = dir
        .path()
        .join(format!("places{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "places.velt", "-o"])
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = |case: &str| no_window::command(&exe).arg(case).output().unwrap();
    let names = no_window::command(&exe).output().unwrap();
    let names = String::from_utf8(names.stdout).unwrap();
    let expected: Vec<(&str, &str)> = (REPORTS.lines())
        .map(|l| l.split_once(": ").unwrap())
        .collect();
    let cases: Vec<&str> = names.split_whitespace().collect();
    let listed: Vec<&str> = expected.iter().map(|e| e.0).collect();
    assert_eq!(cases, listed, "the cases and those with a report");
    let wrong: Vec<String> = (expected.into_iter())
        .filter_map(|(case, report)| {
            let out = run(case);
            let said = String::from_utf8_lossy(&out.stderr);
            let first = said.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            (first != report || out.status.success())
                .then(|| format!("{case}: expected `{report}`, got `{first}`"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

//! `velt build two.velt -o two` writes the program and its build's other files among the sources, in a
//! directory the build lists (an import's spelling is compared with the names on disk). None of them is a
//! change of the program for the next build (`vpm::probe` `Output`).

use std::path::Path;

mod no_window;
mod test_dir;

/// `velt build <args> -v` in `dir`: whether it found the program as the last build left it.
fn unchanged(dir: &Path, args: &[&str]) -> bool {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .args(args)
        .arg("-v")
        .current_dir(dir)
        .env("VELT_HOME", dir.join("../home"))
        .env("VELT_BUILD_CACHE", dir.join("../cache"))
        .env_remove("VELT_BUILD_STAMP")
        .output()
        .expect("run velt");
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args:?}: {said}");
    said.contains("unchanged: nothing to compile")
}

#[test]
fn a_program_built_beside_its_sources_is_built_once() {
    let tmp = test_dir::TestDir::new();
    let dir = &tmp.path().join("app");
    std::fs::create_dir_all(dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("part.velt", "export const x = 2;\n");
    write(
        "two.velt",
        "import { x } from \"./part\";\nconsole.log(x);\n",
    );
    let two = ["two.velt", "-o", "two"];
    assert!(!unchanged(dir, &two));
    assert!(unchanged(dir, &two), "compiled again");
    // Another program beside it is new there: that is told once.
    write(
        "one.velt",
        "import { x } from \"./part\";\nconsole.log(x + 1);\n",
    );
    let one = ["one.velt", "-o", "one"];
    assert!(!unchanged(dir, &one));
    assert!(unchanged(dir, &one));
    unchanged(dir, &two);
    assert!(unchanged(dir, &two));
    // Any other new file there may be one an import finds.
    write("two.txt", "");
    assert!(!unchanged(dir, &two));
}

/// Windows can't replace a program that runs: a link leaves the old one beside the new one until it ended.
#[test]
fn a_program_that_still_runs_is_no_change_either() {
    let tmp = test_dir::TestDir::new();
    let dir = &tmp.path().join("app");
    std::fs::create_dir_all(dir).unwrap();
    let write = |n: usize| {
        let text = format!("console.log({n});\nsetTimeout(() => {{}}, 60000);\n");
        std::fs::write(dir.join("long.velt"), text).unwrap();
    };
    let long = ["long.velt", "-o", "long"];
    write(1);
    assert!(!unchanged(dir, &long));
    let exe = dir.join(format!("long{}", std::env::consts::EXE_SUFFIX));
    let mut runs = no_window::command(exe.to_str().unwrap())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    write(2);
    let built = std::panic::catch_unwind(|| [unchanged(dir, &long), unchanged(dir, &long)]);
    let _ = runs.kill();
    let _ = runs.wait();
    assert_eq!(built.unwrap(), [false, true]);
}

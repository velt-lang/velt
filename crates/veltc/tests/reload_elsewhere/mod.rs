//! A program that changes its directory, which is that of the process its saves are built in.

use super::*;

/// `velt dev` of a relative path in `dir`: the program goes to `data` at its start, or once it is running. Saves are
/// taken all the same, and messages name the files as before. The input is the file `at`; another program is where the
/// same path leads from `data`.
fn saves_are_taken(dir: &Path, input: &str, at: &Path, later: bool) {
    let place = at.parent().unwrap();
    std::fs::create_dir_all(place.join("lib")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/main.velt"), "console.log(\"another\");\n").unwrap();
    let main = |text: &str, more: &str| {
        let moves = "chdir(\"data\"); console.log(\"moved\");";
        let moves = match later {
            true => format!("setTimeout(() => {{ {moves} }}, 200);"),
            false => moves.to_string(),
        };
        format!("import {{ chdir }} from \"velt/process\";\nimport {{ part }} from \"./lib/part\";\n{more}async function main() {{\n  console.log(\"{text}\");\n  {moves}\n  while (true) {{\n    console.log(part());\n    await sleep(10);\n  }}\n}}\n")
    };
    let part = |text: &str| format!("export function part(): string {{ return {text}; }}\n");
    save(at, main("one", ""));
    let lib = place.join("lib/part.velt");
    save(&lib, part("\"part1\""));
    let dev = Dev::start_of(dir, input, &["-v"], &[]);
    dev.wait_stderr(Mark::default(), "velt dev: started")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.wait_stdout(Mark::default(), "moved")
        .unwrap_or_else(|e| panic!("{e}"));
    let given = |name: &str| {
        let dir = Path::new(input).parent().unwrap();
        dir.join(name).display().to_string().replace('\\', "/")
    };

    let mark = dev.mark();
    save(&lib, part("\"part2\""));
    dev.wait_stderr(mark, "velt dev: hot-swapped 1 ")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.wait_stdout(mark, "part2")
        .unwrap_or_else(|e| panic!("{e}"));

    let mark = dev.mark();
    save(&lib, part("2"));
    dev.wait_stderr(mark, "velt dev: build failed")
        .unwrap_or_else(|e| panic!("{e}"));
    let said = dev.stderr_since(mark);
    let named = format!("{}:1:", given("lib/part.velt"));
    let is_named = |l: &String| l.replace('\\', "/").starts_with(&named);
    assert!(said.iter().any(is_named), "{named}: {said:?}");

    let mark = dev.mark();
    save(&lib, part("\"part3\""));
    save(at, main("two", "class Added { n = 1; }\n"));
    dev.wait_stderr(mark, "velt dev: restarted (")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.wait_stdout(mark, "two")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.wait_stdout(mark, "moved")
        .unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    save(&lib, part("\"part4\""));
    dev.wait_stdout(mark, "part4")
        .unwrap_or_else(|e| panic!("{e}"));
    dev.wait_stderr(mark, "velt dev: hot-swapped 1 ")
        .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_program_that_changed_its_directory_takes_saves() {
    for later in [false, true] {
        let dir = TestDir::new();
        saves_are_taken(
            dir.path(),
            "main.velt",
            &dir.path().join("main.velt"),
            later,
        );
    }
}

/// In a package, whose files beside the sources (its manifest, its lockfile, a package it names by a path) are
/// looked for at each build.
#[test]
fn a_package_whose_program_changed_its_directory_takes_saves() {
    let dir = TestDir::new();
    let put = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    put("beside/package.velt", "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"beside\", version: \"1.0.0\" };\n");
    put("beside/src/index.velt", "export const beside = 1;\n");
    put("app/package.velt", "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"app\", version: \"1.0.0\", dependencies: { beside: { path: \"../beside\" } } };\n");
    let app = dir.path().join("app");
    saves_are_taken(&app, "src/main.velt", &app.join("src/main.velt"), false);
}

/// A `..` after a link leads to the directory the link's target is in, as for every other program, not to the one
/// the link is in. (Of a program in one file: imports are found by the text of the path, in every build.)
#[cfg(unix)]
#[test]
fn an_input_beyond_a_link_is_the_one_the_system_opens() {
    let dir = TestDir::new();
    let (here, there) = (dir.path().join("here"), dir.path().join("there"));
    std::fs::create_dir_all(there.join("below")).unwrap();
    std::fs::create_dir_all(here.join("data")).unwrap();
    std::os::unix::fs::symlink(there.join("below"), here.join("link")).unwrap();
    std::fs::write(here.join("main.velt"), "console.log(\"another\");\n").unwrap();
    let main = |text: &str| {
        format!("import {{ chdir }} from \"velt/process\";\nfunction text(): string {{ return \"{text}\"; }}\nasync function main() {{\n  chdir(\"data\");\n  while (true) {{\n    console.log(text());\n    await sleep(10);\n  }}\n}}\n")
    };
    save(&there.join("main.velt"), main("one"));
    let dev = Dev::start_of(&here, "link/../main.velt", &["-v"], &[]);
    let start = Mark::default();
    (dev.wait_stderr(start, "velt dev: started")).unwrap_or_else(|e| panic!("{e}"));
    (dev.wait_stdout(start, "one")).unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    save(&there.join("main.velt"), main("two"));
    (dev.wait_stderr(mark, "velt dev: hot-swapped 1 ")).unwrap_or_else(|e| panic!("{e}"));
    (dev.wait_stdout(mark, "two")).unwrap_or_else(|e| panic!("{e}"));
}

/// `C:main.velt` is a file in the directory that is drive C's.
#[cfg(windows)]
#[test]
fn an_input_of_a_drives_directory_is_found() {
    let dir = TestDir::new();
    let drive: String = dir.path().display().to_string().chars().take(2).collect();
    assert!(drive.ends_with(':'), "{drive}");
    let input = format!("{drive}main.velt");
    saves_are_taken(dir.path(), &input, &dir.path().join("main.velt"), false);
}

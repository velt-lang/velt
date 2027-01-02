//! `velt build -o` leaves the program alone where it is told to put it (#8632): the objects and the
//! stamps, which only the next build reads, go to `target/velt/objects`, and that build is as quick
//! as it was with them beside the program.

mod no_window;
mod test_dir;

use std::path::Path;
use std::time::SystemTime;

const PROGRAM: &str =
    "const m = new Map<string, number>();\nm.set(\"a\", 1);\nconsole.log([...m.keys()], m.size);\n";

fn build(dir: &Path, args: &[&str]) -> String {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "-v"])
        .args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_BUILD_STAMP")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args:?}\n{said}");
    said
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap().flatten();
    let mut names: Vec<String> = (entries.map(|e| e.file_name().into_string().unwrap())).collect();
    names.sort();
    names
}

/// The program `name` in `dir`, when it was written and what it prints.
fn program(dir: &Path, name: &str) -> (SystemTime, String) {
    let exe = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let out = no_window::command(&exe).output().unwrap();
    let written = std::fs::metadata(&exe).unwrap().modified().unwrap();
    (written, String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn the_folder_of_a_program_holds_the_program() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    for mode in [&[][..], &["--release"]] {
        std::fs::write(dir.join("x.velt"), PROGRAM).unwrap();
        let out = dir.join(format!("out{}", mode.len()));
        let to = out.join("books");
        let args = [&["x.velt", "-o", to.to_str().unwrap()], mode].concat();
        build(dir, &args);
        let only = [format!("books{}", std::env::consts::EXE_SUFFIX)];
        assert_eq!(names(&out), only, "{mode:?}");
        let (written, said) = program(&out, "books");
        assert_eq!(said, "[ 'a' ] 1\n");
        // Unchanged: nothing is compiled or linked again.
        let again = build(dir, &args);
        assert!(!again.contains("velt: sema"), "{mode:?}\n{again}");
        assert_eq!(program(&out, "books").0, written, "{mode:?}");
        // Edited: built, and still alone.
        std::fs::write(dir.join("x.velt"), PROGRAM.replace("\"a\", 1", "\"b\", 1")).unwrap();
        build(dir, &args);
        assert_eq!(program(&out, "books").1, "[ 'b' ] 1\n");
        assert_eq!(names(&out), only, "{mode:?}");
    }
    // Each has its own, by where the program is.
    assert_eq!(names(&dir.join("target/velt/objects")).len(), 2);
}

/// The object is the output of `--emit obj`, and a program whose objects can't be away is built with
/// them beside it.
#[test]
fn objects_lie_where_they_are_asked_for_or_can() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("x.velt"), PROGRAM).unwrap();
    std::fs::create_dir(dir.join("out")).unwrap();
    build(dir, &["x.velt", "--emit", "obj", "-o", "out/x.o"]);
    assert_eq!(names(&dir.join("out")), ["x.o"]);
    std::fs::write(dir.join("target"), "no directory").unwrap();
    build(dir, &["x.velt", "-o", "beside/books"]);
    assert_eq!(program(&dir.join("beside"), "books").1, "[ 'a' ] 1\n");
    assert!(names(&dir.join("beside")).len() > 1);
}

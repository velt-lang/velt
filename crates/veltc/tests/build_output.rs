//! `velt build -o` to something that is no ordinary file: the null device takes a program that is
//! thrown away, as with `cc -o /dev/null`; a directory, a device or a pipe is refused. Neither puts a
//! file in its place or beside it. (Through a link to the device: a build that took its place would
//! break the machine for whoever runs the tests as root.) Also where `velt run` puts programs, and
//! a text that cannot be written.

#![cfg(unix)]

use std::os::unix::fs::{symlink, FileTypeExt};
use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

/// `velt <args>` in `dir`, with its temporary files in `dir/tmp`.
fn velt(dir: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("TMPDIR", dir.join("tmp"))
        .env_remove("CLICOLOR_FORCE")
        .output()
        .expect("run velt")
}

/// A directory with `main.velt`, an empty `tmp` and an empty `out`.
fn project() -> test_dir::TestDir {
    let dir = test_dir::TestDir::new();
    std::fs::create_dir(dir.path().join("tmp")).unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    std::fs::write(dir.path().join("main.velt"), "console.log(\"ran\");\n").unwrap();
    dir
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = (std::fs::read_dir(dir).unwrap())
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// What a failed build wrote to stderr.
fn refused(o: &Output) -> String {
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(1), "{err}");
    err
}

#[test]
fn a_program_for_the_null_device_is_built_and_thrown_away() {
    let p = project();
    let link = p.path().join("out/null");
    symlink("/dev/null", &link).unwrap();
    let builds: [&[&str]; 4] = [
        &["build", "main.velt", "-o", "out/null"],
        &["build", "main.velt", "--release", "-o", "out/null"],
        &["build", "main.velt", "--emit", "obj", "-o", "out/null"],
        &["build", "main.velt", "--json", "-o", "out/null"],
    ];
    for args in builds {
        let o = velt(p.path(), args);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{args:?}: {err}");
        let device = std::fs::metadata(&link).unwrap().file_type();
        assert!(device.is_char_device(), "{args:?}");
        assert_eq!(names(&p.path().join("out")), ["null"], "{args:?}");
        assert!(names(&p.path().join("tmp")).is_empty(), "{args:?}");
        if args.contains(&"--json") {
            let json: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
            assert!(json["executable"].is_null(), "{json}");
        }
    }

    // The errors of a program that doesn't compile are the build's.
    std::fs::write(p.path().join("main.velt"), "const n: number = \"s\";\n").unwrap();
    let err = refused(&velt(p.path(), &["build", "main.velt", "-o", "out/null"]));
    assert!(err.contains("mismatched types"), "{err}");
    assert!(names(&p.path().join("tmp")).is_empty());
}

#[test]
fn an_output_that_is_no_file_is_refused() {
    let p = project();
    let out = p.path().join("out");
    symlink("/dev/zero", out.join("zero")).unwrap();
    std::fs::create_dir(out.join("dir")).unwrap();
    let fifo = std::ffi::CString::new(out.join("fifo").to_str().unwrap()).unwrap();
    // SAFETY: a C string that lives through the call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let there = names(&out);
    for (name, what) in [
        ("zero", "a device, a pipe or a socket"),
        ("fifo", "a device, a pipe or a socket"),
        ("dir", "a directory"),
    ] {
        for emit in ["exe", "obj"] {
            let path = format!("out/{name}");
            let o = velt(
                p.path(),
                &["build", "main.velt", "--emit", emit, "-o", &path],
            );
            let err = refused(&o);
            assert!(
                err.contains(&format!(
                    "cannot write the output to `{path}`: it is {what}"
                )),
                "{err}"
            );
            assert_eq!(names(&out), there, "{path}");
        }
    }
    let file_type = |name: &str| std::fs::metadata(out.join(name)).unwrap().file_type();
    assert!(file_type("zero").is_char_device() && file_type("fifo").is_fifo());

    // A link to a file, or to nothing yet, is an output like any other.
    symlink("later", out.join("link")).unwrap();
    for _ in 0..2 {
        let o = velt(p.path(), &["build", "main.velt", "-o", "out/link"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

/// `--emit vir` and `--emit llvm` onto a full disk: what stands there is cut off, which must be said.
#[cfg(target_os = "linux")]
#[test]
fn a_text_that_cannot_be_written_is_an_error() {
    let p = project();
    for emit in ["--emit=vir", "--emit=llvm"] {
        let full = std::fs::OpenOptions::new().write(true).open("/dev/full");
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", emit, "main.velt"])
            .current_dir(p.path())
            .env_remove("CLICOLOR_FORCE")
            .stdout(full.unwrap())
            .output()
            .expect("run velt");
        let err = refused(&o);
        assert!(err.contains("error: cannot write the output: "), "{err}");
    }
}

/// Two files of one name in two directories are two programs to `velt run`: neither takes the
/// other's place below the current directory.
#[test]
fn files_of_two_directories_are_kept_apart() {
    let p = project();
    for dir in ["a", "b"] {
        std::fs::create_dir(p.path().join(dir)).unwrap();
        let text = format!("console.log(\"{dir}\");\n");
        std::fs::write(p.path().join(dir).join("main.velt"), text).unwrap();
    }
    for file in ["a/main.velt", "b/main.velt", "main.velt"] {
        let o = velt(p.path(), &["run", file]);
        assert!(o.status.success(), "{o:?}");
    }
    let built = p.path().join("target/velt");
    let mut said: Vec<String> = (names(&built).iter())
        .map(|n| match built.join(n).is_dir() {
            true => built.join(n).join("main"),
            false => built.join(n),
        })
        .filter(|f| f.file_name().is_some_and(|n| n == "main") && f.is_file())
        .map(|f| no_window::command(f).output().expect("run the program"))
        .map(|o| String::from_utf8(o.stdout).unwrap())
        .collect();
    said.sort();
    assert_eq!(said, ["a\n", "b\n", "ran\n"]);
}

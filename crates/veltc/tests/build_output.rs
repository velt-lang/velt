//! `velt build -o` to something that is no ordinary file: the null device takes a program that is
//! thrown away, as with `cc -o /dev/null`; a directory, a device or a pipe is refused. Neither puts a
//! file in its place or beside it. (Through a link to the device: a build that took its place would
//! break the machine for whoever runs the tests as root.)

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

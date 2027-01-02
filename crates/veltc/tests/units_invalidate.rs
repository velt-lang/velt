//! std's unit kept on disk (`VELT_UNITS=2` with `VELT_UNITS_DISK`, velt_sema `units::disk`,
//! #2943) is never served for a std it was not checked from: an edit of a std file the program
//! doesn't reach still makes the next check check std again, and a program that reaches the
//! edited file then sees what the edit added. Each case edits velt/compress's `index.velt`
//! (which a hello program doesn't load) in a copy of std.

mod no_window;
mod objects_of;
mod test_dir;

use std::path::{Path, PathBuf};

/// A copy of the repository's std under `to`.
fn copy_std(to: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let (src, dst) = (e.path(), to.join(e.file_name()));
            if src.is_dir() {
                copy(&src, &dst);
            } else {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }
    let std = to.join("std");
    copy(&from, &std);
    std
}

/// `velt check` of `src` by units over `std`, with std's unit kept in `disk`: whether it passed,
/// whether std's unit came from disk, and stderr.
fn check(dir: &Path, std: &Path, disk: &Path, src: &str) -> (bool, bool, String) {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_DECODE_TRACE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let loaded = said.contains("std's unit loaded from disk");
    (out.status.success(), loaded, said)
}

const HELLO: &str = "console.log(\"hi\");\n";

/// Fill std's unit with a hello program, apply `edit` to the std copy, and check: the hello
/// program again (std's unit not served: std changed), then `uses`, which reaches what the
/// edit added (it passes), then hello once more (the unit kept after the edit is served).
fn edited_std_is_checked_again(edit: &dyn Fn(&Path), uses: &str) {
    let dir = test_dir::TestDir::new();
    let std = copy_std(dir.path());
    let disk = dir.path().join("units");
    let (ok, loaded, said) = check(dir.path(), &std, &disk, HELLO);
    assert!(ok && !loaded, "{said}");
    let (ok, loaded, said) = check(dir.path(), &std, &disk, HELLO);
    assert!(ok && loaded, "the unit is served before the edit:\n{said}");
    edit(&std);
    let (ok, loaded, said) = check(dir.path(), &std, &disk, HELLO);
    assert!(ok, "{said}");
    assert!(
        !loaded,
        "std's unit of the std before the edit was served:\n{said}"
    );
    let (ok, _, said) = check(dir.path(), &std, &disk, uses);
    assert!(ok, "a program using what the edit added:\n{said}");
    let (ok, loaded, said) = check(dir.path(), &std, &disk, HELLO);
    assert!(
        ok && loaded,
        "the unit kept after the edit is served:\n{said}"
    );
}

/// Append `text` to velt/compress's index.
fn append_to_compress(std: &Path, text: &str) {
    let index = std.join("compress/index.velt");
    let mut src = std::fs::read_to_string(&index).unwrap();
    src.push_str(text);
    std::fs::write(&index, src).unwrap();
}

/// The edit imports a std file that didn't exist (a new import path).
#[test]
fn a_new_import_path_in_an_unreached_std_file_is_checked_again() {
    edited_std_is_checked_again(
        &|std| {
            std::fs::write(
                std.join("compress/brand_new.velt"),
                "export function brandNew(): number {\n  return 41;\n}\n",
            )
            .unwrap();
            append_to_compress(
                std,
                "export { brandNew } from \"velt/compress/brand_new\";\n",
            );
        },
        "import { brandNew } from \"velt/compress\";\nconsole.log(brandNew() + 1);\n",
    );
}

/// The edit adds an overloaded function (std's overload rewrite reads every std module).
#[test]
fn an_overload_added_in_an_unreached_std_file_is_checked_again() {
    edited_std_is_checked_again(
        &|std| {
            append_to_compress(
                std,
                "export function twice(x: string): string;\n\
                 export function twice(x: number): number;\n\
                 export function twice(x: string | number): string | number {\n  return x;\n}\n",
            )
        },
        "import { twice } from \"velt/compress\";\nconst s: string = twice(\"a\");\n\
         const n: number = twice(2);\nconsole.log(s, n);\n",
    );
}

/// The edit re-exports a function of another std module under a new name.
#[test]
fn a_re_export_added_in_an_unreached_std_file_is_checked_again() {
    edited_std_is_checked_again(
        &|std| {
            append_to_compress(
                std,
                "export { inflate as inflateAgain } from \"velt/compress/inflate/one_shot\";\n",
            )
        },
        "import { inflateAgain } from \"velt/compress\";\nconsole.log(typeof inflateAgain);\n",
    );
}

/// std's import map (`std/imports.velt`), which no module of std is: it says which file each
/// `#name` is, so std is another with another map.
#[test]
fn an_edit_of_std_s_import_map_is_checked_again() {
    edited_std_is_checked_again(
        &|std| {
            let map = std.join("imports.velt");
            let mut src = std::fs::read_to_string(&map).unwrap();
            src.push_str("// edited\n");
            std::fs::write(&map, src).unwrap();
        },
        HELLO,
    );
}

/// Every file of `dir` was changed an hour ago.
fn settle(dir: &Path) {
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        match e.path() {
            path if path.is_dir() => settle(&path),
            path => {
                let file = std::fs::File::options().write(true).open(path).unwrap();
                file.set_modified(hour_ago).unwrap();
            }
        }
    }
}

/// `velt build` by std's unit over `std` in `dir`: whether it compiled anything, and whether it hashed
/// a file of std for the unit's key.
fn build(dir: &Path, std: &Path, src: &str) -> (bool, bool) {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_UNITS", "always")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_UNITS_KEY_TRACE", "1")
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_BUILD_STAMP")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    let hashed = said.contains("velt-units: key part ");
    (
        !said.contains("the program is as it was built last"),
        hashed,
    )
}

/// The key of a std whose files have the sizes and times they had is told by these alone, and a build
/// that rests on them is no build of the same program once a file has another, though the program
/// doesn't load it.
#[test]
fn an_edit_of_an_unreached_std_file_is_seen_by_a_build_that_asked_no_file_s_hash() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let std = copy_std(dir);
    settle(&std);
    assert!(check(dir, &std, &dir.join("units"), HELLO).0);
    let edited = |n: u32| format!("{HELLO}console.log({n});\n");
    build(dir, &std, &edited(1));
    assert_eq!(build(dir, &std, &edited(2)), (true, false));
    assert_eq!(
        build(dir, &std, &edited(2)),
        (false, false),
        "nothing changed"
    );
    // The stamp has the files the program loaded, and one line for all others.
    let stamp = std::fs::read_to_string(
        objects_of::dir(dir, "main")
            .join(format!("main{}.build-stamp", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let files = stamp.lines().filter(|l| l.starts_with("file ")).count();
    assert!(files < 1000 && stamp.contains("\nstd-tree "), "{files}");
    append_to_compress(&std, "// edited\n");
    settle(&std);
    assert_eq!(build(dir, &std, &edited(2)), (true, true));
    // The same size and another time.
    assert_eq!(build(dir, &std, &edited(3)), (true, false));
    let index = std.join("compress/index.velt");
    let file = std::fs::File::options().write(true).open(index).unwrap();
    let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    file.set_modified(day_ago).unwrap();
    assert_eq!(build(dir, &std, &edited(3)), (true, true));
    // A file more, and the same less.
    let more = std.join("compress/brand_new.velt");
    assert_eq!(build(dir, &std, &edited(4)), (true, false));
    std::fs::write(
        &more,
        "export function brandNew(): number {\n  return 41;\n}\n",
    )
    .unwrap();
    settle(&std);
    assert_eq!(build(dir, &std, &edited(4)), (true, true));
    assert_eq!(build(dir, &std, &edited(5)), (true, false));
    std::fs::remove_file(more).unwrap();
    assert!(build(dir, &std, &edited(5)).0);
}

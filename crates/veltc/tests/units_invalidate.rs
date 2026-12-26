//! std's unit kept on disk (`VELT_UNITS=2` with `VELT_UNITS_DISK`, velt_sema `units::disk`,
//! #2943) is never served for a std it was not checked from: an edit of a std file the program
//! doesn't reach still makes the next check check std again, and a program that reaches the
//! edited file then sees what the edit added. Each case edits velt/compress's `index.velt`
//! (which a hello program doesn't load) in a copy of std.

mod no_window;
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

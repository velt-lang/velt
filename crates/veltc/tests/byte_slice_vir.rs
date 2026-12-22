//! std's `byteSlice` (std/lang/string/byte_slice.velt), the cut of every `slice` and of JSON's
//! strings, copies a short piece itself: what needs a string of its own or a buffer is out of
//! line (`longPiece`), so a release build's `byteSlice` saves no registers and clears no strings
//! for a piece that needs neither.

mod no_window;
mod test_dir;

/// The release VIR of a program that slices strings.
fn release_vir() -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(
        dir.path().join("main.velt"),
        "function main() {\n\
           const s = \"abc\".repeat(40);\n\
           console.log(s.slice(2, 7), s.slice(2, 90));\n\
         }\n",
    )
    .unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--emit", "vir", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The text of the function whose symbol ends in `name`.
fn function<'a>(vir: &'a str, name: &str) -> &'a str {
    let head = format!("{name}(");
    let mut parts = vir.split("\nfn#").skip(1);
    parts
        .find(|f| f.lines().next().is_some_and(|l| l.contains(&head)))
        .unwrap_or_else(|| panic!("no function `{name}` in\n{vir}"))
}

#[test]
fn byte_slice_makes_and_drops_no_string_of_its_own() {
    let vir = release_vir();
    // Dropping a string, and the string builder of a copy in a buffer.
    let own = |f: &str| f.contains("strDrop") || f.contains("strbuf");
    let short = function(&vir, "byte__sliceN9byteSlice");
    assert!(!own(short), "{short}");
    // The names are the ones this looks for: the long piece's function has them.
    assert!(own(function(&vir, "byte__sliceN9longPiece")), "{vir}");
}

//! Anyone can write `BTreeMap`: its sources (std/collections/btree_map.velt and btree/*.velt) use
//! only what any program can use, no std-only intrinsics or runtime declarations. The test
//! copies them out of std as plain modules of a program (imports made relative), and runs the
//! map's golden (tests/golden/std/btree_map.velt) against the copy: a program may not import the
//! intrinsics (`velt/lang/intrinsics`) or declare runtime functions, so it builds only if the
//! map does neither, and it prints the golden's output only if the copy is the same map.

use std::path::Path;

mod no_window;
mod test_dir;

/// `src` with the std module paths of the map's files made relative to a file in `here`
/// (`""` for the map's own directory, `"btree/"` for its parts), and its imports of other std
/// modules' internal files made imports of those modules, as a program writes them
/// (`velt/mem/blank` → `velt/mem`: a program imports only modules).
fn relative(src: &str, here: &str, std: &Path) -> String {
    let parts = if here.is_empty() { "./btree/" } else { "./" };
    // std's code imports the prelude modules loaded on use that it calls (std/prelude/on_use.velt);
    // a program's own code that names one of their members has it without an import.
    let src: String = (src.lines())
        .filter(|l| !l.starts_with("import \"velt/prelude/"))
        .map(|l| format!("{l}\n"))
        .collect();
    let src = src
        .replace("\"velt/collections/btree/", &format!("\"{parts}"))
        .replace("\"velt/collections\"", "\"./btree_map\"");
    let mut out = String::new();
    let mut rest = src.as_str();
    while let Some(at) = rest.find("\"velt/") {
        out.push_str(&rest[..at + 1]);
        rest = &rest[at + 1..];
        let end = rest.find('"').unwrap_or(rest.len());
        let spec = &rest[..end];
        let rel = &spec["velt/".len()..];
        let file = format!("{rel}.velt");
        let module = match std.join(rel).join("index.velt").is_file() {
            true => None,
            false => velt_common::std_modules::owner(&file, &|d| {
                std.join(d).join("index.velt").is_file()
            }),
        };
        match module {
            Some(m) => out.push_str(&format!("velt/{m}")),
            None => out.push_str(spec),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[test]
fn the_btree_map_builds_and_runs_as_a_program_s_own_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = test_dir::TestDir::new();
    let parts = dir.path().join("btree");
    std::fs::create_dir_all(&parts).unwrap();
    let map = std::fs::read_to_string(root.join("std/collections/btree_map.velt")).unwrap();
    std::fs::write(
        dir.path().join("btree_map.velt"),
        relative(&map, "", &root.join("std")),
    )
    .unwrap();
    for entry in std::fs::read_dir(root.join("std/collections/btree"))
        .unwrap()
        .flatten()
    {
        let src = std::fs::read_to_string(entry.path()).unwrap();
        std::fs::write(
            parts.join(entry.file_name()),
            relative(&src, "btree/", &root.join("std")),
        )
        .unwrap();
    }
    let golden = std::fs::read_to_string(root.join("tests/golden/std/btree_map.velt")).unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, relative(&golden, "", &root.join("std"))).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", main.to_str().unwrap()])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the copied map failed:\n{stderr}");
    let want = std::fs::read_to_string(root.join("tests/golden/std/btree_map.out")).unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{stderr}");
}

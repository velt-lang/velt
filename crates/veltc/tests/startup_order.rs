//! The startup order list (crates/velt_link/startup_order/linux.txt) names functions the HTTP
//! hello server still has. The release link on Linux puts them first in `.text` and skips a name
//! the program doesn't have, so a list older than the code never breaks a build: it only orders
//! less, and an idle server keeps more of its program resident again. This test fails first.

#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::path::Path;

mod no_window;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The names of the functions `ir` defines.
fn defined(ir: &str) -> HashSet<String> {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| {
            let at = &l[l.find('@')? + 1..];
            Some(match at.strip_prefix('"') {
                Some(quoted) => quoted[..quoted.find('"')?].to_string(),
                None => at[..at.find('(')?].to_string(),
            })
        })
        .collect()
}

#[test]
fn the_startup_order_names_functions_the_hello_server_has() {
    let list =
        std::fs::read_to_string(manifest().join("../velt_link/startup_order/linux.txt")).unwrap();
    let dir = test_dir::TestDir::new();
    let server = manifest().join("../../packages/http-server");
    let at = server.to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.path().join("package.velt"),
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"startup-order\",\n  version: \"0.0.0\",\n  dependencies: {{ \"velt/net/http/server\": {{ path: \"{at}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
    let hello = std::fs::read_to_string(manifest().join("../../examples/http_hello.velt")).unwrap();
    std::fs::write(dir.path().join("main.velt"), hello).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "--emit", "llvm"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let have = defined(&String::from_utf8_lossy(&out.stdout));
    // The compiler's own names (std, packages, generated helpers); the C runtime's (mimalloc,
    // crt) are not in the program's IR.
    let ours: Vec<&str> = list
        .lines()
        .filter(|n| n.starts_with("_V") || n.starts_with("_G"))
        .collect();
    let missing: Vec<&&str> = ours.iter().filter(|n| !have.contains(**n)).collect();
    assert!(
        ours.len() > 100,
        "{} of the compiler's names in the list",
        ours.len()
    );
    assert!(
        missing.len() * 10 <= ours.len(),
        "{} of the {} names in the startup order list are not in the hello server: regenerate \
         it (bench/startup_order/gen.sh). Missing: {missing:?}",
        missing.len(),
        ours.len()
    );
}

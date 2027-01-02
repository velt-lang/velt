//! The startup order list (crates/velt_link/startup_order/linux.txt) names functions the two HTTP
//! servers it was made from still have. The release link on Linux puts them first in `.text` and skips a name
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

/// `examples/http_hello.velt` in a directory of its own, as `main.velt` of a package.
fn hello_server() -> test_dir::TestDir {
    server("examples/http_hello.velt")
}

/// The repository's server `source` in a directory of its own, as `main.velt` of a package.
fn server(source: &str) -> test_dir::TestDir {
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
    let source = std::fs::read_to_string(manifest().join("../..").join(source)).unwrap();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    dir
}

#[test]
fn the_startup_order_names_functions_its_servers_have() {
    let list =
        std::fs::read_to_string(manifest().join("../velt_link/startup_order/linux.txt")).unwrap();
    let mut have = HashSet::new();
    for source in ["examples/http_hello.velt", "bench/startup_order/app.velt"] {
        let dir = server(source);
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
        have.extend(defined(&String::from_utf8_lossy(&out.stdout)));
    }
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
        "{} of the {} names in the startup order list are in neither server: regenerate \
         it (bench/startup_order/gen.sh). Missing: {missing:?}",
        missing.len(),
        ours.len()
    );
}

/// A server that neither fetches nor accepts a WebSocket compiles none of what those use of std:
/// a response holds a fetched body, and a request's response its WebSocket, behind an interface
/// that only the code making one fills in.
#[test]
fn the_hello_server_reaches_no_decoder_and_no_websocket() {
    let dir = hello_server();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    let symbols: std::collections::BTreeSet<&str> = vir
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.starts_with("_V3std"))
        .collect();
    assert!(symbols.len() > 1000, "{} of std's functions", symbols.len());
    let never = ["brotli", "inflate", "P9websocketP", "P5fetchP6clientP2h2"];
    let reached: Vec<&&str> = (symbols.iter())
        .filter(|s| never.iter().any(|n| s.contains(n)))
        .collect();
    assert!(reached.is_empty(), "{reached:?}");
}

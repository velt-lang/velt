//! A server that accepts no WebSocket has no code for one in its program: what the server does
//! when a handler fails must not bring in the writer, the frames and the topics of
//! `velt/net/websocket`. The keep-alive's object, which every server makes, is a few functions.

mod no_window;
mod test_dir;

/// The functions of `velt/net/websocket` in the program of a server with this handler, whose
/// module starts with `imports`.
fn websocket_functions(imports: &str, handler: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    let server =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server");
    let at = server.to_string_lossy().replace('\\', "/");
    let package = format!(
        "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"server\",\n  version: \"0.0.0\",\n  dependencies: {{ \"http-server\": {{ path: \"{at}\" }} }},\n}};\n"
    );
    std::fs::write(dir.path().join("package.velt"), package).unwrap();
    let main = format!(
        "import {{ serveHttp }} from \"http-server\";\n{imports}\n\
         await serveHttp({{ port: 0 }}, async (req, res) => {{\n  {handler}\n}});\n"
    );
    std::fs::write(dir.path().join("main.velt"), main).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit=vir", "main.velt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("fn#") && l.contains(" _V3stdP3netP9websocket"))
        .map(String::from)
        .collect()
}

#[test]
fn a_server_without_websockets_has_no_code_that_writes_to_one() {
    let writes = |f: &String| f.contains("P6writer") || f.contains("P5frame");
    let none = websocket_functions("", "res.send(\"hello\");");
    let of_writing: Vec<_> = none.iter().filter(|f| writes(f)).collect();
    assert!(of_writing.is_empty(), "{of_writing:#?}");
    // The names are still those: a server that accepts one has them.
    let some = websocket_functions(
        "import { acceptWebSocket } from \"http-server/websocket\";\n",
        "acceptWebSocket(req, res);",
    );
    assert!(some.iter().any(writes), "{some:#?}");
}

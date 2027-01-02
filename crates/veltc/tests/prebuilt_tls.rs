//! The TLS engine as one prebuilt object of native debug builds (velt_common `std_hooks/prebuilt.rs`
//! `TLS`, #7066): where the build cache holds it, a program with TLS streams calls its entry points
//! and compiles neither the engine nor the crypto. Same output with the object or without, for a
//! connection that works and ones that fail. A release build compiles the
//! engine in (`std_hooks/prebuilt_tests.rs`).

use std::path::Path;
use std::process::Output;

mod dev_takes_it;
mod no_window;
// Its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;

/// A server and clients over loopback: echoes in pieces and in bulk, the protocol ALPN picks,
/// an untrusted certificate, one for another name, a server that isn't one, and a key that isn't PEM.
const PROGRAM: &str = r#"import { connectTls, listen, listenTls, TcpStream } from "velt/net";
import { TEST_CA, TEST_CERT, TEST_KEY } from "./_tls";

async function echo(conn: TcpStream) {
  try {
    while (true) {
      const chunk = await conn.read();
      if (chunk.length == 0) {
        break;
      }
      await conn.writeBytes(chunk);
    }
    conn.shutdown();
  } catch (e) {
    // A client that gave up.
  }
  conn.close();
}

async function main() {
  const server = await listenTls("127.0.0.1:0", {
    cert: TEST_CERT,
    key: TEST_KEY,
    alpn: ["b", "a"],
  });
  spawn(async () => {
    while (true) {
      const conn = await server.accept();
      spawn(echo(conn));
    }
  });
  const c = await connectTls(`localhost:${server.port}`, { ca: TEST_CA, alpn: ["a", "b"] });
  console.log("alpn", await c.alpnProtocol());
  for (const size of [1, 20000, 300000]) {
    const sent = Buffer.alloc(size);
    const writing = c.writeBytes(sent);
    let got = 0;
    while (got < size) {
      got += (await c.read()).length;
    }
    await writing;
    console.log("echoed", got);
  }
  c.shutdown();
  console.log("end", (await c.read()).length);
  c.close();
  try {
    await connectTls(`localhost:${server.port}`);
  } catch (e) {
    console.log(`${e}`);
  }
  // A name made as the program runs, too long to be held in place: the program's to free.
  for (let i = 0; i < 20; i++) {
    const serverName = `${"long".repeat(12)}${i}.example`;
    try {
      await connectTls(`localhost:${server.port}`, { ca: TEST_CA, serverName });
    } catch (e) {
      console.log(`${e}`, serverName);
    }
  }
  const plain = await listen("127.0.0.1:0");
  spawn(async () => {
    const conn = await plain.accept();
    await conn.write("HTTP/1.1 400 Bad Request\r\n\r\n");
    conn.shutdown();
  });
  try {
    await connectTls(`localhost:${plain.port}`, { ca: TEST_CA });
  } catch (e) {
    console.log(`${e}`);
  }
  try {
    await listenTls("127.0.0.1:0", { cert: TEST_CERT, key: "no key" });
  } catch (e) {
    console.log(`${e}`);
  }
  process.exit(0);
}
"#;

/// `file` built in `dir` with its cache there, `VELT_PREBUILT_HOOKS` set to `hooks`; what it said.
fn build(dir: &Path, hooks: &str, options: &[&str]) -> Output {
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .args(options)
        .args(["main.velt", "-o", "main"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_PREBUILT_HOOKS", hooks)
        .env("VELT_STD_OBJECT_STATS", "1")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o
}

/// The program's output with one worker and with four.
fn run(dir: &Path) -> [String; 2] {
    ["1", "4"].map(|threads| {
        let exe = dir
            .join("main")
            .with_extension(std::env::consts::EXE_EXTENSION);
        let o = no_window::command(exe.to_str().unwrap())
            .env("VELT_THREADS", threads)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
    })
}

/// Does what a build said show that it links the TLS engine's object?
fn takes_it(o: &Output) -> bool {
    String::from_utf8_lossy(&o.stderr)
        .lines()
        .any(|l| l.contains("std/net/tls/engine_") && l.contains("object found"))
}

/// How many functions a verbose build compiled or took from the build cache.
fn functions(o: &Output) -> usize {
    let err = String::from_utf8_lossy(&o.stderr);
    let line = err
        .lines()
        .find(|l| l.contains("functions from the build cache"));
    let words: Vec<&str> = line.expect("the codegen line").split_whitespace().collect();
    let at = words.iter().position(|w| *w == "of").unwrap();
    words[at + 1].parse().unwrap()
}

#[test]
fn a_debug_build_takes_the_tls_engine_from_its_object() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: needs clang; skipping");
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let certs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std/_tls.velt");
    std::fs::copy(certs, dir.join("_tls.velt")).unwrap();
    std::fs::write(dir.join("main.velt"), PROGRAM).unwrap();
    let without = build(dir, "0", &["-v"]);
    assert!(!takes_it(&without));
    let [want, four] = run(dir);
    assert_eq!(want, four);
    for line in [
        "alpn b\n",
        "echoed 300000\n",
        "end 0\n",
        "TLS: unable to verify",
    ] {
        assert!(want.contains(line), "{line}: {want}");
    }
    build(dir, "fill", &[]);
    let with = build(dir, "1", &["-v"]);
    assert!(takes_it(&with), "{}", String::from_utf8_lossy(&with.stderr));
    assert_eq!(run(dir), [want.clone(), want.clone()]);
    // Neither the engine nor the crypto is in what the program compiles.
    let (with, without) = (functions(&with), functions(&without));
    assert!(with + 400 < without, "{with} functions, {without} without");
    dev_takes_it::dev_takes_it(dir, |l| l.contains("std/net/tls/engine_"), &want);
}

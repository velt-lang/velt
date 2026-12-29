//! `velt dev` told to end while it has a package installed, before the first build: it ends at once, the
//! install with it, and the next start installs what is missing.
#![cfg(unix)]

mod no_window;
mod processes;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod velt_cli;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use reload_support::{Dev, Mark};
use sha2::{Digest, Sha256};

/// The hang guard of a wait.
const GUARD: Duration = Duration::from_secs(60);

/// The package `lib` as an archive.
fn archive(dir: &Path) -> Vec<u8> {
    std::fs::create_dir_all(dir.join("lib/src")).unwrap();
    let manifest = "export const pkg: Package = { name: \"lib\", version: \"1.0.0\" };\n";
    std::fs::write(dir.join("lib/package.velt"), manifest).unwrap();
    std::fs::write(dir.join("lib/src/lib.velt"), "export const v = 41;\n").unwrap();
    // To a file: into a pipe macOS's tar fills the last block with zeros after the archive's end.
    let out = Command::new("tar")
        .args(["-czf", "lib.tar.gz", "lib"])
        .current_dir(dir)
        .output()
        .expect("tar");
    assert!(out.status.success(), "{out:?}");
    std::fs::read(dir.join("lib.tar.gz")).unwrap()
}

/// Answers each request with `body`; the first gets half of it, and `half` is told then.
fn serve(server: TcpListener, body: Vec<u8>, half: Sender<TcpStream>) {
    for (n, stream) in server.incoming().enumerate() {
        let mut stream = stream.expect("a request");
        let mut asked = vec![];
        while !asked.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                break;
            }
            asked.push(byte[0]);
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        match n {
            0 => {
                let _ = stream.write_all(&body[..body.len() / 2]);
                // Kept open: the rest never comes.
                let _ = half.send(stream);
            }
            _ => drop(stream.write_all(&body)),
        }
    }
}

#[test]
fn sigterm_ends_an_install_and_the_next_start_is_whole() {
    let dir = test_dir::TestDir::new();
    let app = dir.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let (tell, half) = channel();
    let body = archive(dir.path());
    let sum: String = (Sha256::digest(&body).iter())
        .map(|b| format!("{b:02x}"))
        .collect();
    std::thread::spawn(move || serve(server, body, tell));
    let manifest = format!("export const pkg: Package = {{ name: \"app\", version: \"0.1.0\", dependencies: {{ lib: {{ url: \"http://127.0.0.1:{port}/lib.tar.gz\", sha256: \"{sum}\", strip: 1 }} }} }};\n");
    std::fs::write(app.join("package.velt"), manifest).unwrap();
    let main = "import { v } from \"lib\";
async function main() { while (v > 0) { console.log(`got ${v}`); await sleep(50); } }
";
    std::fs::write(app.join("main.velt"), main).unwrap();
    let home = dir.path().join("home");
    let env = [
        ("VELT_CLI", velt_cli::program().to_str().unwrap()),
        ("VELT_COMPILER", env!("CARGO_BIN_EXE_velt")),
        ("VELT_HOME", home.to_str().unwrap()),
        ("NO_PROXY", "127.0.0.1"),
    ];

    let mut dev = Dev::start_with_env(&app, &[], &env);
    let _rest = (half.recv_timeout(GUARD))
        .unwrap_or_else(|e| panic!("no download: {e}: {:?}", dev.stderr_since(Mark::default())));
    let installs = processes::started_by(dev.id());
    assert_eq!(installs.len(), 1, "{installs:?}");
    dev.signal(libc::SIGTERM);
    // Without an end to the wait for the install this never comes: the download is never done.
    assert_eq!(dev.wait_exit(GUARD), Some(128 + libc::SIGTERM));
    let at = Instant::now();
    while installs.iter().any(|&pid| processes::runs(pid)) {
        assert!(at.elapsed() < GUARD, "the install outlived `velt dev`");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !app.join("velt.lock.json").exists(),
        "a lock of half an install"
    );

    let dev = Dev::start_with_env(&app, &[], &env);
    let ok = |r: Result<Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(Mark::default(), "velt dev: started"));
    dev.wait_stdout(Mark::default(), "got 41")
        .unwrap_or_else(|e| panic!("{e}"));
}

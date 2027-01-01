//! The dev channel's listener handover, between the supervisor's side (`veltc::dev::handover`)
//! and the program's, which is std's (std/dev/handover_posix.velt, handover_win32.velt): a built
//! program under `VELT_DEV_SOCKET` serves the socket the supervisor bound, a connection made before
//! the program started waits in its backlog and is accepted, an `err` reply fails the `listen`
//! with its message, and a channel nobody serves fails it as "cannot reach the supervisor". On
//! Linux the program's sockets (the channel's and the listener received) are close-on-exec, so a
//! child it spawns holds neither.

use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use no_window::command;
use veltc::dev::handover::{self, Request, Server};
use veltc::driver::{self, Artifact, BuildOptions, Session};

mod no_window;
mod test_dir;

const PROGRAM: &str = r#"import { listen } from "velt/net";

async function main() {
  const l = await listen("127.0.0.1:0");
  console.log(`port ${l.port}`);
  const s = await l.accept();
  console.log("accepted");
  s.close();
  try {
    await listen("127.0.0.1:1");
    console.log("listened on the refused address");
  } catch (e) {
    console.log(`refused: ${e.message}`);
  }
  l.close();
}
"#;

/// The address the test's supervisor refuses, and its message.
const REFUSED: &str = "127.0.0.1:1";
const REFUSAL: &str = "this address is not handed over";

/// Builds [`PROGRAM`], as `velt dev --exe` does when it is `supervised`.
fn build(dir: &Path, supervised: bool) -> PathBuf {
    let input = dir.join("served.velt");
    std::fs::write(&input, PROGRAM).unwrap();
    let opts = BuildOptions {
        input,
        output: Some(dir.join(format!("served{}", std::env::consts::EXE_SUFFIX))),
        supervised,
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    match driver::build(&mut sess, &opts) {
        Ok(Artifact::Executable(exe)) => exe,
        other => panic!("{other:?}\n{}", sess.render_diagnostics()),
    }
}

/// How long the program may run: a regression that leaves it (or the test's supervisor) waiting
/// fails the test with what it printed, instead of hanging it.
const LIMIT: Duration = Duration::from_secs(60);

/// Runs `exe` with `VELT_DEV_SOCKET=socket` and gives its output (stdout, then stderr); killed
/// after [`LIMIT`].
fn run(exe: &Path, socket: &std::ffi::OsStr) -> (String, String) {
    let mut child = command(exe)
        .env("VELT_DEV_SOCKET", socket)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let drain = |mut r: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut b = vec![];
            let _ = r.read_to_end(&mut b);
            String::from_utf8_lossy(&b).replace("\r\n", "\n")
        })
    };
    let out = drain(Box::new(child.stdout.take().unwrap()));
    let err = drain(Box::new(child.stderr.take().unwrap()));
    let deadline = Instant::now() + LIMIT;
    let mut timed_out = false;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    assert!(!timed_out, "still running after {LIMIT:?}:\n{out}{err}");
    (out, err)
}

/// The socket descriptors of process `pid` that are not close-on-exec (Linux: `/proc`), as
/// `<fd>: <flags>` (octal, as fdinfo gives them).
#[cfg(target_os = "linux")]
fn inherited_sockets(pid: u32) -> Vec<String> {
    let mut found = vec![];
    for entry in std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap() {
        let fd = entry.unwrap().file_name().to_string_lossy().into_owned();
        let link = std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap_or_default();
        if !link.to_string_lossy().starts_with("socket:") {
            continue;
        }
        let info = std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{fd}")).unwrap_or_default();
        let flags = info
            .lines()
            .find_map(|l| l.strip_prefix("flags:"))
            .map(|f| f.trim().to_string())
            .unwrap_or_default();
        // `O_CLOEXEC` is 02000000.
        if u32::from_str_radix(&flags, 8).is_ok_and(|f| f & 0o2000000 == 0) {
            found.push(format!("{fd}: {flags}"));
        }
    }
    found
}

#[test]
fn a_program_serves_the_socket_the_supervisor_hands_over() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), true);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Made before the program runs: it waits in the backlog of the socket handed over.
    let mut early = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut server = Server::bind().unwrap();
    let socket = server.name().to_os_string();
    let supervisor = thread::spawn(move || {
        let mut asked = vec![];
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut inherited: Vec<String> = vec![];
        for _ in 0..2 {
            let stream = server.accept().unwrap();
            // While the program waits for the reply: its channel socket, and at the second
            // request the listener it received at the first, are close-on-exec.
            #[cfg(target_os = "linux")]
            inherited.extend(inherited_sockets(handover::peer_pid(&stream).unwrap()));
            match handover::read_request(&stream).unwrap() {
                Request::Listen(addr, 0) if addr == REFUSED => {
                    handover::reply_err(&stream, REFUSAL).unwrap();
                    asked.push(addr);
                }
                Request::Listen(addr, 0) => {
                    handover::reply_ok(&stream, &listener).unwrap();
                    asked.push(addr);
                }
                other => panic!("unexpected request {other:?}"),
            }
        }
        (asked, inherited)
    });
    let (out, err) = run(&exe, &socket);
    assert_eq!(
        out,
        format!("port {port}\naccepted\nrefused: {REFUSAL}\n"),
        "{err}"
    );
    let (asked, inherited) = supervisor.join().unwrap();
    assert_eq!(asked, ["127.0.0.1:0", REFUSED]);
    assert!(inherited.is_empty(), "a child would inherit: {inherited:?}");
    // The program's end closed the connection it accepted.
    early
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut rest = vec![];
    assert_eq!(early.read_to_end(&mut rest).unwrap(), 0);
}

#[test]
fn a_channel_nobody_serves_fails_the_listen() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), true);
    let socket = if cfg!(windows) {
        r"\\.\pipe\velt-dev-nobody-serves-this".into()
    } else {
        dir.path().join("nobody.sock").into_os_string()
    };
    let (out, err) = run(&exe, &socket);
    assert_eq!(out, "", "{err}");
    assert!(
        err.contains("velt dev: cannot reach the supervisor: "),
        "{err}"
    );
}

/// A server that a program under `velt dev` starts has the channel's name in its environment too, and
/// its listeners are its own: only a program that `velt dev` built has the code that asks for others.
#[test]
fn a_program_velt_dev_did_not_build_listens_itself() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), false);
    let mut child = command(&exe)
        .env("VELT_DEV_SOCKET", "nobody-serves-this")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    std::io::BufRead::read_line(&mut out, &mut line).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    let port = line.trim().strip_prefix("port ").expect("listens");
    assert_ne!(port.parse::<u16>().unwrap(), 0);
}

/// Of the supervisor's part no other program has any code, and so none of what it reaches.
#[test]
fn only_a_program_velt_dev_builds_has_the_code() {
    for supervised in [false, true] {
        let opts = BuildOptions {
            input: PathBuf::from("main.velt"),
            root_source: Some(PROGRAM.to_string()),
            supervised,
            ..BuildOptions::default()
        };
        let mut sess = Session::new();
        let program = driver::compile(&mut sess, &opts)
            .unwrap_or_else(|e| panic!("{e:?}\n{}", sess.render_diagnostics()));
        let has = |name: &str| program.funcs.iter().any(|f| f.symbol.contains(name));
        assert!(has("listenOn"));
        for name in ["tcp__handed", "fd__handed", "handover__"] {
            assert_eq!(has(name), supervised, "{name}");
        }
    }
}

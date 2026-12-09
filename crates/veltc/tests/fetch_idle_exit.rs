//! A program whose last `fetch` is done ends at once, as Node's (#3964): the connection it keeps
//! for the next request (an HTTP/2 session for `https:`, a pooled HTTP/1.1 connection for
//! `http:`) does not keep the process alive. The server runs in a process of its own, so its
//! connection stays open after the client's last response (a server in the client's process
//! would keep that process alive itself, and closing it would close the connection). The
//! client's two requests share one connection (the server names the client's address), and the
//! server, which only listens, is still running after the client ended.
//!
//! The client's other cases, each after a first request: a response of 3 MiB it never reads
//! (more than the HTTP/2 stream window, so the stream ends only when the dropped response cancels
//! it, after which the server sends nothing), a second request answered after 500 ms (it keeps
//! the process alive until then, on the same connection), and an abort as its last action.
//!
//! With the debug runtime's counters (`VELT_RC_STATS=1`) the end gives the idle session back
//! first, so its blocks are freed as the rest (`blocks=A/F` with A == F).
//!
//! The HTTP/2 client session's wait for its server kept the process alive until the session's
//! idle close, 4 s after the last response. Each client run is therefore timed against a control
//! started at the same moment: the same client, which ends with `process.exit(0)` after its last
//! output, so it never waits for an idle connection. A stall of the machine or of the server
//! slows both (on a loaded Windows machine every client process slowed together, to 8.7 s, #4670);
//! the idle wait slows the client alone, by about 4 s. The client must end within `MARGIN` of its
//! control; a pair that misses is run again, up to `TRIES` times, as the idle wait misses every
//! time. A minute is only a hang guard.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn exe_name(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", if cfg!(windows) { ".exe" } else { "" }))
}

/// `velt build` in `dir` (`file`: that file; None: the package there) to `exe`.
fn build(dir: &Path, file: Option<&str>, exe: &Path) {
    let mut cmd = command(env!("CARGO_BIN_EXE_velt"));
    cmd.arg("build");
    if let Some(f) = file {
        cmd.arg(dir.join(f));
    }
    let o = cmd.arg("-o").arg(exe).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

// timing: how much longer the client runs than its control is what this test checks (the bug
// kept it alive 4 s after its last response; the control ends at its last output).
const MARGIN: Duration = Duration::from_millis(2000);

/// Runs of a pair whose client missed `MARGIN` (the idle wait misses every one).
const TRIES: usize = 3;

const SERVER: &str = r#"import { HttpRequest, HttpResponse, serveHttp } from "http-server";
import { TEST_CERT, TEST_KEY } from "./_tls";

import { delay } from "velt/time";

// Every response names the client's address: one connection, one client port.
async function handler(req: HttpRequest, res: HttpResponse) {
  if (req.pathIs("/big")) {
    res.sendBytes(new Array<u8>(3145728).fill(120));
    return;
  }
  if (req.pathIs("/slow")) {
    // timing: keeps the request pending; the client must stay alive for it
    await delay(500);
  }
  res.send(req.remoteAddr());
}

async function main() {
  const tls = await serveHttp({ port: 0, tls: { cert: TEST_CERT, key: TEST_KEY } }, handler);
  const plain = await serveHttp({ port: 0 }, handler);
  console.error(`${tls.port} ${plain.port}`);
}
"#;

const CLIENT: &str = r#"import { TEST_CA } from "./_tls";
import { AbortController } from "velt/task";

const base = process.argv[2];
const mode = process.argv[3];
const a = await (await fetch(base, { ca: TEST_CA })).text();
if (mode == "unread") {
  const r = await fetch(`${base}big`, { ca: TEST_CA });
  console.log(`unread ${r.status}`);
} else if (mode == "abort") {
  const ac = new AbortController();
  const p = fetch(`${base}slow`, { ca: TEST_CA, signal: ac.signal });
  ac.abort();
  try {
    await p;
    console.log("not aborted");
  } catch (e) {
    console.log("aborted");
  }
} else {
  const b = await (await fetch(`${base}${mode == "slow" ? "slow" : ""}`, { ca: TEST_CA })).text();
  console.log(a == b ? "one connection" : `two connections: ${a} ${b}`);
}
// The control (fetch_idle_exit.rs `run_pair`): ends here, whatever its connection waits for.
if (process.argv.length > 4 && process.argv[4] == "control") {
  process.exit(0);
}
"#;

/// The client's cases (its second argument) and what each prints.
const CASES: &[(&str, &str)] = &[
    ("two", "one connection\n"),
    ("unread", "unread 200\n"),
    ("slow", "one connection\n"),
    ("abort", "aborted\n"),
];

/// The server, built and started: the process and its two ports (https, http).
fn start_server(dir: &Path, tls: &str) -> (Child, String, String) {
    let server = manifest().join("../../packages/http-server");
    let at = server.to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.join("package.velt"),
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"idle-server\",\n  version: \"0.0.0\",\n  dependencies: {{ \"http-server\": {{ path: \"{at}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/_tls.velt"), tls).unwrap();
    std::fs::write(dir.join("src/main.velt"), SERVER).unwrap();
    let exe = exe_name(dir, "idle-server");
    build(dir, None, &exe);
    let mut child = command(&exe)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let mut ports = line.split_whitespace().map(str::to_string);
    match (ports.next(), ports.next()) {
        (Some(a), Some(b)) => (child, a, b),
        _ => {
            let _ = child.kill();
            panic!("the server printed no ports: {line:?}");
        }
    }
}

/// One client run: its stdout, its stderr and how long it ran.
struct Run {
    out: String,
    err: String,
    took: Duration,
}

/// `exe url case` with `threads` workers (`stats`: with the counters), and at the same moment its
/// control (`exe url case control`, which ends at its last output): the two runs (killed after a
/// minute).
fn run_pair(exe: &Path, url: &str, case: &str, threads: u32, stats: bool) -> (Run, Run) {
    let spawn = |control: bool| {
        let mut cmd = command(exe);
        if stats {
            cmd.env("VELT_RC_STATS", "1");
        }
        cmd.arg(url).arg(case);
        if control {
            cmd.arg("control");
        }
        cmd.env("VELT_THREADS", threads.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let start = Instant::now();
    let mut children = [spawn(false), spawn(true)];
    let mut took: [Option<Duration>; 2] = [None, None];
    // A watchdog, not a synchronization: a client that never ends would hang the test run.
    while took.iter().any(Option::is_none) {
        for (c, t) in children.iter_mut().zip(took.iter_mut()) {
            if t.is_none() && c.try_wait().unwrap().is_some() {
                *t = Some(start.elapsed());
            }
        }
        if start.elapsed() > Duration::from_secs(60) {
            for c in &mut children {
                let _ = c.kill();
            }
            panic!("{url} {case} (threads {threads}): still running after a minute");
        }
        // timing: polls for the exits the watchdog above bounds.
        std::thread::sleep(Duration::from_millis(2));
    }
    let [client, control] = children;
    let run = |c: std::process::Child, took: Duration, what: &str| {
        let o = c.wait_with_output().unwrap();
        assert!(
            o.status.success(),
            "{url} {case} (threads {threads}, {what}): {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        Run {
            out: String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
            took,
        }
    };
    (
        run(client, took[0].unwrap(), "client"),
        run(control, took[1].unwrap(), "control"),
    )
}

/// [`run_pair`] until the client ends within `MARGIN` of its control, `TRIES` times at most: the
/// last client run, and each missed try's times (client, control; empty when none missed last).
fn run_client(exe: &Path, url: &str, case: &str, threads: u32, stats: bool) -> (Run, String) {
    let mut missed = String::new();
    let mut tries = 0;
    loop {
        tries += 1;
        let (client, control) = run_pair(exe, url, case, threads, stats);
        if client.took <= control.took + MARGIN {
            return (client, String::new());
        }
        missed += &format!(" {:?} (control {:?})", client.took, control.took);
        if tries == TRIES {
            return (client, missed);
        }
    }
}

/// The blocks a `rc stats: ... blocks=A/F` report on `stderr` left unfreed (None: no report, a
/// runtime without the counters).
fn unfreed(stderr: &str) -> Option<i64> {
    let line = stderr.lines().find(|l| l.starts_with("rc stats:"))?;
    let counts = line.split("blocks=").nth(1)?.split_whitespace().next()?;
    let (a, f) = counts.split_once('/')?;
    Some(a.parse::<i64>().ok()? - f.parse::<i64>().ok()?)
}

#[test]
fn a_program_ends_once_its_last_fetch_is_done() {
    runtime_support::build_native_runtime(manifest());
    let tls = std::fs::read_to_string(manifest().join("../../tests/golden/std/_tls.velt")).unwrap();
    let server_dir = test_dir::TestDir::new();
    let client_dir = test_dir::TestDir::new();
    let (mut server, https_port, http_port) = start_server(server_dir.path(), &tls);
    std::fs::write(client_dir.path().join("_tls.velt"), &tls).unwrap();
    std::fs::write(client_dir.path().join("client.velt"), CLIENT).unwrap();
    let client = exe_name(client_dir.path(), "client");
    build(client_dir.path(), Some("client.velt"), &client);
    let mut failures = Vec::new();
    for url in [
        format!("https://localhost:{https_port}/"),
        format!("http://127.0.0.1:{http_port}/"),
    ] {
        for (case, want) in CASES {
            for threads in [1, 4, 8] {
                let (r, missed) = run_client(&client, &url, case, threads, false);
                if r.out != *want || !missed.is_empty() {
                    failures.push(format!(
                        "{url} {case} (threads {threads}): {:?}, over the control by more than {MARGIN:?}:{missed}",
                        r.out
                    ));
                }
            }
            for threads in [1, 4] {
                let (r, missed) = run_client(&client, &url, case, threads, true);
                let left = unfreed(&r.err).unwrap_or(0);
                if r.out != *want || !missed.is_empty() || left != 0 {
                    failures.push(format!(
                        "{url} {case} (threads {threads}, counted): {:?}, over the control by more than {MARGIN:?}:{missed}, {left} blocks left: {}",
                        r.out, r.err
                    ));
                }
            }
        }
    }
    // The server only listens now: that keeps it running.
    let alive = server.try_wait().unwrap().is_none();
    let _ = server.kill();
    let _ = server.wait();
    assert!(alive, "the server ended while listening");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

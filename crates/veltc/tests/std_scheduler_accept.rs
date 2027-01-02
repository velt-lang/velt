//! Accepts on one listener from an accept loop on each worker: the accept's system call runs
//! without the listener's lock (std/net/fd_accept.velt `accept`), and a close during it waits
//! for it, so the port is free when the close returns; and an event of a closed socket is not delivered to the next socket in its slot
//! (std/lang/hooks/sched_io.velt `deliverOne`, with or without the worker that waits for all).
//! The white-box test (Unix) drives the calls in flight and the stale event by hand; the churn
//! test makes many short connections over four accept loops, every one served (with and without
//! that worker), and then closes the listener while the loops wait, which ends every loop.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod std_copy;
mod std_unix;
mod test_dir;

#[cfg(unix)]
#[test]
fn fd_accept_white_box_tests_pass() {
    std_unix::velt_test_in_std_copy(
        "net/fd_accept.test.velt",
        include_str!("std_unix/net/fd_accept.test.velt"),
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_listener_leaves_epoll_before_it_is_closed() {
    std_unix::velt_test_in_std_copy(
        "net/fd_accept_epoll.test.velt",
        include_str!("std_unix/net/fd_accept_epoll.test.velt"),
    );
}

/// `src` built in `dir` and run `runs` times with `threads` workers and `env`: each run's stdout,
/// after it exited with 0 within a minute.
fn runs(
    dir: &Path,
    name: &str,
    src: &str,
    threads: &str,
    env: &[(&str, &str)],
    runs: usize,
) -> Vec<String> {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir.join(format!("{name}{}", if cfg!(windows) { ".exe" } else { "" }));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .env("VELT_STD", dir.join("std"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let mut outs = Vec::new();
    for run in 0..runs {
        let mut child = command(&exe)
            .env("VELT_THREADS", threads)
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a connection nobody accepts would hang the run.
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(60) {
                child.kill().unwrap();
                panic!("{name}, run {run}: still running after a minute");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let o = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert!(
            o.status.success(),
            "{name}, run {run}: {out}{}",
            String::from_utf8_lossy(&o.stderr)
        );
        outs.push(out);
    }
    outs
}

/// 4,096 short connections, 64 at a time, accepted by a loop on each of four workers: each is
/// answered, none fails or is left waiting; then the listener closes while the loops wait for the
/// next connection, and each loop ends with "closed". On every OS (Windows: AFD's delivery). With
/// the worker that waits for every worker's I/O (`VELT_SCHED_LEAD=1`) and without it (the default). The worker that waits for all
/// delivers a worker's events while sockets close on other threads: an event of a closed socket
/// delivered to the next socket in its slot (std/lang/hooks/sched_io.velt `deliverOne`, without
/// the epoch in the tag) told a connecting socket it was connected, and its write failed
/// (ENOTCONN) in 5 runs of 6. Without that worker it rarely meets a stale event: the white-box
/// test ("drops an event of a closed socket ...") is that one's regression test.
#[test]
fn many_short_connections_over_an_accept_loop_on_each_worker_are_all_served() {
    let dir = test_dir::TestDir::new();
    // The test helper needs access to the stream's socket, internal to std.
    std_copy::with_probe(
        dir.path(),
        include_str!("../../../std/net/short_client.test.velt"),
    );
    for (env, n) in [(&[("VELT_SCHED_LEAD", "1")][..], 3), (&[][..], 1)] {
        for out in runs(dir.path(), "churn", SRC_CHURN, "4", env, n) {
            assert_eq!(out, "answered 4096, failed 0, loops closed 4\n", "{env:?}");
        }
    }
}

const SRC_CHURN: &str = r#"
import { closeShortClient, reportNoBuffers } from "velt/probe";
import { connect, listen, TcpListener, TcpStream } from "velt/net";

const CONNS = 4096;
const AT_ONCE = 64;
const LOOPS = 4;

// Answers one byte on the connection, then closes it.
async function answer(conn: TcpStream): Promise<void> {
  try {
    const got = await conn.readString();
    await conn.write(got.length > 0 ? "y" : "n");
  } catch (e) {
    reportNoBuffers(String(e));
    // The client gave up: it counts the failure.
  }
  conn.close();
}

// Accepts until the listener closes: "closed" then.
async function acceptLoop(server: TcpListener): Promise<string> {
  while (true) {
    try {
      const conn = await server.accept();
      spawn(answer(conn));
    } catch (e) {
      reportNoBuffers(String(e));
      return "closed";
    }
  }
}

// One short connection: whether its answer came.
async function once(port: number, first: boolean): Promise<bool> {
  let c: TcpStream | null = null;
  let ok = false;
  try {
    c = await connect(`127.0.0.1:${port}`);
    await c.write("x");
    const got = await c.readString();
    ok = got == "y";
    if (!ok) {
      console.log("answered with", JSON.stringify(got));
    }
  } catch (e) {
    reportNoBuffers(String(e));
    // A connection that failed (one reported connected too early: its write finds it is not).
    console.log(c == null ? "not connected:" : "failed once connected:", String(e));
  }
  // Closed either way, so its server side ends too.
  if (c != null) {
    // Keep an ordinary close on the first connection of each client.
    if (first || !ok) {
      c.close();
    } else {
      closeShortClient(c);
    }
  }
  return ok;
}

// `n` connections, one after the other.
async function client(port: number, n: number): Promise<number> {
  let ok = 0;
  for (let i = 0; i < n; i++) {
    if (await once(port, i === 0)) {
      ok++;
    }
  }
  return ok;
}

async function main() {
  const server = await listen("127.0.0.1:0").catch((e) => {
    reportNoBuffers(String(e));
    throw e;
  });
  const loops: Promise<string>[] = [];
  for (let w = 0; w < LOOPS; w++) {
    loops.push(spawn(acceptLoop(server), { worker: w }));
  }
  const clients: Promise<number>[] = [];
  for (let i = 0; i < AT_ONCE; i++) {
    clients.push(spawn(client(server.port, CONNS / AT_ONCE)));
  }
  let answered = 0;
  for (const c of clients) {
    answered += await c;
  }
  server.close();
  let closed = 0;
  for (const l of loops) {
    if ((await l) == "closed") {
      closed++;
    }
  }
  console.log(`answered ${answered}, failed ${CONNS - answered}, loops closed ${closed}`);
}
"#;

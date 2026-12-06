//! `tryRead` on the executor in Velt answers "nothing yet" without a system call once a read
//! found the socket drained (std/net/fd_io.velt `tryReadInto`: a short read or EAGAIN cleared its
//! readiness, under the source's lock). An edge after that read is delivered under the same lock
//! (sched_io.velt `deliverOne`), on whichever thread turns the reactor, so it sets the readiness
//! again after the clear and no bytes are left unread. The white-box test (Unix) delivers an edge
//! right after a short read lets go of the lock; each program runs under a watchdog: a lost edge
//! hangs it.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod runtime_support;
mod std_unix;
mod test_dir;

#[cfg(unix)]
#[test]
fn fd_io_white_box_tests_pass() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    // An edge after each short read of 3 bytes (std/net/fd_ready.velt, 0 there), and a drain
    // window of 20 ms (5 us there). One worker.
    std_unix::velt_test_in_patched_std_copy(
        "net/fd_io.test.velt",
        include_str!("std_unix/net/fd_io.test.velt"),
        &[
            (
                "net/fd_ready.velt",
                "const EDGE_AFTER_SHORT_READ_OF: isize = 0;",
                "const EDGE_AFTER_SHORT_READ_OF: isize = 3;",
            ),
            (
                "net/fd_ready.velt",
                "const DRAIN_WINDOW_NS: u64 = 5000;",
                "const DRAIN_WINDOW_NS: u64 = 20000000;",
            ),
        ],
        // One worker: no other thread's reactor delivers the test's edges.
        &[("VELT_THREADS", "1")],
    );
}

/// `src` built in `dir`, then run `runs` times with `threads` workers and `env`: each run's
/// stdout, after it exited with 0 within a minute.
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
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir)
        .env("VELT_SCHEDULER", "std")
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
            .env_remove("VELT_SCHEDULER")
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a lost edge would hang the test run.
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

/// Four connections, each echoing 3,000 lines that arrive in two pieces (the second sent after
/// the sender yields), read with `tryRead` into a 16-byte buffer: most reads are short, and the
/// second piece often arrives just after the read that drained the first, while another worker
/// delivers the reactor's events. Every line comes back, with four workers and with two.
#[test]
fn bytes_that_arrive_after_a_draining_read_are_read() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for threads in ["4", "2"] {
        for out in runs(dir.path(), "pieces", SRC_PIECES, threads, &[], 3) {
            assert_eq!(out, "echoed 12000\n", "{threads} workers");
        }
    }
}

const SRC_PIECES: &str = r#"
import { connect, listen, TcpStream } from "velt/net";

const LINES = 3000;
const CONNS = 4;

// Echoes each line once its newline came, reading with `tryRead` into a small buffer.
async function echo(conn: TcpStream): Promise<void> {
  const buf: u8[] = Buffer.alloc(16);
  let line = "";
  while (true) {
    const n = conn.tryRead(buf);
    if (n == null) {
      break;
    }
    if (n === 0) {
      await conn.readable();
      continue;
    }
    for (let i = 0; i < n; i++) {
      const c = buf[i];
      if (c == 10) {
        await conn.write(line + "\n");
        line = "";
      } else {
        line += String.fromCharCode(c as number);
      }
    }
  }
  conn.close();
}

// Sends each line in two pieces with a yield between, and waits for its echo.
async function client(port: number, id: number): Promise<number> {
  const conn = await connect(`127.0.0.1:${port}`);
  const buf: u8[] = Buffer.alloc(64);
  let back = 0;
  let pending = "";
  for (let i = 0; i < LINES; i++) {
    const text = `c${id}-line-${i}`;
    await conn.write(text.substring(0, 5));
    await yieldNow();
    await conn.write(text.substring(5) + "\n");
    while (true) {
      const nl = pending.indexOf("\n");
      if (nl >= 0) {
        if (pending.substring(0, nl) == text) {
          back++;
        }
        pending = pending.substring(nl + 1);
        break;
      }
      const n = conn.tryRead(buf);
      if (n == null) {
        return back;
      }
      if (n === 0) {
        await conn.readable();
        continue;
      }
      pending += new TextDecoder().decode(buf.slice(0, n as i64));
    }
  }
  conn.shutdown();
  conn.close();
  return back;
}

async function main() {
  const server = await listen("127.0.0.1:0");
  const serving = spawn((async (): Promise<void> => {
    for (let i = 0; i < CONNS; i++) {
      const conn = await server.accept();
      spawn(echo(conn));
    }
  })());
  const clients: Promise<number>[] = [];
  for (let id = 0; id < CONNS; id++) {
    clients.push(spawn(client(server.port, id)));
  }
  let total = 0;
  for (const c of clients) {
    total += await c;
  }
  await serving;
  console.log(`echoed ${total}`);
}
"#;

//! One idle worker waits for every worker's I/O under the executor in Velt with several workers
//! (std/lang/hooks/sched_lead.velt, #4535): each worker's reactor is nested in an outer one, the
//! worker that takes it waits there and delivers the others' events, and the other idle workers
//! sleep on their park words. White-box: std_unix/lang/hooks/sched_lead.test.velt (the nesting
//! itself). macOS and Linux, whose reactors nest.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod runtime_support;
mod std_unix;
mod test_dir;

#[test]
fn sched_lead_white_box_tests_pass() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    std_unix::velt_test_in_std_copy(
        "lang/hooks/sched_lead.test.velt",
        include_str!("std_unix/lang/hooks/sched_lead.test.velt"),
    );
}

/// `src` built with `VELT_SCHEDULER=std` in `dir`, then run `runs` times with `threads` workers
/// and `env`: each run's stdout, after it exited with 0 within a minute.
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
    let exe = dir.join(name);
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
    runs_of(&exe, name, threads, env, runs)
}

/// Program `exe` run `runs` times with `threads` workers and `env`, the worker that waits for all
/// asked for (`VELT_SCHED_LEAD=1`, unless `env` sets it): each run's stdout, after it exited with 0
/// within a minute.
fn runs_of(
    exe: &Path,
    name: &str,
    threads: &str,
    env: &[(&str, &str)],
    runs: usize,
) -> Vec<String> {
    let mut outs = Vec::new();
    for run in 0..runs {
        let mut child = command(exe)
            .env("VELT_THREADS", threads)
            .env_remove("VELT_SCHEDULER")
            .env("VELT_SCHED_LEAD", "1")
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a worker nobody wakes would hang the test run.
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

/// A connection's task homed on worker 1, not pinned, answers 200 requests, with idle workers
/// between them. The worker in the outer reactor delivers worker 1's events while worker 1 sleeps
/// on its word and runs the task itself: some requests are served off its home (none without the
/// outer reactor, `VELT_SCHED_LEAD=0` or not asked for, nor when the waiting worker queues the
/// tasks on their home's inbox). Every run ends: a worker that parked while the stall monitor looked at the outer reactor
/// slept on its word, and with every worker asleep nobody waited in the outer reactor (8 runs of
/// 10 hung before the monitor woke one).
#[test]
fn a_sleeping_workers_connection_runs_on_the_worker_that_waits_for_all() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let src = SRC_OFF_HOME;
    for threads in ["2", "4"] {
        let outs = runs(dir.path(), "off_home", src, threads, &[], 5);
        for out in &outs {
            assert!(
                out.starts_with("served 200, off home "),
                "{threads} workers: {out}"
            );
        }
        // A run whose connection's worker waited in the outer reactor every time serves all on its
        // home (seen under load with other tests running): some run of five does not.
        assert!(
            outs.iter().any(|o| o == "served 200, off home some\n"),
            "{threads} workers: {outs:?}"
        );
    }
    // Without it: `VELT_SCHED_LEAD=0`, and not asked for (empty, as unset: it is opt-in, #4540).
    for lead in ["0", ""] {
        for out in runs(
            dir.path(),
            "off_home",
            src,
            "4",
            &[("VELT_SCHED_LEAD", lead)],
            2,
        ) {
            assert_eq!(
                out, "served 200, off home none\n",
                "VELT_SCHED_LEAD={lead:?}"
            );
        }
    }
}

/// In a program whose tasks stay on their worker (a declared function given a property through
/// `any`: sched_spread.velt `stay`), a connection's task homed on worker 0, not pinned, answers
/// 2000 requests of a client on worker 1: the worker in the outer reactor never runs it, as no
/// borrow or offer does (with the outer reactor's worker taking it regardless: off home in 5 runs
/// of 5).
#[test]
fn a_program_whose_tasks_stay_runs_none_on_the_worker_that_waits_for_all() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for out in runs(dir.path(), "stay", SRC_STAY, "4", &[], 3) {
        assert_eq!(out, "served 2000, off home none\n");
    }
}

/// A task pinned to worker 1 serves a connection: when another worker delivers worker 1's events,
/// the task goes to worker 1's inbox and wakes it, and never runs elsewhere.
#[test]
fn a_pinned_task_stays_on_its_worker_when_another_delivers_its_events() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for threads in ["2", "4"] {
        for out in runs(dir.path(), "pinned", SRC_PINNED, threads, &[], 5) {
            assert_eq!(out, "replies 200, moved 0\n", "{threads} workers");
        }
    }
}

/// A task pinned to worker 1 reads a file through the blocking pool 100 times, with both workers
/// idle in between: the pool's thread wakes worker 1 the way it sleeps (on its word, or in the
/// outer reactor).
#[test]
fn a_blocking_job_wakes_a_worker_asleep_on_its_word() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for out in runs(dir.path(), "blocking", SRC_BLOCKING, "2", &[], 3) {
        assert_eq!(out, "read 800\n");
    }
}

/// Worker 0 writes to a connection pinned to worker 1, then runs a long poll until worker 1 has
/// read it, 20 times. When worker 1 sleeps on its word with nobody in the outer reactor (the
/// worker that waited there is the one in the long poll), the stall monitor's look at the outer
/// reactor wakes it. Without that look most rounds waited the whole 2 s (5 runs in 5).
#[test]
fn the_monitor_wakes_a_worker_whose_events_nobody_waits_for() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for out in runs(dir.path(), "stall", SRC_STALL, "2", &[], 3) {
        assert_eq!(out, "served during the long polls\n");
    }
}

/// The twin of std_scheduler_workers_net.rs `a_task_follows_a_socket_tasks_take_turns_with` with
/// one worker waiting for every worker's I/O: a task spawned on worker 2 uses a connection opened
/// on worker 1 (the echo server's), 60 rounds with worker 2 busy while the reply comes,
/// then one with every worker but the connection's busy. The reply runs the task on the
/// connection's worker or on the worker that waits for all, never on worker 2 (where it stayed
/// in all 60 rounds without `join`, 3 runs of 3), and the task stays homed on the connection's
/// worker: the last round runs there. The stall monitor's rescue is off (`VELT_RESCUE=0`), as in
/// the twin.
#[test]
fn a_task_follows_a_socket_and_the_waiting_worker_runs_it_only_while_it_sleeps() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    for out in runs(
        dir.path(),
        "follow",
        SRC_FOLLOW,
        "4",
        &[("VELT_RESCUE", "0")],
        3,
    ) {
        assert_eq!(out, "on the spawner's worker: 0, back home: true\n");
    }
}

/// The same with the connection's first task ending once it handed the connection over: the task
/// using it next may be made at that task's address, and is still another task (the source tells
/// them apart by id), so the connection is shared and the task joins its worker. Keyed by address,
/// the connection followed the new task to worker 2 and the last round ran off home (2 runs of 300
/// on four CPUs with three busy loops); fd_follow.test.velt checks the id itself.
#[test]
fn a_socket_whose_first_task_ended_is_shared_by_the_next_task() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let src = SRC_FOLLOW
        .replace("  await done.receive();\n", "")
        .replace("  await done.send(0);\n", "");
    assert!(
        !src.contains("done.receive") && !src.contains("done.send"),
        "both lines taken out"
    );
    for out in runs(dir.path(), "ended", &src, "4", &[("VELT_RESCUE", "0")], 3) {
        assert_eq!(out, "on the spawner's worker: 0, back home: true\n");
    }
}

/// packages/http-server with 4 workers spreads its connections from an accept loop pinned to
/// each worker; each connection is a task homed on the worker that accepted it, not pinned there.
/// One kept-alive connection's 300 requests: while its worker sleeps between them, the worker in
/// the outer reactor serves some itself (each connection was pinned to a worker in turn before,
/// and all of one connection's requests ran on that worker: "stayed" in 5 runs of 5).
#[test]
fn an_http_servers_connection_may_run_on_the_worker_that_waits_for_all() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server");
    let at = server.to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.path().join("package.velt"),
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"spread\",\n  version: \"0.0.0\",\n  dependencies: {{ \"http-server\": {{ path: \"{at}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/main.velt"), SRC_SERVE).unwrap();
    let exe = dir.path().join("spread");
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .env("VELT_SCHEDULER", "std")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let outs = runs_of(&exe, "spread", "4", &[], 5);
    for out in &outs {
        assert!(out.starts_with("served 300, "), "{out}");
    }
    // As for `a_sleeping_workers_connection_runs_on_the_worker_that_waits_for_all`: some run of
    // five.
    assert!(outs.iter().any(|o| o == "served 300, moved\n"), "{outs:?}");
}

/// One kept-alive connection to an http-server: whether its requests ran on more than one worker.
const SRC_SERVE: &str = r#"import { serve } from "http-server";
import { connect } from "velt/net";
import { utf8Encode } from "velt/encoding";
import { currentWorker } from "velt/task";

const SERVED = new Atomic<i64>(0);
const FIRST = new Atomic<i64>(-1);
const MOVED = new Atomic<i64>(0);

async function main() {
  // One request at a time: the handler's reads and writes of the counters don't race.
  const server = await serve({ port: 0 }, (req: Request) => {
    const w = currentWorker();
    if (SERVED.load() === 0) {
      FIRST.store(w);
    } else if (w !== FIRST.load()) {
      MOVED.add(1);
    }
    SERVED.add(1);
    return new Response("ok");
  });
  const c = await connect(`127.0.0.1:${server.port}`);
  const request = utf8Encode("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
  const buf = new Uint8Array(1024);
  // The end of a response: its head's end, then the body.
  const end: u8[] = [13, 10, 13, 10, 111, 107];
  for (let i = 0; i < 300; i++) {
    await c.writeBytes(request);
    let at = 0;
    while (at < end.length) {
      const n = await c.readInto(buf);
      if (n == null) {
        console.log("closed");
        return;
      }
      for (let j = 0; j < n; j++) {
        const b = buf[j];
        at = b === end[at] ? at + 1 : b === 13 ? 1 : 0;
      }
    }
  }
  c.close();
  server.close();
  console.log(`served ${SERVED.load()}, ${MOVED.load() > 0 ? "moved" : "stayed"}`);
}
"#;

const SRC_OFF_HOME: &str = r#"import { connect, listen, TcpListener, TcpStream } from "velt/net";
import { currentWorker } from "velt/task";

// Requests a task homed on worker 1 (not pinned) served on another worker.
const OFF_HOME = new Atomic<i64>(0);
const SERVED = new Atomic<i64>(0);

async function handle(conn: TcpStream, home: i64) {
  const buf = new Uint8Array(16);
  while (true) {
    const n = await conn.readInto(buf);
    if (n == null) {
      break;
    }
    SERVED.add(1);
    if (currentWorker() !== home) {
      OFF_HOME.add(1);
    }
    await conn.writeBytes(buf.subarray(0, n));
  }
  conn.close();
}

// Pinned to worker 1: the connection's task it spawns is homed there, free to run elsewhere.
async function server(l: TcpListener) {
  const conn = await l.accept();
  await spawn(handle(conn, currentWorker()));
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const s = spawn(server(l), { worker: 1 });
  const c = await connect(`127.0.0.1:${l.port}`);
  const buf = new Uint8Array(16);
  const one = new Uint8Array([7]);
  for (let i = 0; i < 200; i++) {
    await c.writeBytes(one);
    const n = await c.readInto(buf);
    if (n !== 1) {
      console.log("short read", n);
    }
  }
  c.shutdown();
  await s;
  c.close();
  console.log(`served ${SERVED.load()}, off home ${OFF_HOME.load() > 0 ? "some" : "none"}`);
}
"#;

const SRC_FOLLOW: &str = r#"import { listen, connect, TcpStream } from "velt/net";
import { channel, Channel } from "velt/sync";
import { currentWorker, workerCount } from "velt/task";

// The replies the user task has read; spinners wait for the next one.
const GOT = new Atomic<i64>(0);
const ROUNDS: i64 = 60;

async function echo(ports: Channel<i64>): Promise<void> {
  const l = await listen("127.0.0.1:0");
  await ports.send(l.port as i64);
  const s = await l.accept();
  for (let i: i64 = 0; i < ROUNDS + 2; i++) {
    const got = await s.readString();
    if (i >= 1) {
      // The reply wakes `user` (it waits for it by then), rather than being there already.
      await sleep(5);
    }
    await s.write(`${got}!`);
  }
  s.close();
  l.close();
}

/** Keeps its worker busy until the user task read reply `n`, 500 ms at most. */
async function spin(n: i64): Promise<void> {
  const t0 = Date.now();
  while (GOT.load() < n && Date.now() - t0 < 500) {}
}

async function user(c: TcpStream, socketWorker: i64, sent: Channel<i64>): Promise<string> {
  // Rounds with worker 2 (the spawner's) busy while the reply comes: the reply runs the task on
  // the connection's worker, or on the worker that waits for every worker's I/O.
  let onSpawner = 0;
  let offHome = 0;
  for (let i: i64 = 1; i <= ROUNDS; i++) {
    await c.write("b");
    await sent.send(i);
    await c.readString();
    const here = currentWorker();
    if (here !== socketWorker) {
      offHome++;
      if (here === 2) {
        onSpawner++;
      }
    }
    GOT.store(i);
  }
  // A last round with every worker but the connection's busy: the task is still homed there.
  await c.write("c");
  await sent.send(ROUNDS + 1);
  await c.readString();
  const home = currentWorker() == socketWorker;
  GOT.store(ROUNDS + 1);
  c.close();
  return `on the spawner's worker: ${onSpawner}, back home: ${home}`;
}

async function starter(c: TcpStream, socketWorker: i64): Promise<string> {
  const sent = channel<i64>();
  const u = spawn(user(c, socketWorker, sent));
  for (let i: i64 = 1; i <= ROUNDS; i++) {
    await sent.receive();
    await spin(i);
  }
  await sent.receive();
  const spinners: Promise<void>[] = [];
  for (let w: i64 = 0; w < workerCount(); w++) {
    if (w !== socketWorker && w !== 2) {
      spinners.push(spawn(spin(ROUNDS + 1), { worker: w }));
    }
  }
  if (socketWorker !== 2) {
    await spin(ROUNDS + 1);
  }
  for (const s of spinners) {
    await s;
  }
  return await u;
}

/**
 * Opens a connection to `echo` on `port`, uses it once and hands it over, then lives until `done`:
 * the connection's first task stays alive, so `user` (another task, never at its address) shares
 * the connection and makes its worker its home, as with `main`'s.
 */
async function opened(port: i64, conns: Channel<TcpStream>, done: Channel<i64>): Promise<void> {
  const c = await connect(`127.0.0.1:${port}`);
  await c.write("a");
  await c.readString();
  await conns.send(c);
  await done.receive();
}

async function main() {
  const ports = channel<i64>();
  const server = spawn(echo(ports), { worker: 1 });
  const port = (await ports.receive()) ?? 0;
  // Connected from worker 1, `echo`'s: the connection lives on that worker's reactor, and the last
  // round's spinners leave that worker free, so `echo`'s reply comes at once (with the
  // connection on another worker, a spinner on worker 1 held the reply back to its 500 ms cap,
  // and by then the worker that waits for all had lent the task).
  const conns = channel<TcpStream>();
  const done = channel<i64>();
  const holder = spawn(opened(port, conns, done), { worker: 1 });
  const c = await conns.receive();
  if (c == null) {
    return;
  }
  console.log(await spawn(starter(c, 1), { worker: 2 }));
  await done.send(0);
  await holder;
  await server;
}
"#;

const SRC_PINNED: &str = r#"import { connect, listen, TcpListener } from "velt/net";
import { currentWorker } from "velt/task";

// Requests a task pinned to worker 1 saw on another worker.
const MOVED = new Atomic<i64>(0);

// Pinned to worker 1: it serves the connection itself.
async function server(l: TcpListener) {
  const conn = await l.accept();
  const buf = new Uint8Array(16);
  while (true) {
    const n = await conn.readInto(buf);
    if (n == null) {
      break;
    }
    if (currentWorker() !== 1) {
      MOVED.add(1);
    }
    await conn.writeBytes(buf.subarray(0, n));
  }
  conn.close();
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const s = spawn(server(l), { worker: 1 });
  const c = await connect(`127.0.0.1:${l.port}`);
  const buf = new Uint8Array(16);
  const one = new Uint8Array([7]);
  let replies = 0;
  for (let i = 0; i < 200; i++) {
    await c.writeBytes(one);
    if ((await c.readInto(buf)) === 1) {
      replies++;
    }
  }
  c.shutdown();
  await s;
  c.close();
  console.log(`replies ${replies}, moved ${MOVED.load()}`);
}
"#;

const SRC_BLOCKING: &str = r#"import { readFile, writeFile } from "velt/fs";

// A task pinned to worker 1 reads a file 100 times through the blocking pool; between reads
// both workers go idle, so the pool's thread wakes worker 1 however it sleeps.
async function reader(path: string): Promise<number> {
  let total = 0;
  for (let i = 0; i < 100; i++) {
    total += (await readFile(path)).length;
    await sleep(1);
  }
  return total;
}

async function main() {
  const path = `${process.env.TMPDIR ?? "/tmp"}/lead_blocking_${process.pid}.txt`;
  await writeFile(path, "abcdefgh");
  const total = await spawn(reader(path), { worker: 1 });
  console.log(`read ${total}`);
}
"#;

const SRC_STALL: &str = r#"import { connect, listen, TcpListener, TcpStream } from "velt/net";

// Worker 1 serves a connection (pinned there); worker 0 (pinned) writes to it and then runs one
// long poll that waits for the server to have read it. Worker 1 may sleep on its park word with
// nobody in the outer reactor meanwhile (the worker that was is the one running the long poll):
// the monitor's look at the outer reactor wakes it.
const GOT = new Atomic<i64>(0);

async function server(l: TcpListener) {
  const conn = await l.accept();
  const buf = new Uint8Array(16);
  while (true) {
    const n = await conn.readInto(buf);
    if (n == null) {
      break;
    }
    GOT.add(1);
  }
  conn.close();
}

async function client(c: TcpStream): Promise<number> {
  let late = 0;
  for (let i = 0; i < 20; i++) {
    // Both workers idle for a while: either may be the one in the outer reactor.
    await sleep(5);
    const before = GOT.load();
    await c.writeBytes(new Uint8Array([7]));
    const t0 = Date.now();
    while (GOT.load() === before && Date.now() - t0 < 2000) {}
    if (Date.now() - t0 >= 1000) {
      late++;
    }
  }
  return late;
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const s = spawn(server(l), { worker: 1 });
  const c = await connect(`127.0.0.1:${l.port}`);
  const late = await spawn(client(c), { worker: 0 });
  c.shutdown();
  await s;
  c.close();
  console.log(late === 0 ? "served during the long polls" : `late ${late} of 20`);
}
"#;

/// A connection served by a task homed on worker 0 in a program whose tasks stay on their worker.
const SRC_STAY: &str = r#"import { connect, listen, TcpStream } from "velt/net";
import { currentWorker } from "velt/task";

// Requests the served task answered off its home worker.
const OFF_HOME = new Atomic<i64>(0);
const SERVED = new Atomic<i64>(0);

function decl() {}

async function handle(conn: TcpStream, home: i64) {
  const buf = new Uint8Array(16);
  while (true) {
    const n = await conn.readInto(buf);
    if (n == null) {
      break;
    }
    SERVED.add(1);
    if (currentWorker() !== home) {
      OFF_HOME.add(1);
    }
    await conn.writeBytes(buf.subarray(0, n));
  }
  conn.close();
}

async function client(port: number) {
  const c = await connect(`127.0.0.1:${port}`);
  const buf = new Uint8Array(16);
  const one = new Uint8Array([7]);
  for (let i = 0; i < 2000; i++) {
    await c.writeBytes(one);
    const n = await c.readInto(buf);
    if (n !== 1) {
      console.log("short read", n);
    }
  }
  c.shutdown();
  c.close();
}

async function main() {
  // A declared function given a property through `any`: tasks stay on their worker.
  const f: any = decl;
  f.x = 1;
  const l = await listen("127.0.0.1:0");
  const c = spawn(client(l.port), { worker: 1 });
  const conn = await l.accept();
  // Spawned here: homed on worker 0.
  await spawn(handle(conn, currentWorker()));
  await c;
  console.log(`served ${SERVED.load()}, off home ${OFF_HOME.load() > 0 ? "some" : "none"}`);
}
"#;

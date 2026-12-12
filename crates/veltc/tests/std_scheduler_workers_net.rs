//! The executor in Velt's workers with sockets (std/lang/hooks/sched.velt, #2649 step 3): a
//! socket served from another worker, a listener's connections spread over the workers, and a
//! connection or server that moves between them. Each program is built with
//! `VELT_SCHEDULER=std`, runs with `VELT_THREADS=4` and must print what Node prints.

mod no_window;
mod runtime_support;
mod sched_workers_support;
mod test_dir;

use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sched_workers_support::{build_and_run_with, has_threads, manifest, prints};

#[test]
fn a_socket_serves_from_another_worker() {
    if !has_threads() {
        return;
    }
    prints(
        "socket",
        r#"import { listen, connect } from "velt/net";
import { channel, Channel } from "velt/sync";
import { currentWorker } from "velt/task";

async function serve(ports: Channel<i64>): Promise<string> {
  const l = await listen("127.0.0.1:0");
  await ports.send(l.port as i64);
  const s = await l.accept();
  const got = await s.readString();
  await s.write(`echo ${got} from ${currentWorker()}`);
  s.close();
  l.close();
  return got;
}

async function main() {
  const ports = channel<i64>();
  const server = spawn(serve(ports), { worker: 2 });
  const port = (await ports.receive()) ?? 0;
  const c = await connect(`127.0.0.1:${port}`);
  await c.write("hi");
  c.shutdown();
  console.log(await c.readString());
  c.close();
  console.log(`server got ${await server}`);
}
"#,
        "echo hi from 2\nserver got hi\n",
    );
}

/// A listener's connections can be spread over every worker (`TcpListener.workers()`, what
/// http-server's `serve` spreads over): each served on a task pinned to one (it was 1 with the
/// executor in Velt, whose sockets once stayed on worker 0).
#[test]
fn a_listener_spreads_its_connections_over_every_worker() {
    if !has_threads() {
        return;
    }
    prints(
        "spread",
        r#"import { listen, connect, TcpStream } from "velt/net";
import { currentWorker } from "velt/task";

async function answer(s: TcpStream): Promise<void> {
  await s.readString();
  await s.write(`${currentWorker()}`);
  s.close();
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const n = l.workers() as i64;
  let seen = "";
  for (let i: i64 = 0; i < n; i++) {
    const c = await connect(`127.0.0.1:${l.port}`);
    const served = spawn(answer(await l.accept()), { worker: i });
    await c.write("hi");
    seen += `${await c.readString()} `;
    await served;
    c.close();
  }
  console.log(`workers ${n}: ${seen}`);
}
"#,
        "workers 4: 0 1 2 3 \n",
    );
}

/// A program with module state spreads its connections over every worker too (#2726 (c)): its
/// listener says every worker (std/net/tcp_sched.velt `listenerWorkers`), as the default
/// executor's does, and its handlers that touch module state take the module lock for each poll.
#[test]
fn a_listener_of_a_program_with_module_state_says_every_worker() {
    if !has_threads() {
        return;
    }
    prints(
        "module_state_workers",
        r#"import { listen } from "velt/net";

let counter = 0;

async function main() {
  const l = await listen("127.0.0.1:0");
  counter++;
  console.log(`workers ${l.workers()} ${counter}`);
  l.close();
}
"#,
        "workers 4 1\n",
    );
}

/// Comments that name a global with module state (`sessionStorage`'s `Storage`, `navigator`) load
/// neither: the program has no module state, so its listener still spreads over every worker
/// (std/prelude/global/storage.velt and navigator.velt load for a name in code only). A comment
/// naming `Storage` once kept a server's connections on one task (#3097: the actors app).
#[test]
fn a_comment_that_names_a_global_with_module_state_leaves_the_connections_spread() {
    if !has_threads() {
        return;
    }
    prints(
        "comment_globals",
        r#"import { listen, spreadsConnections } from "velt/net";

// Storage: what the Storage and sessionStorage of a navigator would hold, and the Navigator.
/* sessionStorage, navigator */

async function main() {
  const l = await listen("127.0.0.1:0");
  console.log(`spreads ${spreadsConnections()}, workers ${l.workers()}`);
  l.close();
}
"#,
        "spreads true, workers 4\n",
    );
}

/// A connection served on one worker moves to another mid-stream (its stream handed to a task
/// pinned there): it keeps serving, its registration follows the task to that worker's reactor
/// (#2370), and the client runs on a third worker.
#[test]
fn a_connection_moves_to_another_worker_and_keeps_serving() {
    if !has_threads() {
        return;
    }
    prints(
        "moving",
        r#"import { listen, connect, TcpStream } from "velt/net";
import { channel, Channel } from "velt/sync";
import { currentWorker } from "velt/task";

async function answer(s: TcpStream, from: i64, n: i64): Promise<void> {
  for (let i = from; i < from + n; i++) {
    const got = await s.readString();
    await s.write(`${got} -> pong ${i} on ${currentWorker()}`);
  }
}

async function serveRest(s: TcpStream): Promise<void> {
  await answer(s, 3, 3);
  s.close();
}

async function serve(ports: Channel<i64>): Promise<void> {
  const l = await listen("127.0.0.1:0");
  await ports.send(l.port as i64);
  for (let k = 0; k < 2; k++) {
    const s = await l.accept();
    await answer(s, 0, 3);
    await spawn(serveRest(s), { worker: 2 });
  }
  l.close();
}

async function client(port: i64, k: i64): Promise<string[]> {
  const c = await connect(`127.0.0.1:${port}`);
  const out: string[] = [];
  for (let i = 0; i < 6; i++) {
    await c.write(`ping ${k}.${i}`);
    out.push(await c.readString());
  }
  c.close();
  return out;
}

async function main() {
  const ports = channel<i64>();
  const server = spawn(serve(ports), { worker: 1 });
  const port = (await ports.receive()) ?? 0;
  for (let k = 0; k < 2; k++) {
    for (const line of await spawn(client(port, k), { worker: 3 })) {
      console.log(line);
    }
  }
  await server;
}
"#,
        "ping 0.0 -> pong 0 on 1\nping 0.1 -> pong 1 on 1\nping 0.2 -> pong 2 on 1\n\
         ping 0.3 -> pong 3 on 2\nping 0.4 -> pong 4 on 2\nping 0.5 -> pong 5 on 2\n\
         ping 1.0 -> pong 0 on 1\nping 1.1 -> pong 1 on 1\nping 1.2 -> pong 2 on 1\n\
         ping 1.3 -> pong 3 on 2\nping 1.4 -> pong 4 on 2\nping 1.5 -> pong 5 on 2\n",
    );
}

/// A server task waiting in `accept` on a worker that then runs on without a pause: the stall
/// monitor turns that worker's reactor for it and moves the woken server to another worker,
/// where it accepts, reads and answers (its new connections registered there); with the rescue
/// off (`VELT_RESCUE=0`) the clients would wait for ever.
#[test]
fn a_server_moved_off_a_stalled_worker_keeps_serving() {
    if !has_threads() {
        return;
    }
    prints_traced(
        "rescue",
        r#"import { listen, connect, TcpListener } from "velt/net";

const DONE = new Atomic<i64>(0);

async function serve(l: TcpListener, n: i64): Promise<i64> {
  let served: i64 = 0;
  for (let k = 0; k < n; k++) {
    const s = await l.accept();
    const got = await s.readString();
    await s.write(`echo ${got}`);
    s.close();
    served++;
  }
  l.close();
  return served;
}

async function client(port: i64, k: i64): Promise<string> {
  const c = await connect(`127.0.0.1:${port}`);
  await c.write(`c${k}`);
  c.shutdown();
  const got = await c.readString();
  c.close();
  DONE.add(1);
  return got;
}

// Pinned to worker 0: `main` may be moved to worker 1, where its busy wait would hold up the
// clients it waits for.
async function run(): Promise<void> {
  const l = await listen("127.0.0.1:0");
  const port = l.port as i64;
  const server = spawn(serve(l, 3));
  // The server starts and waits in accept, its listener on this worker's reactor.
  await yieldNow();
  const clients: Promise<string>[] = [];
  for (let k = 0; k < 3; k++) {
    clients.push(spawn(client(port, k), { worker: 1 }));
  }
  // This worker runs on without a pause until every client has its answer: only a server moved
  // to another worker can give it.
  while (DONE.load() < 3) {}
  for (const line of await Promise.all(clients)) {
    console.log(line);
  }
  console.log(`served ${await server}`);
}

async function main() {
  await spawn(run(), { worker: 0 });
}
"#,
        "echo c0\necho c1\necho c2\nserved 3\n",
    );
}

/// A listener opened by `main` accepts and reads in a task pinned to another worker: the handle
/// resolves in the process's table, and the connection's registration follows the task.
#[test]
fn a_listener_opened_on_worker_0_accepts_on_another() {
    if !has_threads() {
        return;
    }
    prints(
        "listener",
        r#"import { listen, connect, TcpListener } from "velt/net";

async function serve(l: TcpListener): Promise<string> {
  const s = await l.accept();
  const got = await s.readString();
  await s.write(`echo ${got}`);
  s.close();
  return got;
}

async function main() {
  const l = await listen("127.0.0.1:0");
  const port = l.port;
  const server = spawn(serve(l), { worker: 1 });
  const c = await connect(`127.0.0.1:${port}`);
  await c.write("hi");
  c.shutdown();
  console.log(await c.readString());
  c.close();
  console.log(`server ${await server}`);
  l.close();
}
"#,
        "echo hi\nserver hi\n",
    );
}

/// A socket that a second task uses (a pool's connection, which tasks take turns with) stays on
/// its reactor, and the task follows it: here the task, spawned from worker 2, uses the
/// connection `main` used last, and its read's reply wakes it on the worker whose reactor has the
/// connection, not across threads. That worker is `main`'s at its last read (the read moves the
/// connection to `main`'s home, whose reactor wakes it), which the spread may have made another
/// than worker 0 on a loaded machine, so the program prints whether the task ended up there, not
/// a worker's index. The stall monitor is off (`VELT_RESCUE=0`): the rule is asserted only so, since
/// with the rescue on (the default) the monitor may move the task (1 of 60 `false` on contended cores). With `join` removed (the task
/// stays on worker 2) it prints `false` (60 of 60 runs on two contended cores, Linux arm64 VM; 60 of 60 `true` with it).
/// The server answers the task 20 ms after its request, so the answer wakes the task: one there
/// already when the task reads would leave it where it is. Each worker waits in its own reactor
/// here (`VELT_SCHED_LEAD=0`): with one worker waiting for every worker's I/O (`=1`), that
/// worker runs the task itself when the connection's worker sleeps on its park word, which is no
/// wake across threads either (std_scheduler_lead.rs).
#[test]
fn a_task_follows_a_socket_tasks_take_turns_with() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let (code, out) = build_and_run_with(
        dir.path(),
        "follows",
        r#"import { listen, connect, TcpStream } from "velt/net";
import { channel, Channel } from "velt/sync";
import { currentWorker } from "velt/task";

async function echo(ports: Channel<i64>): Promise<void> {
  const l = await listen("127.0.0.1:0");
  await ports.send(l.port as i64);
  const s = await l.accept();
  for (let i = 0; i < 2; i++) {
    const got = await s.readString();
    if (i == 1) {
      // The reply wakes `user` (it waits for it by then), rather than being there already.
      await sleep(20);
    }
    await s.write(`${got}!`);
  }
  s.close();
  l.close();
}

async function user(c: TcpStream, socketWorker: i64): Promise<string> {
  await c.write("b");
  const got = await c.readString();
  const here = currentWorker();
  c.close();
  return `${got} on the connection's worker: ${here == socketWorker}`;
}

async function starter(c: TcpStream, socketWorker: i64): Promise<string> {
  return await spawn(user(c, socketWorker));
}

async function main() {
  const ports = channel<i64>();
  const server = spawn(echo(ports), { worker: 1 });
  const port = (await ports.receive()) ?? 0;
  // A sleep anchors `main` to the worker it runs on (it may run on worker 1, woken there by the
  // send): its connection then lives on that worker's reactor, the one `currentWorker()` names.
  await sleep(1);
  const c = await connect(`127.0.0.1:${port}`);
  await c.write("a");
  console.log(await c.readString());
  const socketWorker = currentWorker();
  console.log(await spawn(starter(c, socketWorker), { worker: 2 }));
  await server;
}
"#,
        "4",
        &[("VELT_RESCUE", "0"), ("VELT_SCHED_LEAD", "0")],
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "a!\nb! on the connection's worker: true\n")
    );
}

/// [`prints`] for a program that once hung in CI on Windows only (#2905), never locally: built
/// and run with time limits (a minute each), the run with the executor's debug view
/// (`VELT_SCHED_DEBUG`, a line of the workers' and the monitor's state to stderr every 500 ms),
/// so a hang fails naming the step that hung, with the end of its output (the trace's last
/// lines), instead of a nextest timeout with no output. Only stdout is compared.
fn prints_traced(name: &str, src: &str, want: &str) {
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let file = dir.path().join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir
        .path()
        .join(format!("{name}{}", if cfg!(windows) { ".exe" } else { "" }));
    let mut build = no_window::command(env!("CARGO_BIN_EXE_velt"));
    build
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .env("VELT_SCHEDULER", "std");
    let (status, _, err) = run_limited(build, MINUTE);
    let Some(status) = status else {
        panic!(
            "{name}: `velt build` still running after a minute (#2905):\n{}",
            tail(&err)
        );
    };
    assert!(status.success(), "{name}: {err}");
    let mut run = no_window::command(&exe);
    run.env("VELT_THREADS", "4")
        .env("VELT_SCHED_DEBUG", "500")
        .env_remove("VELT_SCHEDULER");
    let (status, out, err) = run_limited(run, MINUTE);
    let Some(status) = status else {
        panic!(
            "{name}: still running after a minute (#2905); stdout so far:\n{out}\nlast of the trace:\n{}",
            tail(&err)
        );
    };
    assert_eq!(
        (status.code(), out.as_str()),
        (Some(0), want),
        "{name}: 4 workers; trace:\n{}",
        tail(&err)
    );
}

/// [`prints_traced`]'s limit on each step.
const MINUTE: Duration = Duration::from_secs(60);

/// Runs `cmd` until it ends or `limit` passes (then it is killed): its exit status (`None` when
/// killed), stdout and stderr (`\r\n` made `\n`). Threads read the pipes as the output comes, since
/// a child whose pipe is full stops writing (a hang's trace would end there, not at the hang).
fn run_limited(mut cmd: Command, limit: Duration) -> (Option<ExitStatus>, String, String) {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = reader(child.stdout.take().unwrap());
    let err = reader(child.stderr.take().unwrap());
    let start = Instant::now();
    // A watchdog, not a synchronization: each step ends in seconds when it works.
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break Some(st);
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // A child of a killed step (a linker) may hold a pipe open: what came within a few seconds.
    let text = |r: mpsc::Receiver<Vec<u8>>| {
        let bytes = r.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
        String::from_utf8_lossy(&bytes).replace("\r\n", "\n")
    };
    (status, text(out), text(err))
}

/// A thread reading `pipe` to its end, which sends what it read.
fn reader(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    rx
}

/// The last 40 lines of `text`.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

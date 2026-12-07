//! std's stdout and stderr writer (std/lang/hooks/stdout*.velt, #2196), as Node behaves: every
//! exit a program takes writes out everything it printed (the end of `main`, `process.exit`, an
//! uncaught error, a panic), stdout and stderr sent to one pipe interleave in the order the
//! program wrote them, large output reaches a pipe complete, in order and in large writes, and a
//! non-blocking pipe that is full makes the writer wait instead of losing bytes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

fn velt() -> Command {
    command(env!("CARGO_BIN_EXE_velt"))
}

/// Build `source` as `name` in `dir`.
fn build(dir: &Path, name: &str, source: &str) -> PathBuf {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, source).unwrap();
    let exe = dir.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    let built = velt()
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    exe
}

/// Prints many lines from tasks and a partial line, then ends as its argument says: `exit`
/// (`process.exit(3)`), `throw` (an uncaught error), `panic` (a Velt panic: an integer division
/// by zero) or nothing (the end of `main`).
const EXITS: &str = r#"async function printer(id: i64): Promise<void> {
  for (let i = 0; i < 2000; i++) {
    console.log(`task ${id} line ${i}`);
  }
}

async function main() {
  const tasks: Promise<void>[] = [];
  for (let id = 0; id < 4; id++) {
    tasks.push(printer(id));
  }
  for (const t of tasks) {
    await t;
  }
  process.stdout.write("no newline at the end");
  const how = process.argv.length > 2 ? process.argv[2] : "";
  if (how == "exit") {
    process.exit(3);
  }
  if (how == "throw") {
    throw new Error("boom");
  }
  if (how == "panic") {
    const zero: i64 = (process.argv.length - 3) as i64;
    const ten: i64 = 10;
    console.log(ten / zero);
  }
}
"#;

fn check_complete(out: &str) {
    for id in 0..4 {
        for i in 0..2000 {
            let line = format!("task {id} line {i}\n");
            assert!(out.contains(&line), "missing {line:?}");
        }
    }
    assert!(
        out.ends_with("no newline at the end"),
        "{:?}",
        &out[out.len().saturating_sub(80)..]
    );
    assert_eq!(out.lines().count(), 8001);
}

#[test]
fn every_exit_writes_out_everything_printed() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "exits", EXITS);
    for (how, code) in [("", 0), ("exit", 3), ("throw", 1), ("panic", 101)] {
        let o = command(&exe).arg(how).output().unwrap();
        assert_eq!(o.status.code(), Some(code), "{how:?}");
        check_complete(&String::from_utf8_lossy(&o.stdout));
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(err.contains("boom"), how == "throw", "{how:?}: {err}");
        assert_eq!(err.contains("panic: "), how == "panic", "{how:?}: {err}");
    }
}

/// stdout and stderr on one pipe: each stderr write goes out after everything stdout holds.
const ORDER: &str = r#"function main() {
  console.log("one");
  console.error("two");
  process.stdout.write("three ");
  console.log(4);
  process.stderr.write("five\n");
  throw new Error("six");
}
"#;

/// What `exe` writes to stdout and stderr together, both on one pipe (`2>&1`).
fn one_pipe(exe: &Path) -> String {
    // cmd's own quoting: an argument `Command` quoted would come with its quotes escaped.
    #[cfg(windows)]
    let o = {
        use std::os::windows::process::CommandExt;
        command("cmd")
            .raw_arg(format!("/S /C \"\"{}\" 2>&1\"", exe.display()))
            .output()
            .unwrap()
    };
    #[cfg(not(windows))]
    let o = command("sh")
        .arg("-c")
        .arg("\"$0\" 2>&1")
        .arg(exe)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

#[test]
fn stdout_and_stderr_on_one_pipe_keep_the_program_order() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "order", ORDER);
    let out = one_pipe(&exe);
    assert!(out.starts_with("one\ntwo\nthree 4\nfive\n"), "{out:?}");
    assert!(out[18..].contains("six"), "{out:?}");
}

/// An exit std takes: a write to a value an `RwLock` holds, inside its `read` callback
/// (lang/rwlock_read_write_panics.velt), which stops the program in std's lock.
const LOCK_EXIT: &str = r#"class Item {
  name: string = "a";
}

class Store {
  items: Item[] = [new Item()];
}

function main() {
  const rw = shared(new RwLock<Store>(new Store()));
  console.log("before");
  rw.read((v) => {
    const mine: Item[] = [];
    mine.push(v.items[0]);
    mine[0].name = "x";
  });
  console.log("not reached");
}
"#;

/// The lock's stop flushes stdout before its message, as a panic does.
#[test]
fn the_lock_s_exit_keeps_the_program_order() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "lock_exit", LOCK_EXIT);
    let out = one_pipe(&exe);
    assert!(
        out.starts_with("before\npanic: cannot modify a value an `RwLock` holds"),
        "{out:?}"
    );
    assert!(!out.contains("not reached"), "{out:?}");
}

/// The locks' stops while eight tasks print to a pipe nobody reads, so one blocks in its write with
/// the writer's lock: a write to a value an `RwLock` holds inside its `read` callback, and a
/// `Mutex`'s `with` there. Each stop flushes stdout on its way out, with the exit's bounded wait.
const LOCK_STOP_BESIDE_A_STUCK_WRITE: &str = r#"class Item {
  name: string = "a";
}

class Store {
  items: Item[] = [new Item()];
}

async function printer(): Promise<void> {
  while (true) {
    console.log("a line that fills the pipe ".repeat(8));
    await yieldNow();
  }
}

// Called outside a `read` callback too: its `with` is checked when it runs.
function bump(m: shared<Mutex<number>>): void {
  m.with((n) => {
    n += 1;
  });
}

function main() {
  for (let i = 0; i < 8; i++) {
    void spawn(printer());
  }
  const end = performance.now() + 2000;
  while (performance.now() < end) {}
  const rw = shared(new RwLock<Store>(new Store()));
  const m = shared(new Mutex<number>(0));
  bump(m);
  rw.read((v) => {
    if (process.argv[2] == "with") {
      bump(m);
    } else {
      const mine: Item[] = [];
      mine.push(v.items[0]);
      mine[0].name = "x";
    }
  });
}
"#;

/// Each stop ends the program with its message (the deadline only bounds a hang). Without its
/// flush the message's write waits for the stuck writer.
#[test]
fn a_lock_s_stop_does_not_wait_for_a_stuck_write() {
    use std::io::Read;
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "lock_stuck", LOCK_STOP_BESIDE_A_STUCK_WRITE);
    for (how, says) in [
        ("write", "panic: cannot modify a value an `RwLock` holds"),
        ("with", "panic: `with` cannot run inside a `read` callback"),
    ] {
        let mut child = command(&exe)
            .arg(how)
            .env("VELT_THREADS", "4")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if start.elapsed() > std::time::Duration::from_secs(60) {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let status = status.unwrap_or_else(|| panic!("{how}: it hangs"));
        assert_eq!(status.code(), Some(101), "{how}: {status}");
        let mut err = String::new();
        let mut pipe = child.stderr.take().unwrap();
        pipe.read_to_string(&mut err).unwrap();
        assert!(err.contains(says), "{how}: {err:?}");
    }
}

/// An exit the runtime takes by itself: an allocation it cannot make. A typed array of 2^47 - 1
/// bytes, the most std passes on to the runtime's allocator, cannot fit in a 47-bit address space
/// on any target, so the allocation fails (std/lang/typed_array/core.velt `bufferLength`; a
/// string too long is std's own stop since `join` is std's).
const RUNTIME_EXIT: &str = r#"function main() {
  const piece = new Uint8Array(1 << 20);
  console.log("before");
  const bytes = new Uint8Array(piece.length * 134217728 - 1);
  console.log(bytes.length);
}
"#;

/// An exit the runtime takes by itself writes its message, and then the end of the process
/// writes out what stdout holds (std's flush, registered at the start; the runtime calls no std
/// code): on one pipe the message comes first. Nothing printed is lost.
#[test]
fn a_runtime_exit_s_message_comes_before_the_stdout_flushed_after_it() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "runtime_exit", RUNTIME_EXIT);
    let out = one_pipe(&exe);
    assert_eq!(
        out,
        "panic: memory allocation of 140737488355327 bytes failed\nbefore\n"
    );
}

/// About 1.2 MB: lines, then a large byte array (written past the buffers), then two lines. That
/// the array goes out after what the buffers hold (`writeThrough`) the golden std/stdout_write
/// holds: here the lines before it have reached the OS already.
const BIG: &str = r#"import { stdout } from "velt/process";

function main() {
  const line = "x".repeat(99);
  for (let i = 0; i < 10000; i++) {
    console.log(line);
  }
  stdout.write(new Array<u8>(200000).fill(121));
  console.log("");
  console.log("end");
}
"#;

const BIG_LEN: usize = 10000 * 100 + 200000 + 1 + 4;

fn check_big(out: &[u8]) {
    assert_eq!(out.len(), BIG_LEN);
    let lines = 10000 * 100;
    assert!(out[..lines]
        .chunks(100)
        .all(|l| l[..99].iter().all(|&b| b == b'x') && l[99] == b'\n'));
    assert!(out[lines..lines + 200000].iter().all(|&b| b == b'y'));
    assert_eq!(&out[lines + 200000..], b"\nend\n");
}

#[test]
fn large_output_reaches_a_pipe_complete() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "big", BIG);
    let mut child = command(&exe)
        .env("VELT_STDOUT_STATS", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(child.wait().unwrap().success());
    check_big(&out);
    // Large writes: 64 KiB blocks and the array in one, about 20 in all; a write per line would
    // be 10,000.
    let writes: usize = err
        .lines()
        .find_map(|l| l.strip_prefix("stdout stats: writes="))
        .unwrap_or_else(|| panic!("no stats in {err:?}"))
        .trim()
        .parse()
        .unwrap();
    assert!((2..=40).contains(&writes), "{writes} writes");
}

/// A non-blocking pipe that fills up (`EAGAIN`) while its reader is busy: the writer waits for
/// room, as Node's synchronous writes to a pipe do, and loses nothing.
#[cfg(unix)]
#[test]
fn a_full_non_blocking_pipe_is_waited_for() {
    use std::os::fd::{FromRawFd, OwnedFd};
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "big_nb", BIG);
    let mut fds = [0; 2];
    // SAFETY: `fds` has room for the two descriptors `pipe` makes.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: both descriptors are fresh and owned from here on.
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    // SAFETY: `fds[1]` is open; only its status flags change.
    unsafe {
        let flags = libc::fcntl(fds[1], libc::F_GETFL);
        assert!(libc::fcntl(fds[1], libc::F_SETFL, flags | libc::O_NONBLOCK) == 0);
    }
    // A small pipe on Linux (16 KiB, macOS's starting size), so it is full once it holds that.
    #[cfg(target_os = "linux")]
    // SAFETY: `fds[1]` is open; only its capacity changes.
    unsafe {
        assert!(
            libc::fcntl(fds[1], libc::F_SETPIPE_SZ, FULL as libc::c_int) >= FULL as libc::c_int
        );
    }
    let mut child = command(&exe).stdout(Stdio::from(write)).spawn().unwrap();
    // The reader starts only once the pipe is full: the writer has met `EAGAIN` by then.
    let start = std::time::Instant::now();
    while queued(fds[0]) < FULL {
        assert!(start.elapsed().as_secs() < 60, "the pipe never filled");
        std::thread::yield_now();
    }
    let mut out = Vec::new();
    std::fs::File::from(read).read_to_end(&mut out).unwrap();
    assert!(child.wait().unwrap().success());
    check_big(&out);
}

/// How full a pipe must be before the reader of [`a_full_non_blocking_pipe_is_waited_for`] starts.
#[cfg(unix)]
const FULL: usize = 16384;

/// The bytes waiting in the pipe whose read end is `fd`.
#[cfg(unix)]
fn queued(fd: i32) -> usize {
    let mut n: libc::c_int = 0;
    // SAFETY: `fd` is open; `FIONREAD` writes one `int`.
    assert_eq!(unsafe { libc::ioctl(fd, libc::FIONREAD, &mut n) }, 0);
    n as usize
}

/// A task on another worker blocks in a stdout write that holds the writer's shared lock (4 MiB
/// into a pipe nobody reads), then `main` panics: the flush before the panic waits about two
/// seconds for the lock, and the panic's line goes straight to stderr, never through the lock.
/// With the argument `caught` the panic is caught (`panicRaise`'s flush is bounded the same way)
/// and `main` exits with code 7. With the argument `thrown` it throws an error nothing catches, whose
/// report goes out the same way (`uncaughtWrite`). With one worker the task would block `main`'s thread too, so
/// `main` panics at once. The loop gives the task time to take the lock: if it hasn't yet, the
/// test passes without testing much, never fails (the shared buffer stays empty, so `main`
/// writes nothing to the full pipe).
const BLOCKED: &str = r#"import { catchPanic, workerCount } from "velt/task";

async function flood(started: Shared<Atomic<bool>>): Promise<void> {
  const big = "x".repeat(1 << 22);
  started.store(true);
  console.log(big);
}

async function panics(): Promise<void> {
  await yieldNow();
  panic("caught panics true");
}

async function main() {
  const caught = process.argv.length > 2 && process.argv[2] == "caught";
  const thrown = process.argv.length > 2 && process.argv[2] == "thrown";
  if (workerCount() > 1) {
    const started = shared(new Atomic<bool>(false));
    const p = spawn(flood(started), { worker: 1 });
    while (!started.load()) {}
    let acc = 0;
    for (let i = 0; i < 20000000; i++) {
      acc += i % 3;
    }
    if (caught) {
      try {
        await catchPanic(() => panics());
      } catch (e) {
        process.exit(7);
      }
    }
    if (thrown) {
      throw new Error(`main throws ${acc > 0}`);
    }
    panic(`main panics ${acc > 0}`);
    await p;
  }
  if (caught) {
    try {
      await catchPanic(() => panics());
    } catch (e) {
      process.exit(7);
    }
  }
  if (thrown) {
    throw new Error("main throws true");
  }
  panic("main panics true");
}
"#;

#[test]
fn a_panic_is_not_held_up_by_a_thread_blocked_in_a_write() {
    use std::sync::mpsc;
    use std::time::Duration;
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "blocked", BLOCKED);
    for (how, code, line) in [
        ("", 101, "panic: main panics true"),
        ("caught", 7, "panic: caught panics true"),
        ("thrown", 1, "Uncaught Error: main throws true at "),
    ] {
        let mut child = command(&exe)
            .arg(how)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // stdout stays open and unread until the child is gone.
        let _stdout = child.stdout.take();
        let mut stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut err = String::new();
            let _ = stderr.read_to_string(&mut err);
            let _ = tx.send(err);
        });
        let Ok(err) = rx.recv_timeout(Duration::from_secs(60)) else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{how:?}: the program never ended (a minute)");
        };
        assert_eq!(child.wait().unwrap().code(), Some(code), "{how:?}: {err}");
        assert!(err.contains(line), "{how:?}: {err}");
    }
}

/// Prints 200,000 lines to the stream its argument names (`out` or `err`), then `end` to the
/// other one.
const CLOSED: &str = r#"function main() {
  const toErr = process.argv[2] === "err";
  for (let i = 0; i < 200000; i++) {
    if (toErr) {
      console.error(`line ${i}`);
    } else {
      console.log(`line ${i}`);
    }
  }
  if (toErr) {
    console.log("end");
  } else {
    console.error("end");
  }
}
"#;

/// A stream whose reader is gone (`EPIPE`; `ERROR_NO_DATA` on Windows) stops taking writes and
/// the program goes on to its end, as Node, which ignores `SIGPIPE`, does: `velt run p | head -1`
/// was killed by `SIGPIPE` (exit 141) before it printed `end` (#3977).
#[test]
fn a_stream_whose_reader_is_gone_lets_the_program_go_on() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "closed", CLOSED);
    for stream in ["out", "err"] {
        let mut child = command(&exe)
            .arg(stream)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (mut closed, mut other): (Box<dyn Read>, Box<dyn Read>) = match stream {
            "out" => (
                Box::new(child.stdout.take().unwrap()),
                Box::new(child.stderr.take().unwrap()),
            ),
            _ => (
                Box::new(child.stderr.take().unwrap()),
                Box::new(child.stdout.take().unwrap()),
            ),
        };
        // The first bytes, then the reader goes away, as `head -1` does.
        let mut first = [0u8; 6];
        closed.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"line 0");
        drop(closed);
        let mut rest = String::new();
        other.read_to_string(&mut rest).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(rest, "end\n", "{stream}: the program went on to its end");
        assert!(status.success(), "{stream}: {status:?}");
    }
}

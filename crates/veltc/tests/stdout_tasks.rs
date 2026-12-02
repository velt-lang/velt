//! Standard output of a program whose tasks run on several workers: what a task prints before
//! the workers go idle reaches a pipe while the program still runs, and lines printed by many
//! tasks at once arrive whole, in order per task, in large blocks; nothing is written after an
//! exit's output.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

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
    let exe = dir.join(name);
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

/// Like a server that logs and then waits for connections, for a day.
const IDLE: &str = r#"async function main() {
  console.log("ready");
  await sleep(86_400_000);
}
"#;

/// Kills the child when dropped, so a failing assertion does not leave it sleeping.
struct KillOnDrop(std::process::Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The program sleeps for a day after printing, so the line can only arrive through the flush
/// when the workers go idle: no deadline on how soon (a loaded machine may take seconds just to
/// start the process), only a hang guard in case it never does.
#[test]
fn piped_output_is_flushed_when_workers_idle() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "idle", IDLE);
    let mut child = KillOnDrop(command(&exe).stdout(Stdio::piped()).spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(read.map(|_| line));
    });
    let line = rx
        .recv_timeout(Duration::from_secs(120))
        .expect("no output after 120 s: buffered output is not flushed when the workers idle")
        .unwrap();
    assert_eq!(line.trim_end(), "ready");
    // The line arrived while the program sleeps: it was flushed at idle, not at exit.
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "the program exited before its output arrived"
    );
    drop(child);
}

/// 64 tasks each print 1000 lines of several arguments. Even tasks yield every 100 lines
/// (moving between workers), odd ones print everything in one go (crossing the buffer size
/// mid-line).
const STRESS: &str = r#"async function printer(id: i64): Promise<void> {
  const pad = "x".repeat(120);
  for (let line = 0; line < 1000; line++) {
    const n = (id * 7 + line * 13) % 120;
    console.log(`t=${id}`, `l=${line}`, pad.slice(0, n), n);
    if ((line + 1) % ((id & 1) == 1 ? 1000 : 100) == 0) {
      await yieldNow();
    }
  }
}

async function main() {
  const tasks: Promise<void>[] = [];
  for (let i = 0; i < 64; i++) {
    tasks.push(spawn(printer(i)));
  }
  for (const t of tasks) {
    await t;
  }
}
"#;

/// Check one stress line: `t=<id> l=<line> <n x's> <n>`; returns (id, line).
fn parse_stress_line(line: &str) -> (usize, usize) {
    let num = |s: Option<&str>| -> usize {
        s.and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("corrupted line: {line:?}"))
    };
    let parts: Vec<&str> = line.split(' ').collect();
    let [t, l, pad, n] = parts[..] else {
        panic!("corrupted line: {line:?}")
    };
    let (id, no, n) = (
        num(t.strip_prefix("t=")),
        num(l.strip_prefix("l=")),
        num(Some(n)),
    );
    let pad_ok = pad.len() == n && pad.bytes().all(|b| b == b'x');
    assert!(
        pad_ok && n == (id * 7 + no * 13) % 120,
        "corrupted line: {line:?}"
    );
    (id, no)
}

/// The `writes=` count of the `stdout stats:` line a debug runtime prints at exit.
fn stdout_writes(stderr: &str) -> usize {
    stderr
        .lines()
        .find_map(|l| l.strip_prefix("stdout stats: writes="))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("no `stdout stats` line in stderr:\n{stderr}"))
}

/// Lines from 64 tasks on 8 workers arrive whole and in order per task, and piped output goes out
/// in large blocks: the debug runtime counts its writes to stdout (`VELT_STDOUT_STATS=1`), which
/// must be far fewer than the lines (one write per line is the regression this guards against). A
/// count, not a duration: a small write to a pipe costs 25 times more on macOS than on Linux, so a
/// time limit set for one platform misses the regression on the other.
#[test]
fn concurrent_tasks_never_interleave_within_a_line() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "stdout_stress", STRESS);
    for _ in 0..3 {
        let out = command(&exe)
            .env("VELT_THREADS", "8")
            .env("VELT_STDOUT_STATS", "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(out.status.success(), "{}\n{stderr}", out.status);
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let mut next = vec![0usize; 64];
        let mut count = 0;
        for line in stdout.lines() {
            let (id, no) = parse_stress_line(line);
            assert_eq!(no, next[id], "task {id} lines out of order");
            next[id] += 1;
            count += 1;
        }
        assert_eq!(count, 64_000);
        // The counter exists in the debug runtime, which a debug build of the program links.
        if cfg!(debug_assertions) {
            let writes = stdout_writes(&stderr);
            assert!(
                writes <= count / 100,
                "stdout stress: {writes} writes for {count} lines (piped output must be block-buffered)"
            );
        }
    }
}

/// The runtime's own exit (an array larger than memory) on a worker that printed nothing and has
/// been busy since before `main` printed, so it wrote nothing out by going idle; `main` published
/// what it printed at its `yieldNow` and keeps its own worker busy.
const FATAL_ON_A_WORKER: &str = r#"const started = new Atomic<bool>(false);
const printed = new Atomic<bool>(false);

async function fail(n: number): Promise<void> {
  started.store(true);
  while (!printed.load()) {}
  const xs = new Array<number>(n).fill(0);
  console.log(xs.length);
}

async function main() {
  const zero = Math.min(Date.now(), 0);
  const task = spawn(fail(zero + 2 ** 48 + 8));
  const end = Date.now() + 20_000;
  while (!started.load() && Date.now() < end) {}
  console.log("before");
  await yieldNow();
  printed.store(true);
  while (Date.now() < end) {}
  await task;
}
"#;

/// A fatal error on a worker that never wrote stdout still writes what another thread printed
/// (on Windows `ExitProcess` runs the exit's flush only on a thread it was set up for).
#[test]
fn a_fatal_error_on_a_worker_that_printed_nothing_writes_the_output() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "stdout_fatal", FATAL_ON_A_WORKER);
    for run in 0..10 {
        let start = std::time::Instant::now();
        let out = command(&exe).env("VELT_THREADS", "2").output().unwrap();
        let took = start.elapsed();
        assert_eq!(out.status.code(), Some(101), "run {run}: {}", out.status);
        assert!(
            took < Duration::from_secs(15),
            "run {run}: `main` ran the task itself after {took:?}"
        );
        let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(text, "before\n", "run {run}");
    }
}

/// `main` prints and publishes numbered lines without end; once it published 2000, a task on the
/// other worker notes the last line `main` published (in the file `VELT_TEST_MARK` names) and
/// fails in the runtime's Rust. On Windows `ExitProcess` ends `main`'s thread first, often while it
/// holds stdout's lock (a publish, a write of the shared buffer).
const FATAL_WHILE_MAIN_PRINTS: &str = r#"import { writeFileSync } from "velt/fs";

const published = new Atomic<i64>(-1);

async function fail(n: number, mark: string): Promise<void> {
  while (published.load() < 2000) {}
  writeFileSync(mark, `${published.load()}`);
  const xs = new Array<number>(n).fill(0);
  console.log(xs.length);
}

async function main() {
  const zero = Math.min(Date.now(), 0);
  const task = spawn(fail(zero + 2 ** 48 + 8, process.env.VELT_TEST_MARK ?? "mark.txt"));
  const end = Date.now() + 20_000;
  for (let i: i64 = 0; Date.now() < end; i++) {
    console.log(`line ${i}`);
    await yieldNow();
    published.store(i);
  }
  await task;
}
"#;

/// A fatal error while another thread holds stdout's lock writes what was published, once: every
/// line up to the last one published before the error, in order, each once. On Windows the exit's
/// flush waited two seconds for the lock the ended thread would never let go, then wrote nothing
/// of the shared buffer (in about one exit in ten). Stdout to a file, where no write waits for a
/// reader.
#[test]
fn a_fatal_error_while_another_thread_holds_the_lock_writes_what_was_published() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "stdout_fatal_lock", FATAL_WHILE_MAIN_PRINTS);
    let file = dir.path().join("out.txt");
    let mark = dir.path().join("mark.txt");
    for run in 0..20 {
        let _ = std::fs::remove_file(&mark);
        let start = std::time::Instant::now();
        let out = command(&exe)
            .env("VELT_THREADS", "2")
            .env("VELT_TEST_MARK", &mark)
            .stdout(std::fs::File::create(&file).unwrap())
            .output()
            .unwrap();
        let took = start.elapsed();
        assert_eq!(out.status.code(), Some(101), "run {run}: {}", out.status);
        assert!(took < Duration::from_secs(15), "run {run}: took {took:?}");
        let published: usize = std::fs::read_to_string(&mark)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).replace("\r\n", "\n");
        let mut lines = 0;
        for (i, line) in text.lines().enumerate() {
            assert_eq!(line, format!("line {i}"), "run {run}");
            lines += 1;
        }
        assert!(text.ends_with('\n'), "run {run}: a torn last line");
        assert!(
            lines > published,
            "run {run}: {lines} lines, but line {published} was published"
        );
    }
}

/// Eight tasks print without end while `main` prints `MARK` and exits: the exit's flush writes
/// what was published, then `MARK`, and no other thread writes after it. Before, the workers went
/// on writing whole blocks while `exit` ran, and the end of the process cut the last of those
/// writes at a page (a torn last line, about one exit in 25 on Linux).
const EXIT_UNDER_LOAD: &str = r#"async function printer(id: i64): Promise<void> {
  const pad = "x".repeat(120);
  for (let line = 0; ; line++) {
    const n = (id * 7 + line * 13) % 120;
    console.log(`t=${id}`, `l=${line}`, pad.slice(0, n), n);
    if (line % 100 == 99) {
      await yieldNow();
    }
  }
}

async function main() {
  const tasks: Promise<void>[] = [];
  for (let i = 0; i < 8; i++) {
    tasks.push(spawn(printer(i)));
  }
  await sleep(100);
  console.log("MARK");
  process.exit(3);
}
"#;

/// An exit while other tasks print: `MARK` is the file's last line, whole, after whole lines in
/// order per task, as in Node, where nothing prints after `process.exit`. Ten exits, stdout to a
/// file, as the tear showed there.
#[test]
fn an_exit_while_tasks_print_is_the_last_output() {
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "stdout_exit", EXIT_UNDER_LOAD);
    let file = dir.path().join("out.txt");
    for run in 0..10 {
        let out = command(&exe)
            .env("VELT_THREADS", "8")
            .stdout(std::fs::File::create(&file).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(3), "run {run}: {}", out.status);
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).replace("\r\n", "\n");
        let (before, last) = text
            .strip_suffix("MARK\n")
            .map(|b| (b, "MARK"))
            .unwrap_or_else(|| (&text, text.lines().last().unwrap_or("")));
        assert_eq!(
            last, "MARK",
            "run {run}: output after the exit's MARK (or none): {last:?}"
        );
        let mut next = [0usize; 8];
        for line in before.lines() {
            let (id, no) = parse_stress_line(line);
            assert_eq!(no, next[id], "run {run}: task {id} lines out of order");
            next[id] += 1;
        }
    }
}

/// Eight tasks print to a pipe nobody reads, so one blocks in its write with the writer's lock,
/// while the program stops in std (a variable read before it is set): the exit's flush waits a
/// bounded time, and the report's write to stderr after it must not wait for that lock again.
const EXIT_BESIDE_A_STUCK_WRITE: &str = r#"async function printer(): Promise<void> {
  while (true) {
    console.log("a line that fills the pipe ".repeat(8));
    await yieldNow();
  }
}

function read(): number {
  return late;
}

for (let i = 0; i < 8; i++) {
  void spawn(printer());
}
const end = performance.now() + 2000;
while (performance.now() < end) {}
read();
let late = Number("1");
"#;

/// The program ends and its report is on stderr. The deadline only bounds a hang.
#[test]
fn a_stop_s_report_does_not_wait_for_a_stuck_write() {
    use std::io::Read;
    let dir = test_dir::TestDir::new();
    let exe = build(dir.path(), "stdout_stuck", EXIT_BESIDE_A_STUCK_WRITE);
    let child = command(&exe)
        .env("VELT_THREADS", "4")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = KillOnDrop(child);
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "it hangs");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(1), "{status}");
    let mut err = String::new();
    let mut pipe = child.0.stderr.take().unwrap();
    pipe.read_to_string(&mut err).unwrap();
    assert!(
        err.contains("Uncaught ReferenceError: Cannot access 'late' before initialization"),
        "{err:?}"
    );
}

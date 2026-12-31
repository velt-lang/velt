//! Support for tests/reload.rs: a `velt dev` session with captured (timestamped) output, a tiny
//! HTTP client, requests left running in the background, and a probe that counts refused
//! connections.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod job;

/// How long one expectation may take (an `--exe` rebuild in a debug build of `velt` included).
/// Generous like the golden harness's: under a full gate run the machine is saturated, and a
/// first `--exe` build took over 30 s there.
const TIMEOUT: Duration = Duration::from_secs(120);

/// How long a request left running may wait: over a rebuild and the expectations before the one
/// that releases it, each of which may take [`TIMEOUT`].
const HELD: Duration = Duration::from_secs(4 * TIMEOUT.as_secs());

/// Captured lines of both output streams, with the time each arrived.
#[derive(Default)]
struct Log {
    stdout: Vec<(Instant, String)>,
    stderr: Vec<(Instant, String)>,
}

/// Positions in the output: expectations of a step look only at lines after its mark.
#[derive(Clone, Copy, Default)]
pub struct Mark {
    stdout: usize,
    stderr: usize,
}

/// A running `velt dev` (on Unix in the test's process group, so a signal to the test's group,
/// as a test runner's time limit or Ctrl-C sends, ends it too; on Windows in a job object, so the
/// programs it starts end with it).
pub struct Dev {
    child: Child,
    log: Arc<Mutex<Log>>,
    #[cfg(windows)]
    job: job::Job,
}

impl Dev {
    /// `velt dev <mode flags> main.velt` in `dir`.
    pub fn start(dir: &Path, mode: &[&str]) -> Dev {
        Dev::start_with_env(dir, mode, &[])
    }

    /// [`Dev::start`] with extra environment variables.
    pub fn start_with_env(dir: &Path, mode: &[&str], env: &[(&str, &str)]) -> Dev {
        Dev::start_of(dir, "main.velt", mode, env)
    }

    /// `velt dev` with `mode` of `input` in `dir`.
    pub fn start_of(dir: &Path, input: &str, mode: &[&str], env: &[(&str, &str)]) -> Dev {
        Self::with_input(dir, input, mode, env, Stdio::null())
    }

    /// A program that reads one line to let a call in progress continue after a save.
    #[allow(dead_code)]
    pub fn waiting(dir: &Path, env: &[(&str, &str)]) -> (Dev, std::process::ChildStdin) {
        let mut dev = Self::with_input(dir, "main.velt", &["--timings"], env, Stdio::piped());
        let input = dev.child.stdin.take().expect("piped input");
        (dev, input)
    }

    fn with_input(
        dir: &Path,
        input: &str,
        mode: &[&str],
        env: &[(&str, &str)],
        stdin: Stdio,
    ) -> Dev {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.envs(env.iter().copied());
        cmd.arg("dev")
            .args(mode)
            .arg(input)
            .current_dir(dir)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("start velt dev");
        #[cfg(windows)]
        let job = job::Job::holding(&child);
        let log = Arc::new(Mutex::new(Log::default()));
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        capture(out, log.clone(), |l| &mut l.stdout);
        capture(err, log.clone(), |l| &mut l.stderr);
        Dev {
            child,
            log,
            #[cfg(windows)]
            job,
        }
    }

    /// End the supervisor alone, at once: it runs no code for it (SIGKILL, `TerminateProcess`).
    #[allow(dead_code)]
    pub fn kill_hard(&mut self) {
        self.child.kill().expect("killed");
        self.child.wait().expect("waited for");
    }

    /// End the supervisor alone, as its user does ([`stop`]).
    #[cfg(any(target_os = "linux", windows))]
    #[allow(dead_code)]
    pub fn stop_only(&mut self) {
        stop(&mut self.child);
    }

    /// The supervisor's process id.
    #[allow(dead_code)]
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Send `signal` to the supervisor alone (as a process manager would).
    #[cfg(unix)]
    pub fn signal(&self, signal: i32) {
        let pid = i32::try_from(self.child.id()).expect("pid");
        // SAFETY: plain syscall on our own child's pid (not yet reaped, so not reused).
        unsafe { libc::kill(pid, signal) };
    }

    /// Whether `signal` was sent to the supervisor and not yet delivered (Linux: the pending
    /// sets in `/proc/<pid>/status`). Two signals sent before the first is delivered count as
    /// one, so a test that sends a second one waits for the first to be delivered.
    #[cfg(target_os = "linux")]
    pub fn signal_pending(&self, signal: i32) -> bool {
        let pid = self.child.id();
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        status.lines().any(|line| {
            let mask = match line.split_once(':') {
                Some(("SigPnd" | "ShdPnd", mask)) => mask.trim(),
                _ => return false,
            };
            u64::from_str_radix(mask, 16).is_ok_and(|m| m & (1 << (signal - 1)) != 0)
        })
    }

    /// The supervisor's child processes (Linux: `/proc/<pid>/task/<pid>/children`).
    #[cfg(target_os = "linux")]
    pub fn children(&self) -> Vec<u32> {
        let pid = self.child.id();
        std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|p| p.parse().ok())
            .collect()
    }

    /// The processes there are of this `velt dev` without itself: hosts, and what they started, also when
    /// whoever started it has ended. (Linux: each has the name of the dev channel in its environment.
    /// Windows: those of the test's job, without the console Windows gives `velt dev`.)
    #[cfg(any(target_os = "linux", windows))]
    #[allow(dead_code)]
    pub fn processes(&self) -> Vec<u32> {
        let own = self.child.id();
        #[cfg(windows)]
        let all: Vec<u32> = self.job.programs().into_iter().map(|p| p.0).collect();
        #[cfg(target_os = "linux")]
        let all = {
            let channel = format!("velt-dev-{own}-");
            let of = |e: std::fs::DirEntry| e.file_name().to_string_lossy().parse::<u32>().ok();
            let has = |pid: &u32| {
                let env = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
                env.windows(channel.len()).any(|w| w == channel.as_bytes())
            };
            let entries = std::fs::read_dir("/proc").expect("/proc").flatten();
            entries.filter_map(of).filter(has).collect::<Vec<_>>()
        };
        all.into_iter().filter(|&pid| pid != own).collect()
    }

    /// The names and command lines of [`Self::processes`], for a test that finds too many (Windows: of
    /// everything in the job).
    #[cfg(any(target_os = "linux", windows))]
    #[allow(dead_code)]
    pub fn described(&self) -> String {
        #[cfg(windows)]
        return self.job.described();
        #[cfg(target_os = "linux")]
        (self.processes().into_iter())
            .map(|pid| {
                let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
                format!(
                    "{pid}: {}\n",
                    String::from_utf8_lossy(&line).replace('\0', " ")
                )
            })
            .collect()
    }

    /// Wait up to `limit` for the supervisor to exit; its exit code (128 + signal if a signal
    /// ended it).
    #[cfg(unix)]
    pub fn wait_exit(&mut self, limit: Duration) -> Option<i32> {
        use std::os::unix::process::ExitStatusExt;
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.code().or(status.signal().map(|s| 128 + s));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// The current end of both streams.
    pub fn mark(&self) -> Mark {
        let log = self.log.lock().unwrap();
        Mark {
            stdout: log.stdout.len(),
            stderr: log.stderr.len(),
        }
    }

    /// Wait for a stderr line after `mark` containing `needle`; when it arrived.
    pub fn wait_stderr(&self, mark: Mark, needle: &str) -> Result<Instant, String> {
        self.wait_stderr_any(mark, &[needle])
    }

    /// Wait for a stderr line after `mark` containing any of `needles`; when it arrived.
    pub fn wait_stderr_any(&self, mark: Mark, needles: &[&str]) -> Result<Instant, String> {
        let mut found = None;
        self.wait(|log| {
            found = log.stderr[mark.stderr..]
                .iter()
                .find(|(_, l)| needles.iter().any(|n| l.contains(n)))
                .map(|(at, _)| *at);
            found.is_some()
        })
        .map_err(|log| format!("no {needles:?} on stderr:\n{log}"))?;
        Ok(found.unwrap_or_else(Instant::now))
    }

    /// Wait until `velt dev` has said what became of the save after `mark`. The program's own lines come by
    /// another pipe, which another thread reads: that they are here says nothing of what is on stderr yet.
    #[allow(dead_code)]
    pub fn wait_outcome(&self, mark: Mark) {
        // (`reloaded`: the program had ended.)
        let words = ["hot-swapped", "restarted", "reloaded"].map(|w| format!("velt dev: {w}"));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        (self.wait_stderr_any(mark, &words)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// Wait for a stderr line after `mark` for which `matches` holds (`what` describes it).
    #[allow(dead_code)]
    pub fn wait_stderr_where(
        &self,
        mark: Mark,
        what: &str,
        matches: impl Fn(&str) -> bool,
    ) -> Result<Instant, String> {
        let mut found = None;
        self.wait(|log| {
            found = log.stderr[mark.stderr..]
                .iter()
                .find(|(_, l)| matches(l))
                .map(|(at, _)| *at);
            found.is_some()
        })
        .map_err(|log| format!("no {what} on stderr:\n{log}"))?;
        Ok(found.unwrap_or_else(Instant::now))
    }

    /// The stderr lines after `mark`.
    #[allow(dead_code)]
    pub fn stderr_since(&self, mark: Mark) -> Vec<String> {
        let log = self.log.lock().unwrap();
        log.stderr[mark.stderr..]
            .iter()
            .map(|(_, l)| l.clone())
            .collect()
    }

    /// The lines on standard output since `mark`.
    #[allow(dead_code)]
    pub fn stdout_since(&self, mark: Mark) -> Vec<String> {
        let log = self.log.lock().unwrap();
        (log.stdout[mark.stdout..].iter())
            .map(|(_, l)| l.clone())
            .collect()
    }

    /// Wait for the stdout line `line` after `mark`.
    pub fn wait_stdout(&self, mark: Mark, line: &str) -> Result<(), String> {
        self.wait(|log| log.stdout[mark.stdout..].iter().any(|(_, l)| l == line))
            .map_err(|log| format!("no `{line}` on stdout:\n{log}"))
    }

    /// Wait until the stdout line `line` came `times` times after `mark`.
    #[allow(dead_code)]
    pub fn wait_stdout_times(&self, mark: Mark, line: &str, times: usize) -> Result<(), String> {
        let came = |log: &Log| {
            let lines = log.stdout[mark.stdout..].iter();
            lines.filter(|(_, l)| l == line).count() >= times
        };
        self.wait(came)
            .map_err(|log| format!("`{line}` not {times} times on stdout:\n{log}"))
    }

    /// Wait for a stdout line starting with `prefix`; the rest of the latest such line.
    #[allow(dead_code)]
    pub fn stdout_after(&self, prefix: &str) -> Result<String, String> {
        let mut rest = None;
        self.wait(|log| {
            rest = log
                .stdout
                .iter()
                .rev()
                .find_map(|(_, l)| l.strip_prefix(prefix))
                .map(str::to_string);
            rest.is_some()
        })
        .map_err(|log| format!("the program printed no `{prefix}…`:\n{log}"))?;
        Ok(rest.unwrap_or_default())
    }

    /// Wait for a stdout line after `mark` with `text` in it; the latest such line.
    #[allow(dead_code)]
    pub fn stdout_line(&self, mark: Mark, text: &str) -> Result<String, String> {
        let mut line = None;
        self.wait(|log| {
            let mut after = log.stdout[mark.stdout..].iter().rev();
            line = after
                .find(|(_, l)| l.contains(text))
                .map(|(_, l)| l.clone());
            line.is_some()
        })
        .map_err(|log| format!("no `{text}` on stdout:\n{log}"))?;
        Ok(line.unwrap_or_default())
    }

    /// The port from the program's latest `listening on ...<port>` line.
    pub fn port(&self) -> Result<u16, String> {
        let mut port = None;
        self.wait(|log| {
            port = log
                .stdout
                .iter()
                .rev()
                .find_map(|(_, l)| l.strip_prefix("listening on "))
                .and_then(|rest| rest.rsplit([':', ' ']).next()?.parse().ok());
            port.is_some()
        })
        .map_err(|log| format!("the program printed no `listening on <port>`:\n{log}"))?;
        Ok(port.unwrap_or_default())
    }

    /// Poll the log until `done` holds; on timeout return the whole log.
    /// Everything `velt dev` printed so far, for a failure message.
    #[allow(dead_code)]
    pub fn transcript(&self) -> String {
        let log = self.log.lock().unwrap();
        format!(
            "--- stdout ---
{}
--- stderr ---
{}",
            text(&log.stdout),
            text(&log.stderr)
        )
    }

    fn wait(&self, mut done: impl FnMut(&Log) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            {
                let log = self.log.lock().unwrap();
                if done(&log) {
                    return Ok(());
                }
                if Instant::now() > deadline {
                    return Err(format!(
                        "--- stdout ---\n{}\n--- stderr ---\n{}",
                        text(&log.stdout),
                        text(&log.stderr)
                    ));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Dev {
    /// End `velt dev` and its programs, and wait until they have exited: on Windows their
    /// directory can't be removed while they hold files in it.
    fn drop(&mut self) {
        #[cfg(windows)]
        let ended = self.job.end();
        stop(&mut self.child);
        #[cfg(windows)]
        if !ended && !std::thread::panicking() {
            panic!("the programs `velt dev` started did not exit");
        }
    }
}

/// End a started `velt dev` and wait until it has exited. On Unix `velt dev` runs in the test's
/// process group, not one of its own, so it ends its program itself: SIGTERM, its graceful stop;
/// once a limit passes without that (a program that doesn't drain within the stop grace), a
/// second SIGTERM, which exits at once and kills the program; SIGKILL only after that.
pub fn stop(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        for _ in 0..2 {
            // SAFETY: plain syscall on our own child's pid (not yet reaped, so not reused).
            unsafe { libc::kill(pid, libc::SIGTERM) };
            // timing: a limit on a stop that doesn't come; the first SIGTERM is delivered long
            // before it ends, so the second one doesn't merge with it.
            let limit = Instant::now() + Duration::from_secs(10);
            while child.try_wait().is_ok_and(|s| s.is_none()) && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !child.try_wait().is_ok_and(|s| s.is_none()) {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Captured lines as text.
fn text(lines: &[(Instant, String)]) -> String {
    let lines: Vec<&str> = lines.iter().map(|(_, l)| l.as_str()).collect();
    lines.join("\n")
}

fn capture(
    stream: impl Read + Send + 'static,
    log: Arc<Mutex<Log>>,
    lines: fn(&mut Log) -> &mut Vec<(Instant, String)>,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            lines(&mut log.lock().unwrap()).push((Instant::now(), line));
        }
    });
}

/// `GET path` on 127.0.0.1:`port`; the response body, or why there is none.
pub fn get(port: u16, path: &str) -> Result<String, String> {
    wait_for(port, path, TIMEOUT)
}

/// [`get`], waiting for the answer `limit` at most.
fn wait_for(port: u16, path: &str, limit: Duration) -> Result<String, String> {
    request(port, path, limit).map_err(|e| format!("{:?}: {e}", e.kind()))
}

fn request(port: u16, path: &str, limit: Duration) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    // A hang guard: a handler held across a reload (tests/reload/in_flight) answers once the
    // test releases it.
    stream.set_read_timeout(Some(limit))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    match response.split_once("\r\n\r\n") {
        Some((_, body)) => Ok(body.to_string()),
        None => Err(std::io::Error::other(format!("no body in `{response}`"))),
    }
}

/// A `GET` left running: its body (or why there is none) and when it arrived.
pub struct Background(JoinHandle<(Instant, Result<String, String>)>);

impl Background {
    /// Start `GET path` on another thread.
    pub fn start(port: u16, path: &str) -> Background {
        let path = path.to_string();
        Background(std::thread::spawn(move || {
            let body = wait_for(port, &path, HELD);
            (Instant::now(), body)
        }))
    }

    /// Wait for the response.
    pub fn finish(self) -> (Instant, Result<String, String>) {
        self.0
            .join()
            .unwrap_or_else(|_| (Instant::now(), Err("the request thread panicked".into())))
    }
}

/// A client that keeps requesting `/` until stopped and counts refused connections.
pub struct Probe {
    stop: Arc<AtomicBool>,
    refused: Arc<AtomicUsize>,
    thread: JoinHandle<()>,
}

impl Probe {
    /// Start probing `port`.
    pub fn start(port: u16) -> Probe {
        let stop = Arc::new(AtomicBool::new(false));
        let refused = Arc::new(AtomicUsize::new(0));
        let (s, r) = (stop.clone(), refused.clone());
        let thread = std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                if let Err(e) = request(port, "/", TIMEOUT) {
                    if e.kind() == std::io::ErrorKind::ConnectionRefused {
                        r.fetch_add(1, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        Probe {
            stop,
            refused,
            thread,
        }
    }

    /// Stop; the number of refused connections.
    pub fn stop(self) -> usize {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
        self.refused.load(Ordering::Relaxed)
    }
}

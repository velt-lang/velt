//! A `velt dev --control` and what it says.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

/// How long one line may take on a busy machine.
pub const GUARD: Duration = Duration::from_secs(120);

pub const ENDS: [&str; 6] = [
    "started",
    "swapped",
    "restarted",
    "needs_restart",
    "failed",
    "superseded",
];

type Text = Arc<(Mutex<String>, Condvar)>;

pub struct Control {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<Value>,
    said: Vec<Value>,
    err: Text,
    deaf: Arc<AtomicBool>,
    /// The process id of the program that started last.
    pub program: u32,
}

/// `velt dev --control` in `dir`.
pub fn command(dir: &Path, args: &[&str]) -> std::process::Command {
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    command.args(["dev", "--control"]).args(args);
    command.current_dir(dir);
    command
}

impl Control {
    pub fn start(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Control {
        let mut child = command(dir, args)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = std::sync::mpsc::channel();
        let deaf = Arc::new(AtomicBool::new(false));
        let (out, stop) = (BufReader::new(child.stdout.take().unwrap()), deaf.clone());
        std::thread::spawn(move || {
            for line in out.lines() {
                let line = line.unwrap();
                let event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
                if tx.send(event).is_err() || stop.load(Ordering::SeqCst) {
                    std::thread::sleep(GUARD);
                }
            }
        });
        let err = Text::default();
        let (from, to) = (BufReader::new(child.stderr.take().unwrap()), err.clone());
        std::thread::spawn(move || {
            for line in from.lines().map_while(Result::ok) {
                to.0.lock().unwrap().push_str(&(line + "\n"));
                to.1.notify_all();
            }
        });
        let mut control = Control {
            input: child.stdin.take(),
            child,
            lines,
            said: vec![],
            err,
            deaf,
            program: 0,
        };
        control.event("hello");
        control
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn say(&mut self, line: &str) {
        let input = self.input.as_mut().expect("open");
        writeln!(input, "{line}").unwrap();
    }

    /// What it says next, within `limit`.
    pub fn within(&mut self, limit: Duration) -> Option<Value> {
        match self.lines.recv_timeout(limit) {
            Ok(event) => {
                if let Some(pid) = event["pid"].as_u64().filter(|_| event["event"] != "exited") {
                    self.program = u32::try_from(pid).unwrap();
                }
                self.said.push(event.clone());
                Some(event)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => panic!("it is gone\n{}", self.err()),
        }
    }

    fn until(&mut self, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        loop {
            match self.within(GUARD) {
                Some(event) if is(&event) => return event,
                Some(_) => {}
                None => panic!("no {what}\n{:?}\n{}", self.said, self.err()),
            }
        }
    }

    /// The next event `name`.
    pub fn event(&mut self, name: &str) -> Value {
        self.until(name, |e| e["event"] == name)
    }

    pub fn any_end_of(&mut self, id: u32) -> Value {
        let is = |e: &Value| e["id"] == id && ENDS.contains(&e["event"].as_str().unwrap_or(""));
        self.until(&format!("end of {id}"), is)
    }

    /// The end of build `id`, which is `name`.
    pub fn end_of(&mut self, id: u32, name: &str) -> Value {
        let end = self.any_end_of(id);
        assert_eq!(end["event"], name, "{end}\n{}", self.err());
        end
    }

    /// All it said so far.
    pub fn said(&self) -> &[Value] {
        &self.said
    }

    pub fn err(&self) -> String {
        self.err.0.lock().unwrap().clone()
    }

    /// The first line of its standard error with `text` in it.
    pub fn wait_err(&self, text: &str) -> String {
        let find = |all: &str| all.lines().find(|l| l.contains(text)).map(String::from);
        let all = self.err.0.lock().unwrap();
        let (all, _) = (self.err.1)
            .wait_timeout_while(all, GUARD, |all| find(all).is_none())
            .unwrap();
        find(&all).unwrap_or_else(|| panic!("no `{text}` in:\n{all}"))
    }

    pub fn stop_reading(&self) {
        self.deaf.store(true, Ordering::SeqCst);
    }

    /// `stop`: it ends with code 0, and so does everything it started.
    pub fn stop(&mut self) {
        #[cfg(unix)]
        let started = crate::processes::started_by(self.id());
        #[cfg(windows)]
        let started = [self.program];
        self.say(r#"{"do":"stop"}"#);
        let code = self.child.wait().unwrap().code();
        while let Ok(event) = self.lines.recv_timeout(GUARD) {
            self.said.push(event);
        }
        assert_eq!(code, Some(0), "{}", self.err());
        assert!(gone(&started, Duration::from_secs(2)), "{}", self.err());
    }
}

impl Drop for Control {
    /// A test that failed: the end of its input ends it.
    fn drop(&mut self) {
        self.input = None;
        let _ = self.child.wait();
    }
}

/// Are the processes gone within `limit`?
pub fn gone(pids: &[u32], limit: Duration) -> bool {
    let at = Instant::now();
    while pids.iter().any(|&p| p != 0 && crate::processes::runs(p)) {
        if at.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

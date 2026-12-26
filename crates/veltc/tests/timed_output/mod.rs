//! A command's output within a time limit: at the limit the command and every process it started
//! are killed ([`ProcessTree`]), and what they printed so far is kept, so a run that hangs fails
//! with its output and the processes that still ran instead of stalling the test (the goldens'
//! `velt run`, the std tests' `velt test`).

use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::process_tree::ProcessTree;

/// `cmd`'s output, killing it and everything it started once it ran for `limit`, and whether the
/// limit killed it. Its stderr ends with a note then, with the processes that ran until then, and
/// when a pipe stayed open after the exit.
pub fn output_within(cmd: &mut Command, limit: Duration) -> (Output, bool) {
    let mut tree = ProcessTree::spawn(cmd.stdout(Stdio::piped()).stderr(Stdio::piped())).unwrap();
    // Drain the pipes on threads so a chatty program cannot block on a full pipe. A process the
    // program started may still hold them open after it exits: collect with a grace period.
    let out = Drain::start(Box::new(tree.child().stdout.take().unwrap()));
    let err = Drain::start(Box::new(tree.child().stderr.take().unwrap()));
    let start = Instant::now();
    let mut killed = None;
    let status = loop {
        if let Some(s) = tree.child().try_wait().unwrap() {
            break s;
        }
        // timing: a hang guard, not an order: a run that ends in time is the result.
        if start.elapsed() > limit {
            killed = Some(tree.running());
            tree.kill();
            break tree.child().wait().unwrap();
        }
        // timing: polls for the exit the hang guard above bounds.
        std::thread::sleep(Duration::from_millis(10));
    };
    let grace = Duration::from_secs(5);
    let (mut stderr, err_open) = err.finish(grace);
    let (stdout, out_open) = out.finish(grace);
    if let Some(running) = &killed {
        let mut note = format!("\n(killed after {} s)\n", limit.as_secs());
        for process in running {
            note += &format!("(still running then: {process})\n");
        }
        stderr.extend_from_slice(note.as_bytes());
    }
    // Said in the failure: what was read so far is not all the program printed, perhaps.
    for (open, name) in [(out_open, "stdout"), (err_open, "stderr")] {
        if open {
            let note = format!(
                "\n({name} still open {} s after the exit)\n",
                grace.as_secs()
            );
            stderr.extend_from_slice(note.as_bytes());
        }
    }
    let output = Output {
        status,
        stdout,
        stderr,
    };
    (output, killed.is_some())
}

/// A pipe read to its end on a thread of its own.
pub struct Drain {
    read: Arc<Mutex<Vec<u8>>>,
    ended: mpsc::Receiver<()>,
}

impl Drain {
    pub fn start(mut r: Box<dyn Read + Send>) -> Drain {
        let read = Arc::new(Mutex::new(vec![]));
        let (tx, ended) = mpsc::channel();
        let into = read.clone();
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            while let Ok(n @ 1..) = r.read(&mut chunk) {
                into.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
            let _ = tx.send(());
        });
        Drain { read, ended }
    }

    /// What was read once the pipe ended or `grace` passed, and whether it is still open then.
    pub fn finish(self, grace: Duration) -> (Vec<u8>, bool) {
        let open = self.ended.recv_timeout(grace).is_err();
        let read = self.read.lock().unwrap().clone();
        (read, open)
    }
}

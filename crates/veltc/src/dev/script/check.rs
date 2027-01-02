//! The check of the files a page shares with the program, beside the page: a `velt build --js` in a process
//! of its own, given up when the next change comes. It takes as long as a check of the program does,
//! and the page has the new text already.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone)]
pub(super) struct Check(Arc<Mutex<Running>>);

struct Running {
    entry: PathBuf,
    locked: bool,
    /// What it writes is not used.
    out: PathBuf,
    /// What it says. A file, as a pipe that nobody reads before the end would hold it up once full.
    said: PathBuf,
    child: Option<Child>,
}

impl Check {
    pub fn of(entry: &Path, locked: bool, dir: &Path) -> Check {
        Check(Arc::new(Mutex::new(Running {
            entry: entry.to_path_buf(),
            locked,
            out: dir.join("checked"),
            said: dir.join("checked.txt"),
            child: None,
        })))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives up the one that runs.
    pub fn stop(&self) {
        if let Some(mut child) = self.lock().child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn start(&self) {
        self.stop();
        let mut running = self.lock();
        let Ok(velt) = std::env::current_exe() else {
            return;
        };
        let mut command = Command::new(velt);
        command.args(["build", "--js"]).arg(&running.entry);
        command.arg("-o").arg(&running.out);
        if running.locked {
            command.arg("--locked");
        }
        let Ok(said) = File::create(&running.said) else {
            return;
        };
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let child = command.stderr(said).spawn();
        #[cfg(windows)]
        if let Ok(child) = &child {
            super::super::job::kill_with_supervisor(child);
        }
        running.child = child.ok();
    }

    /// What it says, once it has ended: `Some(None)` when all is well.
    pub fn found(&self) -> Option<Option<String>> {
        let mut running = self.lock();
        let status = running.child.as_mut()?.try_wait().ok()??;
        running.child = None;
        let said = std::fs::read(&running.said).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        // (One that was ended by somebody says nothing.)
        let failed = !status.success() && !said.trim().is_empty();
        Some(failed.then(|| said.trim_end().to_string()))
    }
}

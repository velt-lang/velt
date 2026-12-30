//! The `velt` command, which the compiler asks for what it doesn't do itself: installing packages
//! (`packages/vpm`), asking a registry, and downloading the pinned zig. The compiler makes no
//! network request of its own.
//!
//! The questions are the hidden command `velt for-compiler <what> …`
//! (`packages/velt-cli/src/compile/for_compiler.velt`). Its stdout is the answer, or with a
//! failed exit the error's message; its stderr (a download's note) goes to the user as it comes.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::tree::Tree;

/// The environment variable that names the `velt` to ask; `velt` sets it when it starts the
/// compiler.
pub const CLI_VAR: &str = "VELT_CLI";

/// The `velt`s being asked now, for [`end_asked`].
#[derive(Default)]
struct Asked {
    /// This process ends those it asks when it is told to end ([`will_end_asked`]).
    ends: bool,
    /// Nobody waits for an answer any more.
    ended: bool,
    running: Vec<Arc<Asks>>,
}

/// One of them, with what ends all it started.
struct Asks {
    child: Mutex<Child>,
    tree: Tree,
}

static ASKED: Mutex<Asked> = Mutex::new(Asked {
    ends: false,
    ended: false,
    running: vec![],
});

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether this process, told to end, calls [`end_asked`]: those it asks from here on are started so that it can.
/// Others end with this one by the terminal's Ctrl-C.
pub fn will_end_asked(ends: bool) {
    lock(&ASKED).ends = ends;
}

/// Ends every `velt` that was asked something since [`will_end_asked`] and still runs, with all it started, and
/// lets none be asked from here on: for a process that is about to exit.
pub fn end_asked() {
    let mut asked = lock(&ASKED);
    asked.ended = true;
    for one in asked.running.drain(..) {
        let mut child = lock(&one.child);
        // One that was waited for has no process id of its own any more.
        if matches!(child.try_wait(), Ok(None)) {
            one.tree.kill(&mut child);
        }
    }
}

/// A `velt` to ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    path: PathBuf,
}

impl Cli {
    /// `$VELT_CLI`, else the `velt` beside this `veltc`. `None` for a compiler on its own, as
    /// cargo builds it (there it is called `velt` itself): it builds packages whose dependencies
    /// are all directories.
    pub fn find() -> Option<Cli> {
        let named = std::env::var_os(CLI_VAR).filter(|v| !v.is_empty());
        Cli::from(named, &std::env::current_exe().ok()?)
    }

    /// [`Cli::find`] for a compiler at `exe` with `$VELT_CLI` set to `named`.
    fn from(named: Option<OsString>, exe: &Path) -> Option<Cli> {
        if let Some(path) = named {
            return Some(Cli { path: path.into() });
        }
        if exe.file_stem()? != "veltc" {
            return None;
        }
        let path = exe.with_file_name(format!("velt{}", std::env::consts::EXE_SUFFIX));
        path.is_file().then_some(Cli { path })
    }

    /// The `velt` to ask, or why `what` can't be done without one.
    pub fn needed(what: &str) -> Result<Cli, String> {
        Cli::find().ok_or_else(|| {
            format!("{what} needs the `velt` command, and this compiler has none beside it (run `velt`, or name one in ${CLI_VAR})")
        })
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The answer to `velt for-compiler <args>` in directory `dir` (this process's, if `None`),
    /// with `env` added to its environment.
    pub fn ask(
        &self,
        args: &[&OsStr],
        dir: Option<&Path>,
        env: &[(&str, &OsStr)],
    ) -> Result<String, String> {
        let mut command = Command::new(&self.path);
        command
            .arg("for-compiler")
            .args(args)
            // The arguments a program in this process has (`velt dev`), which `velt`, a Velt program too,
            // would read as its own.
            .env_remove("VELT_ARGV")
            .env_remove("VELT_SCRIPT")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stderr(Stdio::inherit());
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        let (status, out) = answer(&mut command)
            .map_err(|e| format!("cannot run `{}`: {e}", self.path.display()))?;
        let said = String::from_utf8_lossy(&out).trim_end().to_string();
        match status.success() {
            true => Ok(said),
            false if said.is_empty() => Err(format!("`{}` failed ({status})", self.path.display())),
            false => Err(said),
        }
    }
}

/// Runs `command`, which [`end_asked`] may end: how it ended, and what it printed.
fn answer(command: &mut Command) -> std::io::Result<(ExitStatus, Vec<u8>)> {
    command.stdout(Stdio::piped());
    let one = {
        let mut asked = lock(&ASKED);
        if asked.ended {
            return Err(std::io::Error::other("this process ends"));
        }
        if !asked.ends {
            drop(asked);
            // (`output` would take its errors too.)
            let out = command.spawn()?.wait_with_output()?;
            return Ok((out.status, out.stdout));
        }
        let (child, tree) = Tree::start(command)?;
        let child = Mutex::new(child);
        let one = Arc::new(Asks { child, tree });
        asked.running.push(one.clone());
        one
    };
    let said = lock(&one.child).stdout.take();
    let mut out = vec![];
    let read = said.map_or(Ok(0), |mut said| said.read_to_end(&mut out));
    let status = lock(&one.child).wait();
    lock(&ASKED).running.retain(|c| !Arc::ptr_eq(c, &one));
    read?;
    Ok((status?, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_veltc_has_a_velt_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = |name: &str| {
            tmp.path()
                .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
        };
        assert_eq!(Cli::from(None, &exe("veltc")), None, "nothing there");
        std::fs::write(exe("velt"), "").unwrap();
        let beside = Cli::from(None, &exe("veltc")).unwrap();
        assert_eq!(beside.path(), exe("velt"));
        // cargo's own binary is called `velt`: it must not ask itself.
        assert_eq!(Cli::from(None, &exe("velt")), None);
        let named = Cli::from(Some("/elsewhere/velt".into()), &exe("velt")).unwrap();
        assert_eq!(named.path(), Path::new("/elsewhere/velt"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_answer_is_the_error() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("velt");
        let script = "#!/bin/sh\ncase \"$2\" in\n  ok) echo \"$1 $3 $ASKED\";;\n  no) echo 'no such package'; exit 1;;\n  *) exit 3;;\nesac\n";
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cli = Cli { path };
        let ask = |args: &[&str]| {
            let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            cli.ask(&args, None, &[("ASKED", OsStr::new("env"))])
        };
        assert_eq!(ask(&["ok", "x"]).unwrap(), "for-compiler x env");
        assert_eq!(ask(&["no"]).unwrap_err(), "no such package");
        assert!(ask(&["crash"]).unwrap_err().contains("failed"));
    }
}

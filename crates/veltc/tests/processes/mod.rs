//! Which processes run, by their recorded ids.

#[cfg(unix)]
pub use unix::{runs, started_by};
#[cfg(windows)]
pub use windows::runs;

#[cfg(unix)]
mod unix {
    /// Every process with its parent and its state, as `ps` lists them.
    fn all() -> Vec<(u32, u32, String)> {
        let out = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,stat="])
            .output()
            .expect("ps");
        let text = String::from_utf8_lossy(&out.stdout);
        let line = |l: &str| {
            let mut words = l.split_whitespace();
            let mut number = || words.next()?.parse().ok();
            let (pid, parent) = (number()?, number()?);
            Some((pid, parent, words.next()?.to_string()))
        };
        text.lines().filter_map(line).collect()
    }

    /// Does process `pid` run? (One that ended is listed until its parent asked for its end.)
    pub fn runs(pid: u32) -> bool {
        all()
            .iter()
            .any(|(p, _, state)| *p == pid && !state.starts_with('Z'))
    }

    /// The processes `pid` started that run.
    pub fn started_by(pid: u32) -> Vec<u32> {
        let of = |(p, parent, _): &(u32, u32, String)| (*parent == pid).then_some(*p);
        all().iter().filter_map(of).filter(|p| runs(*p)).collect()
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    pub fn runs(pid: u32) -> bool {
        // SAFETY: a handle of this process's own, closed below.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if process.is_null() {
                return false;
            }
            let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
            CloseHandle(process);
            running
        }
    }
}

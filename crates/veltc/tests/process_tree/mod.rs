//! A child process together with every process it starts, so a test can kill all of them.
//!
//! `velt run` starts the compiled program as a child of its own; killing only `velt run` when a
//! golden times out left the program running (and holding its build directory and a core) for as
//! long as it liked. On Windows the child goes into a job object that is killed on timeout and
//! closed with kill-on-close when the test is done with it; on Unix it leads a process group of
//! its own, which is signalled as a whole.

use std::io;
use std::process::{Child, Command};

/// A spawned child and its descendants (see the module docs).
pub struct ProcessTree {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl ProcessTree {
    /// Spawn `cmd` as the root of a tree. The child joins the job right after it starts, before
    /// `velt run` can have compiled a program to start.
    pub fn spawn(cmd: &mut Command) -> io::Result<ProcessTree> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(cmd, 0);
        let child = cmd.spawn()?;
        #[cfg(windows)]
        let job = windows::job_for(&child);
        Ok(ProcessTree {
            child,
            #[cfg(windows)]
            job,
        })
    }

    /// The root process.
    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// The tree's processes that still run, one line each: which program, and how much processor
    /// time it has had, which tells one that waits from one that works. For the message of a run
    /// that hangs; best effort, with the reason in it when they can't be listed.
    // Not every test that kills a tree lists it (process_argv.rs).
    #[allow(dead_code)]
    pub fn running(&self) -> Vec<String> {
        #[cfg(windows)]
        return match &self.job {
            Some(job) => windows::running(job),
            None => vec!["(not known: no job object holds them)".into()],
        };
        #[cfg(unix)]
        unix_running(self.child.id())
    }

    /// Kill the root and everything it started (best effort: they may have exited already).
    pub fn kill(&mut self) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            windows::terminate(job);
        }
        #[cfg(unix)]
        // SAFETY: signalling the process group the child leads (its pid is the group id).
        unsafe {
            libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL);
        }
        let _ = self.child.kill();
    }
}

/// The processes of group `group`, as `ps` (Linux and macOS) has them.
#[cfg(unix)]
fn unix_running(group: u32) -> Vec<String> {
    let listed = Command::new("ps")
        .args(["-A", "-o", "pgid=,pid=,ppid=,stat=,etime=,time=,args="])
        .output();
    let out = match listed {
        Ok(out) if out.status.success() => out.stdout,
        Ok(out) => return vec![format!("(not known: `ps` failed: {})", out.status)],
        Err(e) => return vec![format!("(not known: cannot run `ps`: {e})")],
    };
    let line = |l: &str| {
        let mut words = l.split_whitespace();
        if words.next()?.parse::<u32>().ok()? != group {
            return None;
        }
        let [pid, parent, state, age, cpu] = std::array::from_fn(|_| words.next().unwrap_or("?"));
        let args = words.collect::<Vec<_>>().join(" ");
        Some(format!(
            "{pid} (started by {parent}, state {state}, for {age}, processor time {cpu}): {args}"
        ))
    };
    (String::from_utf8_lossy(&out).lines())
        .filter_map(line)
        .collect()
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicProcessIdList,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// The most processes listed: a build has a compiler per core at once.
    const MOST: usize = 256;

    /// [`JOBOBJECT_BASIC_PROCESS_ID_LIST`] with room for [`MOST`].
    #[repr(C)]
    struct Ids {
        list: JOBOBJECT_BASIC_PROCESS_ID_LIST,
        more: [usize; MOST - 1],
    }

    /// The processes of `job` (`ProcessTree::running`).
    pub fn running(job: &OwnedHandle) -> Vec<String> {
        // SAFETY: integers, for which zero is a value.
        let mut ids: Ids = unsafe { std::mem::zeroed() };
        // SAFETY: a valid job handle, and the structure this information class fills in, with the
        // size it has room for.
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                (&mut ids as *mut Ids).cast(),
                std::mem::size_of::<Ids>() as u32,
                std::ptr::null_mut(),
            )
        };
        // With more than there is room for it fails, and has filled in as many as fit.
        let n = (ids.list.NumberOfProcessIdsInList as usize).min(MOST);
        if ok == 0 && n == 0 {
            return vec![format!("(not known: {})", std::io::Error::last_os_error())];
        }
        let all = ids.list.ProcessIdList.iter().chain(&ids.more);
        all.take(n).map(|&id| described(id as u32)).collect()
    }

    /// Process `id`: its program's file and its processor time so far.
    fn described(id: u32) -> String {
        // SAFETY: asks for a handle that can only be queried; the result is checked.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        if raw.is_null() {
            return format!("{id} (ended, or not ours to look at)");
        }
        // SAFETY: an open handle nothing else owns.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut name = [0u16; 1024];
        let mut len = name.len() as u32;
        // SAFETY: a valid handle, and a buffer of the length given.
        let named = unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, name.as_mut_ptr(), &mut len)
        };
        let name = match named {
            0 => "(name not known)".to_string(),
            _ => String::from_utf16_lossy(&name[..len as usize]),
        };
        let mut times = [FILETIME::default(); 4];
        let [created, ended, kernel, user] = &mut times;
        // SAFETY: a valid handle and four times to fill in.
        let timed =
            unsafe { GetProcessTimes(process.as_raw_handle(), created, ended, kernel, user) };
        // In units of 100 ns.
        let ms = |t: &FILETIME| {
            ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) / 10_000
        };
        match timed {
            0 => format!("{id}: {name}"),
            _ => format!(
                "{id} (processor time {} ms): {name}",
                ms(&times[2]) + ms(&times[3])
            ),
        }
    }

    /// A kill-on-close job holding `child` (None if that fails: then only the child is killed).
    pub fn job_for(child: &Child) -> Option<OwnedHandle> {
        // SAFETY: an anonymous job with default security; the handle is owned by the result.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: see above.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the structure this information class expects, with its size; the
        // child's handle is valid (it is not reaped yet).
        let ok = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) != 0
                && AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) != 0
        };
        ok.then_some(job)
    }

    pub fn terminate(job: &OwnedHandle) {
        // SAFETY: a valid job handle.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
    }
}

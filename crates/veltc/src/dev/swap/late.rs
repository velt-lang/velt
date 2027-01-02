//! The program's machine code session while code of the running version is still made behind the program
//! (velt_codegen_cl `dev/late.rs`): on a thread of its own, beside the check of that version.

use std::thread::JoinHandle;

use velt_codegen_cl::{DevSession, Whole};
use velt_vir::vir::Program;

use crate::dev::kept_start::LATE_ENV;

/// The session, once whatever is made of the running version is made.
pub(super) trait Ready {
    fn ready(&mut self) -> &mut DevSession;

    /// The version the process started with, by content, where its code was made behind the program; once.
    fn whole(&mut self) -> Option<Whole> {
        None
    }
}

impl Ready for DevSession {
    fn ready(&mut self) -> &mut DevSession {
        self
    }
}

/// What the thread gives back: the session, and the program it made the code of, by content.
type Made = (DevSession, Whole);

pub(super) struct Late {
    /// `None` while the thread has it.
    session: Option<DevSession>,
    making: Option<JoinHandle<Made>>,
    whole: Option<Whole>,
}

impl Late {
    /// Makes the rest of the code of `program`, the version `session` runs, if there is any.
    pub fn of(session: DevSession, program: Option<Program>, verbose: bool) -> Late {
        let mut late = Late {
            session: None,
            making: None,
            whole: None,
        };
        let Some(program) = program else {
            late.session = Some(session);
            return late;
        };
        let make = move || made(session, &program, verbose);
        let spawned = (std::thread::Builder::new().name("velt-dev-code".into())).spawn(make);
        // The program can't go on without its code, and the session went with the thread.
        late.making =
            Some(spawned.unwrap_or_else(|e| ends(&format!("cannot start a thread: {e}"))));
        late
    }
}

impl Ready for Late {
    fn ready(&mut self) -> &mut DevSession {
        if let Some(making) = self.making.take() {
            let (session, whole) = making
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (self.session, self.whole) = (Some(session), Some(whole));
        }
        self.session
            .as_mut()
            .expect("ICE: a session is there or being used")
    }

    fn whole(&mut self) -> Option<Whole> {
        self.ready();
        self.whole.take()
    }
}

/// Makes what is left of the code of `program`, and compares nothing: the running program waits for it.
pub(in crate::dev) fn made(mut session: DevSession, program: &Program, verbose: bool) -> Made {
    let start = std::time::Instant::now();
    // Nobody hears a panic of this thread as long as nothing is saved, and callers wait for what it makes.
    let made = velt_common::ice::caught(|| match std::env::var(LATE_ENV).as_deref() {
        Ok("fails") => Err(format!("asked for by {LATE_ENV}")),
        Ok("panics") => panic!("ICE: asked for by {LATE_ENV}"),
        _ => session.make_rest(program),
    });
    match made.unwrap_or_else(|_| Err("the compiler had an internal error".into())) {
        Ok(rest) if verbose => crate::style::line(format_args!(
            "velt dev: made the code of {} functions behind the program in {} ms; {} calls waited for theirs, {} ms at most",
            rest.functions,
            start.elapsed().as_millis(),
            rest.waits,
            rest.longest.as_millis()
        )),
        Ok(_) => {}
        Err(e) => ends(&e),
    }
    (session, Whole::of(program))
}

/// A function the program calls has no code and gets none: it can't go on. The process ends at once, without the
/// functions an exit runs: one may be the program's and wait for its code, which nobody makes.
fn ends(why: &str) -> ! {
    crate::style::error(&format!("code generation failed: {why}"));
    crate::style::flush();
    #[cfg(unix)]
    // SAFETY: a plain system call; nothing of the process runs after it.
    unsafe {
        libc::_exit(101)
    }
    #[cfg(windows)]
    // SAFETY: plain system calls on this process, which end it.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), 101);
        unreachable!("ICE: the process was ended")
    }
}

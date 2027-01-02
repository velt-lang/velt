//! The reload requests of the supervisor, and what is done while none comes.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::Instant;

use crate::dev::handover::reload::wait_reload;
use crate::dev::handover::Stream;

use super::late::Late;
use super::{behind, Carried, Report};

/// The reload requests on the channel, read on a thread of their own: so what is made between saves
/// sees that one came, and gives way.
pub(super) struct Requests {
    pub channel: Arc<Stream>,
    /// One was read, and not taken yet.
    pub waiting: velt_sema::Waiting,
    /// Whether a save stops the check of the version this process was handed ([`behind::saved`]).
    pub judge: behind::Judge,
    /// Asks for the next to be read. Only once the last is answered: on Windows a read of the channel
    /// under way holds up a write of it.
    next: mpsc::Sender<()>,
    /// Each with when it came.
    read: mpsc::Receiver<(Vec<PathBuf>, Instant)>,
}

impl Requests {
    pub fn of(channel: Arc<Stream>) -> Requests {
        let (next, asked) = mpsc::channel::<()>();
        let (give, read) = mpsc::channel();
        let waiting = velt_sema::Waiting::default();
        let judge = behind::Judge::default();
        let (from, seen, was) = (channel.clone(), waiting.clone(), judge.clone());
        // Without the thread `wait` gives none, and the supervisor restarts instead.
        let _ = std::thread::Builder::new()
            .name("velt-dev-requests".into())
            .spawn(move || {
                while asked.recv().is_ok() {
                    let Ok(changed) = wait_reload(&from) else {
                        return;
                    };
                    let came = Instant::now();
                    seen.store(true, Ordering::Relaxed);
                    behind::saved(&was, &changed);
                    if give.send((changed, came)).is_err() {
                        return;
                    }
                }
            });
        Requests {
            channel,
            waiting,
            judge,
            next,
            read,
        }
    }

    /// The last request is answered: the next may be read.
    pub fn next(&self) {
        let _ = self.next.send(());
    }

    /// The next request; `None` once the supervisor has gone away. Meanwhile it is looked whether function
    /// values go on with old code, as often as that asks for, and when none comes for a while the version
    /// that runs is written for the next start. `-v` says how long one waited for what is made between saves.
    pub fn wait(
        &self,
        carried: &mut Carried,
        session: &mut Late,
        flags: Report,
    ) -> Option<Vec<PathBuf>> {
        let mut since = Instant::now();
        let request = loop {
            let look = carried.look(session, flags);
            let keep = (carried.keeper.due()).map(|due| due.saturating_sub(since.elapsed()));
            let Some(next) = look.into_iter().chain(keep).min() else {
                break self.read.recv().ok();
            };
            match self.read.recv_timeout(next) {
                Ok(request) => break Some(request),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let due = carried.keeper.due();
            if due.is_some_and(|due| since.elapsed() >= due) {
                carried.keep(flags);
                since = Instant::now();
            }
        };
        self.waiting.store(false, Ordering::Relaxed);
        let (changed, came) = request?;
        let waited = came.elapsed().as_millis();
        if flags.verbose && waited > 0 {
            crate::style::line(format_args!("velt dev: the save waited {waited} ms"));
        }
        Some(changed)
    }
}

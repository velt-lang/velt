//! A restart made ready beside the program that runs, after a swap that left function values with their
//! old code which stay in use (`swap/stale.rs`): the next process builds the version that runs, or is
//! handed it, and takes over once it is ready. It is given up when the last of those values ends before,
//! and when a save comes, whose version it isn't.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::child::Running;
use super::handed;
use super::listeners::Built;
use super::supervisor::Supervisor;

/// For tests: a file that has to be there before a process builds its version. Without it the restart stays in
/// the making, for as long as the test needs.
const BUILD_AFTER_ENV: &str = "VELT_DEV_BUILD_AFTER";

/// Waits for the test's file, if there is one to wait for; not for ever, as the test may have ended.
pub(super) fn wait_for_test() {
    let Some(file) = std::env::var_os(BUILD_AFTER_ENV) else {
        return;
    };
    let since = Instant::now();
    while !Path::new(&file).exists() && since.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The process that is made ready.
pub(super) struct Behind {
    host: Running,
    reason: String,
    since: Instant,
}

impl Supervisor {
    /// Function values keep their old code, for `reason`: the next process starts, with the version that runs
    /// if there is a `program` to hand it.
    pub(super) fn restart_behind(&mut self, reason: String, program: Option<Vec<u8>>) {
        self.give_up_behind();
        self.handed = program.map(handed::kept);
        match self.start_host(false) {
            Ok(host) => {
                self.behind = Some(Behind {
                    host,
                    reason,
                    since: Instant::now(),
                });
            }
            Err(why) => crate::style::error(&why),
        }
    }

    /// The last of the old function values has ended.
    pub(super) fn none_left(&mut self) {
        if self.behind.is_some() {
            self.give_up_behind();
            crate::style::line(format_args!(
                "velt dev: no function made before is in use any more: no restart"
            ));
        }
    }

    /// Ends the process that is made ready, if there is one.
    pub(super) fn give_up_behind(&mut self) {
        if let Some(behind) = self.behind.take() {
            behind.host.kill(&self.dev_socket);
        }
    }

    /// A process reports its `built` version while no save is worked on: the one made ready takes the running
    /// one's place. Any other was given up.
    pub(super) fn behind_built(&mut self, built: Built) {
        let ours = |b: &mut Behind| built.pid.is_none_or(|pid| pid == b.host.id());
        let Some(behind) = self.behind.take_if(ours) else {
            return;
        };
        if !built.ok {
            // It said why, and ends by itself.
            return;
        }
        self.stop_running();
        // One that can't receive `go` has ended, which is seen next.
        let _ = crate::dev::handover::reply_go(&built.stream);
        self.running = Some(behind.host);
        self.started = Some(Instant::now());
        self.channel = Some(Arc::new(built.stream));
        crate::style::line(format_args!(
            "velt dev: restarted ({}) in {} ms",
            behind.reason,
            behind.since.elapsed().as_millis()
        ));
    }

    /// Has the process that is made ready ended before it was? Then the running program goes on.
    pub(super) fn look_after_behind(&mut self) {
        let ended = |b: &mut Behind| b.host.exited().is_some();
        if self.behind.take_if(ended).is_some() {
            crate::style::line(format_args!(
                "velt dev: the new version ended before it was ready: the program runs on"
            ));
        }
    }
}

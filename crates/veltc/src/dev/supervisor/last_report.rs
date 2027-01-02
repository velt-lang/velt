//! The report of a process that builds, which may end as soon as it has sent it.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::dev::watch::POLL;

/// How long a report may take to arrive after the process that sent it has ended.
pub(super) const LAST_REPORT: Duration = Duration::from_secs(1);

/// The next report, waited for a moment; else how the process that is to send one, which `exited` says, ended.
/// One whose build failed ends as soon as it has said so, so its report may come after the wait and before
/// its end is seen: without the files it names, a save of the one that was missing would be seen by nobody.
/// `last`: how long the report is waited for then.
pub(super) fn heard<T>(
    reports: &Receiver<T>,
    last: Duration,
    exited: impl FnOnce() -> Option<i32>,
) -> Result<T, Option<i32>> {
    if let Ok(report) = reports.recv_timeout(POLL) {
        return Ok(report);
    }
    let Some(code) = exited() else {
        return Err(None);
    };
    reports.recv_timeout(last).map_err(|_| Some(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report of a process that ends at once is heard, whenever it comes: before its end is seen, or after.
    #[test]
    fn a_report_that_comes_with_the_end_is_heard() {
        let (tell, reports) = std::sync::mpsc::channel();
        // While it is asked whether the process ended, as the wait for the report is over.
        let ends = || {
            tell.send("the files it read").unwrap();
            Some(1)
        };
        assert_eq!(heard(&reports, LAST_REPORT, ends), Ok("the files it read"));
        // The thread that reads the channel has yet to take it.
        let late = tell.clone();
        let ends = move || {
            std::thread::spawn(move || late.send("later").unwrap());
            Some(1)
        };
        assert_eq!(heard(&reports, LAST_REPORT, ends), Ok("later"));
        assert_eq!(heard(&reports, LAST_REPORT, || None), Err(None));
        // One that is not waited for is taken where it is there.
        let ends = || {
            tell.send("there").unwrap();
            Some(1)
        };
        assert_eq!(heard(&reports, Duration::ZERO, ends), Ok("there"));
        assert_eq!(heard(&reports, LAST_REPORT, || Some(3)), Err(Some(3)));
    }
}

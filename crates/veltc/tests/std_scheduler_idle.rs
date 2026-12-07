//! What an idle worker of the executor in Velt does with other workers about (#4521): its spin's
//! budget grows only when a spin or a short park ended with a task from another thread (not at a
//! wake that brought nothing, nor at its own sockets), and it leaves worker 0 asleep while another
//! worker is awake or a wait is linked (white-box: std_unix/lang/hooks/sched_idle.test.velt). The
//! waiter for Node's timers is tested in std_scheduler_timer_waiter.rs. Unix only, as its
//! white-box tests are (std_unix/).
#![cfg(unix)]

use std::path::Path;

mod no_window;
mod runtime_support;
mod std_unix;
mod test_dir;

#[test]
fn sched_idle_white_box_tests_pass() {
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    std_unix::velt_test_in_std_copy(
        "lang/hooks/sched_idle.test.velt",
        include_str!("std_unix/lang/hooks/sched_idle.test.velt"),
    );
}

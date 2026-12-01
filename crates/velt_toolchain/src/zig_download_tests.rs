use std::net::TcpListener;
use std::time::Duration;

use super::*;

/// A SHA-256 no test body has.
const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("velt-zig-dl-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A failure is remembered for [`RETRY_AFTER`] seconds, not from the future, and taken back.
#[test]
fn a_failure_is_remembered_for_a_while() {
    let dir = temp("stamp");
    assert_eq!(failed(&dir, 1000), None);
    remember(&dir, 1000, "cannot download x: timed out\nsecond line");
    assert_eq!(
        failed(&dir, 1000),
        Some(("cannot download x: timed out".into(), 0))
    );
    assert_eq!(
        failed(&dir, 1000 + RETRY_AFTER - 1).map(|f| f.1),
        Some(RETRY_AFTER - 1)
    );
    assert_eq!(failed(&dir, 1000 + RETRY_AFTER), None);
    assert_eq!(failed(&dir, 999), None, "a clock set back");
    let said = forget(&dir, 1000 + 180).unwrap();
    assert_eq!(said, "cannot download x: timed out 3 min ago");
    assert_eq!(failed(&dir, 1000), None);
    assert_eq!(forget(&dir, 1000), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether `listener` has a connection waiting, taking it.
fn connected(listener: &TcpListener) -> bool {
    listener.set_nonblocking(true).unwrap();
    let got = listener.accept().is_ok();
    listener.set_nonblocking(false).unwrap();
    got
}

/// A server that accepts and never answers: the fetch gives up by the limit for silence, the
/// failure is remembered, and the next fetch within the time doesn't connect at all; one after it
/// tries again. Connections are counted from the listener's backlog, so nothing waits on timing.
#[test]
fn a_silent_server_costs_one_build_its_limit() {
    let dir = temp("silent");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/zig.tar.xz", listener.local_addr().unwrap());
    let limits = velt_http::Limits {
        connect: Duration::from_secs(5),
        idle: Duration::from_millis(200),
        total: Duration::from_secs(600),
        max_body: 1 << 20,
    };
    let err = crate::zig::fetch(&dir, &url, SHA, limits, 1000).unwrap_err();
    assert!(connected(&listener), "the first fetch connects");
    assert!(err.contains(&url), "{err}");
    assert!(failed(&dir, 1000).is_some(), "remembered");
    let err = crate::zig::fetch(&dir, &url, SHA, limits, 1000 + 60).unwrap_err();
    assert!(!connected(&listener), "the second fetch didn't connect");
    assert!(err.contains("could not be downloaded 60 s ago"), "{err}");
    assert!(
        err.contains("velt doctor") && err.contains("VELT_ZIG"),
        "{err}"
    );
    crate::zig::fetch(&dir, &url, SHA, limits, 1000 + RETRY_AFTER).unwrap_err();
    assert!(connected(&listener), "tried again after the time");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A body that isn't the archive (a captive portal's page answered with 200) is a failure too:
/// remembered, so the next fetch doesn't download it again.
#[test]
fn a_body_that_is_not_the_archive_is_remembered() {
    use std::io::{Read, Write};
    let dir = temp("portal");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/zig.tar.xz", listener.local_addr().unwrap());
    let server = listener.try_clone().unwrap();
    // Answers the first connection only; later ones wait in the backlog, where they are counted.
    let portal = std::thread::spawn(move || {
        let (mut c, _) = server.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = c.read(&mut request);
        let page = "<html>sign in</html>";
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        );
        c.write_all(reply.as_bytes()).unwrap();
    });
    let limits = super::limits(1 << 20);
    let err = crate::zig::fetch(&dir, &url, SHA, limits, 1000).unwrap_err();
    portal.join().unwrap();
    assert!(err.contains("SHA-256") || err.contains("checksum"), "{err}");
    assert!(failed(&dir, 1000).is_some(), "remembered");
    let err = crate::zig::fetch(&dir, &url, SHA, limits, 1000 + 60).unwrap_err();
    assert!(!connected(&listener), "downloaded again");
    assert!(err.contains("could not be downloaded"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The archive's limits are short for connecting and silence, and whole for a download.
#[test]
fn the_archive_waits_little_for_a_silent_server() {
    let l = limits(123);
    assert!(l.connect <= Duration::from_secs(5) && l.idle <= Duration::from_secs(10));
    assert_eq!(l.total, velt_http::Limits::DEFAULT.total);
    assert_eq!(l.max_body, 123);
}

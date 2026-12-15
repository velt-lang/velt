//! An X server without a screen (`Xvfb`) for the tests of programs that open windows
//! (packages/gui and the apps using it): Linux only, and Xvfb must be installed (GitHub's Ubuntu
//! runners have it).

use std::io::Read;

/// An X server without a screen, for the windows of one test run: killed when dropped.
pub struct Xvfb {
    child: std::process::Child,
    pub display: String,
}

impl Xvfb {
    /// Starts one on a display number it picks itself, which it reports once it accepts
    /// connections (`-displayfd 1`: on its stdout). `-noreset`: by default an X server resets
    /// when its last client leaves, and a program connecting meanwhile fails to open the display
    /// (each `App.run` connects and leaves). None when Xvfb isn't installed, outside CI (`CI`
    /// set): the caller says so and skips; in CI that fails.
    pub fn start() -> Option<Xvfb> {
        let spawned = std::process::Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1024x768x24",
                "-nolisten",
                "tcp",
                "-noreset",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) if std::env::var_os("CI").is_none() => {
                eprintln!("skipped: tests that open windows need Xvfb (apt install xvfb): {e}");
                return None;
            }
            Err(e) => panic!("tests that open windows need Xvfb (apt install xvfb): {e}"),
        };
        let mut out = child.stdout.take().expect("Xvfb's stdout");
        let mut number = String::new();
        let mut byte = [0u8; 1];
        while out.read(&mut byte).is_ok_and(|n| n == 1) && byte[0] != b'\n' {
            number.push(byte[0] as char);
        }
        if number.trim().is_empty() {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Xvfb ended without reporting its display");
        }
        Some(Xvfb {
            child,
            display: format!(":{}", number.trim()),
        })
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

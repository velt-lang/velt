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
    /// connections (`-displayfd 1`: on its stdout).
    pub fn start() -> Xvfb {
        let mut child = std::process::Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1024x768x24",
                "-nolisten",
                "tcp",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap_or_else(|e| {
                panic!("tests that open windows need Xvfb (apt install xvfb): cannot start it: {e}")
            });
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
        Xvfb {
            child,
            display: format!(":{}", number.trim()),
        }
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

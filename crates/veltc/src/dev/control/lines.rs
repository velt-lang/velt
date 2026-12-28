//! Text written by a thread of its own, so that who doesn't read it holds nobody up.

use std::io::{self, Write};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;

enum Piece {
    Text(String),
    /// Says so once everything before it is written.
    Written(Sender<()>),
}

/// Writes `text` to an output that may be a pipe that doesn't block: one that is full is tried again.
/// (It isn't made to block: others may write to it too, the starter among them.)
fn write_all(out: &mut impl Write, mut text: &[u8]) -> io::Result<()> {
    while !text.is_empty() {
        match out.write(text) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => text = &text[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// An output with a writer thread. One that is gone or full loses what is written to it.
pub struct Lines(Mutex<Sender<Piece>>);

impl Lines {
    pub fn to(mut out: impl Write + Send + 'static) -> Result<Lines, String> {
        let (tx, rx): (_, Receiver<Piece>) = std::sync::mpsc::channel();
        let write = move || {
            let mut open = true;
            for piece in rx {
                match piece {
                    Piece::Text(text) if open => {
                        open = write_all(&mut out, text.as_bytes()).is_ok();
                    }
                    Piece::Text(_) => {}
                    Piece::Written(done) => drop(done.send(())),
                }
            }
        };
        (std::thread::Builder::new().name("velt-dev-lines".into()))
            .spawn(write)
            .map_err(|e| format!("cannot start a thread: {e}"))?;
        Ok(Lines(Mutex::new(tx)))
    }

    pub fn send(&self, text: String) {
        if let Ok(tx) = self.0.lock() {
            let _ = tx.send(Piece::Text(text));
        }
    }

    /// Waits until everything sent is written, at most `limit`.
    pub fn flush(&self, limit: Duration) {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Ok(to) = self.0.lock() {
            let _ = to.send(Piece::Written(tx));
        }
        let _ = rx.recv_timeout(limit);
    }
}

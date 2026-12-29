//! A reload that the running host is asked for. The host checks, lowers and compiles before it answers, seconds
//! in a large program, so the answer is waited for on a thread of its own: the supervisor may be told to end
//! meanwhile, and does so at once.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;

use super::ahead::Word;
use super::handover::reload::{request_reload, Reloaded};
use super::handover::Stream;
use super::interrupt;
use super::watch::POLL;

/// What the host said to a reload.
pub(super) struct Answer {
    pub reply: io::Result<Reloaded>,
    /// The version to restart into, if the answer has one.
    pub program: Option<Vec<u8>>,
}

impl From<io::Error> for Answer {
    fn from(e: io::Error) -> Answer {
        Answer {
            reply: Err(e),
            program: None,
        }
    }
}

enum Heard {
    Ahead(Word),
    Answer(Answer),
}

/// Asks the host on `stream` for a reload with `changed` (`request_reload`), and gives `ahead` its word on a
/// version built ahead. `Err` with the exit code when the supervisor is told to end before the answer.
pub(super) fn ask(
    stream: &Arc<Stream>,
    changed: Vec<PathBuf>,
    mut ahead: impl FnMut(Word),
) -> Result<Answer, i32> {
    let (tell, heard) = channel();
    let stream = stream.clone();
    let wait = move || {
        let mut program = None;
        let ahead = |word| {
            let _ = tell.send(Heard::Ahead(word));
        };
        let reply = request_reload(&stream, &changed, ahead, &mut program);
        let _ = tell.send(Heard::Answer(Answer { reply, program }));
    };
    if let Err(e) = std::thread::Builder::new().spawn(wait) {
        return Ok(e.into());
    }
    loop {
        if let Some(code) = interrupt::interrupted() {
            return Err(code);
        }
        match heard.recv_timeout(POLL) {
            Ok(Heard::Ahead(word)) => ahead(word),
            Ok(Heard::Answer(answer)) => return Ok(answer),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(io::Error::from(io::ErrorKind::UnexpectedEof).into())
            }
        }
    }
}

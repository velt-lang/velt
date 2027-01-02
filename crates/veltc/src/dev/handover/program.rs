//! A built version on the dev channel (`dev/handed.rs`), in both its ways: from the running process with its
//! answer to a reload, and from the supervisor to the process that asks for it. A line `program <bytes>`,
//! then the bytes; 0: there is none.

use std::ffi::OsStr;
use std::io::{self, Read, Write};

use super::{connect, read_line_unbuffered, Stream};

/// More than any program's: a line that says so is no such line.
const MAX: u64 = 1 << 32;

/// Writes `program`, or that there is none.
pub fn send(mut stream: impl Write, program: Option<&[u8]>) -> io::Result<()> {
    let bytes = program.unwrap_or_default();
    stream.write_all(format!("program {}\n", bytes.len()).as_bytes())?;
    stream.write_all(bytes)
}

/// The length a `line` says is to follow.
pub fn length(line: &str) -> io::Result<u64> {
    (line.strip_prefix("program "))
        .and_then(|n| n.parse().ok())
        .filter(|n| *n <= MAX)
        .ok_or_else(|| io::Error::other(format!("unexpected line `{line}`")))
}

/// The `n` bytes after such a line.
pub fn receive(stream: impl Read, n: u64) -> io::Result<Option<Vec<u8>>> {
    if n == 0 {
        return Ok(None);
    }
    // (As they come: nobody answers for the length.)
    let mut bytes = vec![];
    stream.take(n).read_to_end(&mut bytes)?;
    match bytes.len() as u64 == n {
        true => Ok(Some(bytes)),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

/// Host side: asks the supervisor at `socket` for the version it has for this process.
pub fn ask(socket: &OsStr) -> io::Result<Vec<u8>> {
    let stream: Stream = connect(socket)?;
    (&stream).write_all(b"program\n")?;
    let n = length(&read_line_unbuffered(&stream)?)?;
    receive(&stream, n)?.ok_or_else(|| io::Error::other("there is none"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::dev::listeners::Handover;

    /// The supervisor gives a version to the process it is for, once, and to no other: anything the
    /// program starts knows the channel's name.
    #[test]
    fn a_version_is_given_only_to_the_process_it_is_for() {
        let dev = Handover::start(None, |_| {}).unwrap();
        // More than a connection holds at once.
        let program: Arc<Vec<u8>> = Arc::new((0..3_000_000u32).map(|n| n as u8).collect());
        let ask = || ask(dev.name()).map_err(|e| e.to_string());
        let none = Err("there is none".to_string());
        assert_eq!(ask(), none);
        let other = std::process::id() + 1;
        dev.offer(program.clone(), || Ok(((), other))).unwrap();
        assert_eq!(ask(), none);
        dev.offer(program.clone(), || Ok(((), std::process::id())))
            .unwrap();
        assert!(ask() == Ok(program.to_vec()));
        assert_eq!(ask(), none);
        // A process that doesn't start is offered nothing.
        let failed = dev.offer(program, || Err::<((), u32), _>("no".into()));
        assert_eq!(failed, Err("no".into()));
        assert_eq!(ask(), none);
    }

    #[test]
    fn a_program_that_ends_early_is_none() {
        let mut sent = vec![];
        send(&mut sent, Some(b"a\nb")).unwrap();
        assert_eq!(sent, b"program 3\na\nb");
        assert_eq!(receive(&b"a\nb"[..], 3).unwrap(), Some(b"a\nb".to_vec()));
        assert!(receive(&b"a\n"[..], 3).is_err());
        assert_eq!(receive(&b""[..], 0).unwrap(), None);
        for line in [
            "program",
            "program x",
            "program -1",
            "program 99999999999",
            "swapped 1",
        ] {
            assert!(length(line).is_err(), "{line}");
        }
    }
}

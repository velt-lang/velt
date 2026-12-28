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

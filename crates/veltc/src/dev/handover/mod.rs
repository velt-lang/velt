//! The `velt dev` protocol between the supervisor and the program (rt_abi_async.md §13): one
//! request per connection to the supervisor's dev channel (`VELT_DEV_SOCKET`). The supervisor's
//! side and the JIT host's live here; the program's side of the listener handover and of the
//! stop channel is std's (std/dev/handover_posix.velt, handover_win32.velt, stop_win32.velt).
//! The tests keep a program side of their own (`request`), which speaks the same lines.
//! The transport is per platform:
//! - `unix`: a Unix socket; listeners travel as file descriptors (`SCM_RIGHTS`);
//! - `windows`: a named pipe; listeners travel as `WSAPROTOCOL_INFOW` records
//!   (`WSADuplicateSocketW` for the requesting process, `WSASocketW` on its side).
//!
//! Requests (one line each, then the reply):
//! - **Listener handover**: `listen <addr>\n` → `ok…\n` with the listening socket, or
//!   `err <message>\n`. The supervisor binds an address on its first request and hands the same
//!   socket to every later program, so the port (even one picked with port 0) stays the same
//!   across reloads. `listen#<n> <addr>\n` asks for a further one (`n` from 1), for a program with more
//!   than one listener open on the address (std/net/fd_handed.velt).
//! - **Build report** (JIT host): the host compiles while the previous version still runs, then
//!   sends `built ok\n` or `built failed <its process id>\n`, one line per source file it read (the hash of what
//!   it read, or `-`, a tab, the path), and an empty line. After `ok` it waits for `go\n`, which the supervisor sends once the previous version
//!   has stopped. After the empty line of `failed` comes one line more, its diagnostics as JSON.
//! - **Program** (JIT host): `program\n` → `program <bytes>\n` and as many bytes, the version the supervisor
//!   has for this very process ([`program`], `dev/handed.rs`); 0: none.
//! - **Changed** (JIT host): `changed\n` → `ok\n`: the sources aren't those of the program it was handed any more.
//! - **Unlike** (JIT host): `unlike <why>\n` → `ok\n`: that program isn't what its sources give.
//! - **Read** (JIT host under `velt dev --control`): `read <its process id>\n`, once it has read every file of its build.
//! - **Reload channel** (hot swap): after `go` the host keeps the connection, and the supervisor
//!   sends `reload` there, with the files that changed, for every later version ([`reload`]). An answer
//!   that asks for a restart ends in the version to restart into, as a program's reply does.
//! - **Stop channel** (Windows, which has no SIGTERM): `watch-stop\n` → `ok\n`; the connection
//!   stays open and the supervisor later writes `stop\n` to ask the program to drain and exit.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
#[cfg(test)]
use std::net::TcpListener;
use std::path::PathBuf;

use super::told::Told;

pub mod program;
pub mod reload;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(all(unix, test))]
use unix::receive_listener;
#[cfg(unix)]
pub use unix::{connect, peer_pid, reply_ok, Server, Stream};
#[cfg(all(windows, test))]
use windows::receive_listener;
#[cfg(windows)]
pub use windows::{connect, peer_pid, reply_ok, Server, Stream};

/// Whether the system tells which process is at the other end of a connection ([`peer_pid`]).
pub const TELLS_WHO: bool = cfg!(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
));

/// Longest reply line accepted.
const MAX_LINE: usize = 4096;
/// Longest build report accepted (a few hundred paths).
const MAX_REPORT: u64 = 1 << 20;
/// Longest line of diagnostics accepted.
const MAX_DIAGNOSTICS: u64 = 1 << 28;

/// The tests' program side (a program's is std's): ask the supervisor at `socket` for a listener
/// bound to `addr`, the first or a further one (`listen#<n>`).
#[cfg(test)]
fn request(socket: &OsStr, listen: &str, addr: &str) -> io::Result<TcpListener> {
    let stream = connect(socket).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("velt dev: cannot reach the supervisor: {e}"),
        )
    })?;
    (&stream).write_all(format!("{listen} {addr}\n").as_bytes())?;
    receive_listener(&stream)
}

/// A source file a build read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadFile {
    pub path: PathBuf,
    /// The hash of the text the build read (`watch::contents_hash`); `None` where it isn't known
    /// (a file the build only names).
    pub contents: Option<u64>,
}

impl From<PathBuf> for ReadFile {
    fn from(path: PathBuf) -> ReadFile {
        ReadFile {
            path,
            contents: None,
        }
    }
}

/// A request the supervisor received.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// `listen <addr>`, `listen#<n> <addr>`: hand over a listener for this address, the first (0) or
    /// the `n`th beside it.
    Listen(String, u32),
    /// `built ok|failed` with the files the build read.
    Built {
        /// Whether the build succeeded (the host then waits for [`reply_go`]).
        ok: bool,
        /// Every source file the build read.
        files: Vec<ReadFile>,
        /// The diagnostics of a build that failed (`check --json`'s list), if it could say them.
        diagnostics: Option<String>,
        /// The process that says so, by its own word, of a build that failed: it ends right after, and
        /// macOS doesn't tell who was at the other end of a connection that is closed.
        host: Option<u32>,
    },
    /// `read <pid>`: every file of the build is read, says this process (as [`Request::Built`]'s `host`).
    Read(Option<u32>),
    /// `program`: the version this process is to run ([`program::send`]).
    Program,
    /// `changed` or `unlike <why>`: what the check of the program this process was handed found.
    /// `stale <why>`, with the version that runs after it ([`program::send`]), and `none-left`: whether
    /// function values keep their old code.
    Told(Told),
    /// `watch-stop`: keep this connection to send [`reply_stop`] later.
    WatchStop,
    /// `watch-script`: keep this connection to say when a page's script changed (`dev/script.rs`).
    WatchScript,
}

/// Supervisor side: read one request.
pub fn read_request(stream: &Stream) -> io::Result<Request> {
    let mut reader = BufReader::new(stream.take(MAX_REPORT));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let first = line.trim_end();
    if let Some(rest) = first.strip_prefix("listen") {
        let (nth, addr) = rest.split_once(' ').unwrap_or((rest, ""));
        let nth = match nth.strip_prefix('#') {
            Some(n) => n.parse().ok(),
            None => nth.is_empty().then_some(0),
        };
        if let Some(nth) = nth {
            return Ok(Request::Listen(addr.to_string(), nth));
        }
    }
    if let Some(why) = first.strip_prefix("unlike ") {
        return Ok(Request::Told(Told::Unlike(why.to_string())));
    }
    if let Some(reason) = first.strip_prefix("stale ") {
        // (Without it the restart is one that builds.)
        return Ok(Request::Told(Told::Stale {
            reason: reason.to_string(),
            program: reload::read_program(&mut reader).unwrap_or(None),
        }));
    }
    if let Some(pid) = first.strip_prefix("read ") {
        return Ok(Request::Read(pid.parse().ok()));
    }
    let failed = first.strip_prefix("built failed ");
    let ok = match first {
        "built ok" => true,
        _ if failed.is_some() => false,
        "program" => return Ok(Request::Program),
        "changed" => return Ok(Request::Told(Told::Changed)),
        "none-left" => return Ok(Request::Told(Told::NoneLeft)),
        "watch-stop" => return Ok(Request::WatchStop),
        "watch-script" => return Ok(Request::WatchScript),
        other => return Err(io::Error::other(format!("unexpected request `{other}`"))),
    };
    let files = read_files(&mut reader)?;
    let diagnostics = match ok {
        true => None,
        false => read_diagnostics(&mut reader)?,
    };
    Ok(Request::Built {
        ok,
        files,
        diagnostics,
        host: failed.and_then(|pid| pid.parse().ok()),
    })
}

/// The line of diagnostics after the files of a build that failed; `None` when it is empty.
fn read_diagnostics(reader: &mut BufReader<io::Take<&Stream>>) -> io::Result<Option<String>> {
    reader.get_mut().set_limit(MAX_DIAGNOSTICS);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    line.truncate(line.trim_end().len());
    Ok((!line.is_empty()).then_some(line))
}

/// File lines up to an empty line (or the end).
fn read_files(reader: &mut impl BufRead) -> io::Result<Vec<ReadFile>> {
    let mut files = vec![];
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
            return Ok(files);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        let (hash, path) = line.split_once('\t').unwrap_or(("-", line));
        files.push(ReadFile {
            path: PathBuf::from(path),
            contents: u64::from_str_radix(hash, 16).ok(),
        });
    }
}

/// Append one line per file, then the empty line that ends the list.
fn push_files(text: &mut String, files: &[ReadFile]) {
    for f in files {
        let path = f.path.to_string_lossy();
        // A path with a line break cannot be sent; it is only not watched.
        if !path.contains('\n') {
            match f.contents {
                Some(hash) => text.push_str(&format!("{hash:x}")),
                None => text.push('-'),
            }
            text.push('\t');
            text.push_str(&path);
            text.push('\n');
        }
    }
    text.push('\n');
}

/// Host side: every file of the build is read.
pub fn report_read(socket: &OsStr) -> io::Result<()> {
    (&connect(socket)?).write_all(format!("read {}\n", std::process::id()).as_bytes())
}

/// Host side: what the check of the program this process was handed found. An error unless the supervisor has
/// heard it.
pub fn report_told(socket: &OsStr, told: &Told) -> io::Result<()> {
    let one_line = |s: &str| s.replace(['\n', '\r'], " ");
    let line = match told {
        Told::Changed => "changed\n".into(),
        Told::Unlike(why) => format!("unlike {}\n", one_line(why)),
        Told::Stale { reason, .. } => format!("stale {}\n", one_line(reason)),
        Told::NoneLeft => "none-left\n".into(),
    };
    let stream = connect(socket)?;
    (&stream).write_all(line.as_bytes())?;
    if let Told::Stale { program, .. } = told {
        program::send(&stream, program.as_deref())?;
    }
    expect_line(&stream, "ok")
}

/// Supervisor side: it was heard.
pub fn reply_heard(stream: &Stream) -> io::Result<()> {
    (&*stream).write_all(b"ok\n")
}

/// Host side: report a build to the supervisor at `socket`, one that `failed` with its diagnostics.
/// After a good build this blocks
/// until the supervisor says `go` (the previous version has stopped), and returns the
/// connection: the host's reload channel ([`reload`]).
pub fn report_build(
    socket: &OsStr,
    failed: Option<&str>,
    files: &[ReadFile],
) -> io::Result<Option<Stream>> {
    let stream = connect(socket)?;
    let ok = failed.is_none();
    let mut report = match ok {
        true => "built ok\n".into(),
        false => format!("built failed {}\n", std::process::id()),
    };
    push_files(&mut report, files);
    if let Some(diagnostics) = failed {
        report.push_str(diagnostics);
        report.push('\n');
    }
    (&stream).write_all(report.as_bytes())?;
    if !ok {
        return Ok(None);
    }
    expect_line(&stream, "go")?;
    Ok(Some(stream))
}

/// Supervisor side: let a reported host start its program.
pub fn reply_go(stream: &Stream) -> io::Result<()> {
    (&*stream).write_all(b"go\n")
}

/// Supervisor side: reply with an error message (no listener).
pub fn reply_err(stream: &Stream, message: &str) -> io::Result<()> {
    let line = format!("err {}\n", message.replace('\n', " "));
    (&*stream).write_all(line.as_bytes())
}

/// Supervisor side: acknowledge a `watch-stop` request (keep `stream` for [`reply_stop`]).
pub fn reply_watching(stream: &Stream) -> io::Result<()> {
    (&*stream).write_all(b"ok\n")
}

/// Supervisor side: ask the program on a `watch-stop` connection to stop.
pub fn reply_stop(stream: &Stream) -> io::Result<()> {
    (&*stream).write_all(b"stop\n")
}

/// A dev channel name unique to this process and server (`velt-dev-<pid>-<n>`).
fn channel_name() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("velt-dev-{}-{n}", std::process::id())
}

/// Read one line and check it is `want`.
fn expect_line(stream: &Stream, want: &str) -> io::Result<()> {
    match read_line_unbuffered(stream)?.as_str() {
        line if line == want => Ok(()),
        other => Err(io::Error::other(format!("unexpected reply `{other}`"))),
    }
}

/// One line, read byte by byte so nothing after it is consumed (the connection stays in use).
fn read_line_unbuffered(mut stream: impl Read) -> io::Result<String> {
    let mut line = Vec::new();
    let mut byte = [0u8];
    while line.len() < MAX_LINE {
        if stream.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&line).trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole protocol through a real dev channel: build reports, listener handover
    /// (the same socket every time), errors and the stop channel.
    #[test]
    fn protocol_round_trip() {
        let mut server = Server::bind().unwrap();
        let name = server.name().to_os_string();
        let bound = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = bound.local_addr().unwrap().port();
        let files: Vec<ReadFile> = vec![
            ReadFile {
                path: PathBuf::from("/a/main.velt"),
                contents: Some(7),
            },
            PathBuf::from("/std/http.velt").into(),
        ];
        let (socket, sent) = (name.clone(), files.clone());
        let program = std::thread::spawn(move || {
            report_read(&socket).unwrap();
            report_build(&socket, Some("[1]"), &sent[..1]).unwrap();
            report_build(&socket, None, &sent).unwrap();
            let listener = request(&socket, "listen", "127.0.0.1:0").unwrap();
            assert_eq!(listener.local_addr().unwrap().port(), port);
            let err = request(&socket, "listen#12", "bad").unwrap_err();
            assert_eq!(err.to_string(), "no such host");
            // The program side of the stop channel is std's (std/dev/stop_win32.velt): its lines.
            let stop = connect(&socket).unwrap();
            (&stop).write_all(b"watch-stop\n").unwrap();
            assert_eq!(read_line_unbuffered(&stop).unwrap(), "ok");
            assert_eq!(read_line_unbuffered(&stop).unwrap(), "stop");
        });
        let s = server.accept().unwrap();
        let read = Request::Read(Some(std::process::id()));
        assert_eq!(read_request(&s).unwrap(), read);
        let s = server.accept().unwrap();
        let failed = Request::Built {
            ok: false,
            files: files[..1].to_vec(),
            diagnostics: Some("[1]".into()),
            host: Some(std::process::id()),
        };
        assert_eq!(read_request(&s).unwrap(), failed);
        let s = server.accept().unwrap();
        #[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
        assert_eq!(peer_pid(&s).unwrap(), std::process::id());
        assert_eq!(
            read_request(&s).unwrap(),
            Request::Built {
                ok: true,
                files,
                diagnostics: None,
                host: None,
            }
        );
        reply_go(&s).unwrap();
        let s = server.accept().unwrap();
        let listen = |a: &str, nth| Request::Listen(a.to_string(), nth);
        assert_eq!(read_request(&s).unwrap(), listen("127.0.0.1:0", 0));
        reply_ok(&s, &bound).unwrap();
        let s = server.accept().unwrap();
        assert_eq!(read_request(&s).unwrap(), listen("bad", 12));
        reply_err(&s, "no such\nhost").unwrap();
        let s = server.accept().unwrap();
        assert_eq!(read_request(&s).unwrap(), Request::WatchStop);
        reply_watching(&s).unwrap();
        reply_stop(&s).unwrap();
        program.join().unwrap();
    }

    /// A failed build's report waits for no reply: the host may have written it and closed its
    /// end before the supervisor accepts (a busy machine), and the report still arrives.
    #[test]
    fn a_report_from_a_host_that_already_left_is_read() {
        let mut server = Server::bind().unwrap();
        let files: Vec<ReadFile> = vec![PathBuf::from("/a/main.velt").into()];
        assert!(report_build(server.name(), Some(""), &files)
            .unwrap()
            .is_none());
        let s = server.accept().unwrap();
        let failed = Request::Built {
            ok: false,
            files,
            diagnostics: None,
            host: Some(std::process::id()),
        };
        assert_eq!(read_request(&s).unwrap(), failed);
    }
}

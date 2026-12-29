//! The reload channel (hot swap, docs/internals/design/hot-reload.md phase 3): after `go`, a JIT host keeps
//! its build-report connection open, and the supervisor asks it to take each later version
//! there:
//! - supervisor → host: `reload\n`, one line per file seen to change (none: unknown), and an empty
//!   line;
//! - host → supervisor: `swapped <n>\n` (n functions swapped in), `restart <reason>\n` (the
//!   program must restart to run the new version), or `failed\n` (the new version did not
//!   build); then one line per source file the build read, and an empty line; after `failed` one line
//!   more, the diagnostics as JSON. Before it builds, one
//!   line says whether the next host may start beside it ([`Word`]). After a `restart` whose line ends in
//!   [`CARRIES`], and its files, comes the version to restart into ([`program`]).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

use crate::dev::ahead::Word;

use super::{expect_line, program, read_line_unbuffered, ReadFile, Stream, MAX_REPORT};

/// Ends the line of a restart that a version follows. `velt` may be replaced while `velt dev` runs, so either
/// side may be of a `velt` that knows of no such version: it leaves out the blanks at a line's end, and builds;
/// and what it writes doesn't end so, and nobody waits for more.
const CARRIES: &str = " \t";

/// What a host did with a new version.
#[derive(Debug, PartialEq, Eq)]
pub enum Reloaded {
    /// The changed functions were swapped into the running program.
    Swapped {
        /// How many functions were swapped in.
        functions: usize,
        /// Every source file the build read.
        files: Vec<ReadFile>,
    },
    /// The program must restart to run the new version; the old one keeps running until then.
    Restart {
        /// Why, for the user.
        reason: String,
        /// Every source file the build read.
        files: Vec<ReadFile>,
    },
    /// The new version did not build (the host printed the diagnostics).
    Failed {
        /// Every source file the build read.
        files: Vec<ReadFile>,
        /// The diagnostics, as `check --json` lists them.
        diagnostics: String,
    },
}

/// Host side: block until the supervisor asks for a reload (an error once it has gone away): the
/// files it saw change.
pub fn wait_reload(stream: &Stream) -> io::Result<Vec<PathBuf>> {
    expect_line(stream, "reload")?;
    let mut changed = vec![];
    loop {
        let line = read_line_unbuffered(stream)?;
        if line.is_empty() {
            return Ok(changed);
        }
        changed.push(PathBuf::from(line));
    }
}

/// Host side: say whether the next host may start meanwhile.
pub fn say_ahead(stream: &Stream, word: &Word) -> io::Result<()> {
    (&*stream).write_all(word.line().as_bytes())
}

/// Host side: answer a reload request; with a restart goes the version to restart into, if this process
/// hands it over (`dev/handed.rs`).
pub fn reply_reload(stream: &Stream, reply: &Reloaded, program: Option<&[u8]>) -> io::Result<()> {
    let (head, files) = match reply {
        Reloaded::Swapped { functions, files } => (format!("swapped {functions}"), files),
        Reloaded::Restart { reason, files } => {
            let carries = program.map_or("", |_| CARRIES);
            let reason = reason.replace('\n', " ");
            (format!("restart {}{carries}", reason.trim_end()), files)
        }
        Reloaded::Failed { files, .. } => ("failed".to_string(), files),
    };
    let mut text = format!("{head}\n");
    super::push_files(&mut text, files);
    if let Reloaded::Failed { diagnostics, .. } = reply {
        text.push_str(diagnostics);
        text.push('\n');
    }
    (&*stream).write_all(text.as_bytes())?;
    match (reply, program) {
        (Reloaded::Restart { .. }, Some(_)) => program::send(stream, program),
        _ => Ok(()),
    }
}

/// Supervisor side: ask the host on `stream` to take the current sources, of which `changed` were
/// seen to change; blocks until it has. `ahead` is given the host's word on a version
/// built ahead, before the answer; `program` becomes the version to restart into, if the answer has one.
pub fn request_reload(
    stream: &Stream,
    changed: &[PathBuf],
    mut ahead: impl FnMut(Word),
    program: &mut Option<Vec<u8>>,
) -> io::Result<Reloaded> {
    *program = None;
    let mut request = String::from("reload\n");
    for path in changed {
        let path = path.to_string_lossy();
        // One that can't be sent, and a host that would read a list without it: none is.
        if path.contains('\n') || path.len() >= super::MAX_LINE {
            request.truncate("reload\n".len());
            break;
        }
        request.push_str(&path);
        request.push('\n');
    }
    request.push('\n');
    (&*stream).write_all(request.as_bytes())?;
    let mut reader = BufReader::new(stream.take(MAX_REPORT));
    let (head, carries) = loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match Word::read(line.trim_end()) {
            Some(word) => ahead(word),
            None => {
                let carries = line.trim_end_matches(['\r', '\n']).ends_with(CARRIES);
                break (line.trim_end().to_string(), carries);
            }
        }
    };
    let files = super::read_files(&mut reader)?;
    if let Some(n) = head.strip_prefix("swapped ") {
        let functions = n
            .parse()
            .map_err(|_| io::Error::other(format!("bad reload reply `{head}`")))?;
        return Ok(Reloaded::Swapped { functions, files });
    }
    if let Some(reason) = head.strip_prefix("restart ") {
        let reason = reason.to_string();
        // (Without it the restart is one that builds.)
        if carries {
            *program = read_program(&mut reader).unwrap_or(None);
        }
        return Ok(Reloaded::Restart { reason, files });
    }
    match head.as_str() {
        "failed" => Ok(Reloaded::Failed {
            files,
            diagnostics: super::read_diagnostics(&mut reader)?.unwrap_or_default(),
        }),
        other => Err(io::Error::other(format!("bad reload reply `{other}`"))),
    }
}

/// The version after an answer that asks for a restart.
fn read_program(reader: &mut BufReader<io::Take<&Stream>>) -> io::Result<Option<Vec<u8>>> {
    reader.get_mut().set_limit(super::MAX_LINE as u64);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let n = program::length(line.trim_end())?;
    reader.get_mut().set_limit(n);
    program::receive(reader, n)
}

#[cfg(test)]
mod tests {
    use super::super::{report_build, Server};
    use super::*;

    fn word() -> Word {
        Word {
            likely: true,
            refused: Some("the program has C code".into()),
        }
    }

    fn changed() -> Vec<PathBuf> {
        vec!["/a/b c.velt".into(), "/a/main.velt".into()]
    }

    #[test]
    fn reload_round_trip() {
        let mut server = Server::bind().unwrap();
        let name = server.name().to_os_string();
        let files = vec![
            ReadFile {
                path: PathBuf::from("/a/main.velt"),
                contents: Some(0xfeed_beef),
            },
            PathBuf::from("/a/b c.velt").into(),
        ];
        let sent = files.clone();
        let host = std::thread::spawn(move || {
            let stream = report_build(&name, None, &sent).unwrap().unwrap();
            let replies = [
                Reloaded::Swapped {
                    functions: 3,
                    files: sent.clone(),
                },
                Reloaded::Restart {
                    reason: "Point gained\na field".into(),
                    files: vec![],
                },
                Reloaded::Failed {
                    files: sent,
                    diagnostics: "[2]".into(),
                },
            ];
            for reply in &replies {
                assert_eq!(wait_reload(&stream).unwrap(), changed());
                if matches!(reply, Reloaded::Restart { .. }) {
                    say_ahead(&stream, &word()).unwrap();
                }
                reply_reload(&stream, reply, Some(b"a\nb")).unwrap();
            }
            // The supervisor hangs up: the host's wait ends with an error.
            assert!(wait_reload(&stream).is_err());
        });
        let s = server.accept().unwrap();
        super::super::read_request(&s).unwrap();
        super::super::reply_go(&s).unwrap();
        let swapped = Reloaded::Swapped {
            functions: 3,
            files: files.clone(),
        };
        let mut told = 0;
        let mut program = Some(vec![1]);
        let mut request = |handed: Option<&[u8]>| {
            let ahead = |w| {
                assert_eq!(w, word());
                told += 1;
            };
            let reply = request_reload(&s, &changed(), ahead, &mut program).unwrap();
            assert_eq!(program.as_deref(), handed, "{reply:?}");
            reply
        };
        assert_eq!(request(None), swapped);
        let restart = Reloaded::Restart {
            reason: "Point gained a field".into(),
            files: vec![],
        };
        // Only a restart has a version to restart into.
        assert_eq!(request(Some(b"a\nb")), restart);
        assert_eq!(
            request(None),
            Reloaded::Failed {
                files,
                diagnostics: "[2]".into()
            }
        );
        assert_eq!(told, 1);
        drop(s);
        host.join().unwrap();
    }

    /// A host and a supervisor on one channel.
    fn channel() -> (Stream, Stream, Server) {
        let mut server = Server::bind().unwrap();
        let host = super::super::connect(server.name()).unwrap();
        (host, server.accept().unwrap(), server)
    }

    /// A host of a `velt` that hands nothing over answers, and waits on the open channel for the next save.
    #[test]
    fn a_restart_without_a_version_is_not_waited_on() {
        let (host, supervisor, _server) = channel();
        let (done, answered) = std::sync::mpsc::channel();
        let asks = std::thread::spawn(move || {
            let mut program = Some(vec![1]);
            let reply = request_reload(&supervisor, &changed(), |_| (), &mut program);
            let _ = done.send((reply.unwrap(), program));
        });
        assert_eq!(wait_reload(&host).unwrap(), changed());
        (&host)
            .write_all(b"restart Point gained a field\n-\t/a/main.velt\n\n")
            .unwrap();
        // timing: without the marker's check nothing ever comes.
        let answer = answered.recv_timeout(std::time::Duration::from_secs(20));
        drop(host);
        asks.join().unwrap();
        let restart = Reloaded::Restart {
            reason: "Point gained a field".into(),
            files: vec![PathBuf::from("/a/main.velt").into()],
        };
        assert_eq!(answer.expect("it is answered"), (restart, None));
    }

    /// A supervisor of such a `velt` reads a restart with a version as one without, and hangs up on the rest
    /// when it stops the process.
    #[test]
    fn a_version_is_nothing_to_a_supervisor_that_knows_of_none() {
        let (host, supervisor, _server) = channel();
        let sends = std::thread::spawn(move || {
            let restart = Reloaded::Restart {
                reason: "Point gained a field".into(),
                files: vec![PathBuf::from("/a/main.velt").into()],
            };
            // More than the channel holds.
            reply_reload(&host, &restart, Some(&vec![7; 8 << 20]))
        });
        let mut reader = BufReader::new((&supervisor).take(MAX_REPORT));
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), "restart Point gained a field");
        let files = super::super::read_files(&mut reader).unwrap();
        assert_eq!(files, [PathBuf::from("/a/main.velt").into()]);
        drop(reader);
        drop(supervisor);
        assert!(sends.join().unwrap().is_err());
    }
}

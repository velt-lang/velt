//! Supervisor side of the dev channel (protocol and transports in `crate::dev::handover`):
//! - owns the listening sockets for the whole `velt dev` session and hands them to each program
//!   version. Because the supervisor keeps every socket open, connections that arrive while one
//!   version stops and the next starts wait in the kernel backlog instead of being refused;
//! - forwards the JIT hosts' build reports to the supervisor loop;
//! - (Windows) keeps each program's stop channel, the graceful-stop path where Unix uses SIGTERM.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use crate::dev::handover::{self, Request, Server, Stream};
use crate::dev::told::Told;

/// A JIT host's build report; after a good build, `stream` is where to send `go`.
pub struct Built {
    /// Whether the build succeeded.
    pub ok: bool,
    /// Every source file the build read.
    pub files: Vec<handover::ReadFile>,
    /// What a build that failed says, as JSON.
    pub diagnostics: Option<String>,
    /// The host's connection, waiting for `go`.
    pub stream: Stream,
    /// The host's process id, where the platform tells (to ignore a report from a host the
    /// supervisor has given up on).
    pub pid: Option<u32>,
}

/// What a JIT host reports.
pub enum Report {
    Built(Built),
    /// The host with this process id has read every file of its build.
    Read(Option<u32>),
    /// What the host with this process id found of the program it was handed.
    Told(Option<u32>, Told),
}

/// The version a host is to run, and its process id: nobody else is given it.
struct Offer {
    to: u32,
    program: Arc<Vec<u8>>,
}

type Offered = Arc<Mutex<Option<Offer>>>;

/// The dev channel server, running on a background thread for the session.
pub struct Handover {
    name: OsString,
    offered: Offered,
    /// Open stop channels by program process id (Windows).
    #[cfg(windows)]
    stop_channels: StopChannels,
}

/// Listening sockets by requested address (`host:port` as the program spelled it) and number.
type Sockets = Arc<Mutex<HashMap<(String, u32), TcpListener>>>;
/// Programs' stop channels by process id.
type StopChannels = Arc<Mutex<HashMap<u32, Stream>>>;

/// What the serving thread shares with the supervisor.
struct State {
    sockets: Sockets,
    stop_channels: StopChannels,
    offered: Offered,
    /// Who is told of a page's script (`None`: there is none).
    script: Option<super::script::Listeners>,
    reports: Box<dyn Fn(Report) + Send>,
}

impl Handover {
    /// Create the dev channel and serve requests on a background thread; build reports go to
    /// `reports`, programs that want to be told of a page's script to `script`.
    pub fn start(
        script: Option<super::script::Listeners>,
        reports: impl Fn(Report) + Send + 'static,
    ) -> Result<Handover, String> {
        let mut server = Server::bind().map_err(|e| e.to_string())?;
        let name = server.name().to_os_string();
        let state = State {
            sockets: Sockets::default(),
            stop_channels: StopChannels::default(),
            offered: Offered::default(),
            script,
            reports: Box::new(reports),
        };
        let offered = state.offered.clone();
        #[cfg(windows)]
        let stop_channels = state.stop_channels.clone();
        std::thread::Builder::new()
            .name("velt-dev-handover".into())
            .spawn(move || loop {
                match server.accept() {
                    Ok(stream) => serve(stream, &state),
                    // Out of handles or the like: try again shortly.
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
                }
            })
            .map_err(|e| format!("cannot start the handover thread: {e}"))?;
        Ok(Handover {
            name,
            offered,
            #[cfg(windows)]
            stop_channels,
        })
    }

    /// `start`s a host that asks for `program`, whose process id it gives. It may ask before that is
    /// known here: it waits.
    pub fn offer<T>(
        &self,
        program: Arc<Vec<u8>>,
        start: impl FnOnce() -> Result<(T, u32), String>,
    ) -> Result<T, String> {
        let mut offered = self.offered.lock().unwrap_or_else(|e| e.into_inner());
        let (host, to) = start()?;
        *offered = Some(Offer { to, program });
        Ok(host)
    }

    /// Name to pass in `VELT_DEV_SOCKET`.
    pub fn name(&self) -> &OsStr {
        &self.name
    }

    /// Ask the program with process id `pid` to stop over its stop channel; whether it has one
    /// (a program that never listened has none and is killed instead, like SIGTERM's default).
    #[cfg(windows)]
    pub fn request_stop(&self, pid: u32) -> bool {
        let channel = self
            .stop_channels
            .lock()
            .ok()
            .and_then(|mut c| c.remove(&pid));
        channel.is_some_and(|stream| handover::reply_stop(&stream).is_ok())
    }

    /// Drop the stop channel of a program that exited by itself.
    #[cfg(windows)]
    pub fn forget(&self, pid: u32) {
        if let Ok(mut channels) = self.stop_channels.lock() {
            channels.remove(&pid);
        }
    }
}

/// The process that sent a report: a report of a host given up on must not pass for that of the one waited
/// for. An error where the system tells who sends and didn't: such a report is not taken, and the connection
/// ends, which its host sees.
fn sender(stream: &Stream) -> std::io::Result<Option<u32>> {
    match handover::peer_pid(stream) {
        Err(e) if handover::TELLS_WHO => Err(e),
        // (Nobody's: of one that has gone.)
        Ok(0) => Err(std::io::ErrorKind::NotConnected.into()),
        pid => Ok(pid.ok()),
    }
}

/// Handle one request.
fn serve(stream: Stream, state: &State) {
    match handover::read_request(&stream) {
        Ok(Request::Listen(addr, nth)) => hand_over(&stream, (addr, nth), &state.sockets),
        Ok(Request::Built {
            ok,
            files,
            diagnostics,
            host,
        }) => {
            let Ok(pid) = sender(&stream).or_else(|e| host.map(Some).ok_or(e)) else {
                return;
            };
            (state.reports)(Report::Built(Built {
                ok,
                files,
                diagnostics,
                stream,
                pid,
            }));
        }
        Ok(Request::Program) => {
            let offered = {
                let mut offered = state.offered.lock().unwrap_or_else(|e| e.into_inner());
                let asks = handover::peer_pid(&stream).ok();
                offered.take_if(|o| Some(o.to) == asks)
            };
            // (One that has gone doesn't read it.)
            let program = offered.as_ref().map(|o| &o.program[..]);
            let _ = handover::program::send(&stream, program);
        }
        Ok(Request::Told(told)) => {
            // (One whose host isn't known is not heard: the host is told so by the connection's end.)
            if let Ok(pid) = sender(&stream) {
                (state.reports)(Report::Told(pid, told));
                let _ = handover::reply_heard(&stream);
            }
        }
        Ok(Request::Read(host)) => {
            if let Ok(pid) = sender(&stream).or_else(|e| host.map(Some).ok_or(e)) {
                (state.reports)(Report::Read(pid));
            }
        }
        Ok(Request::WatchScript) => match &state.script {
            Some(listeners) => listeners.add(stream),
            None => {
                let _ = handover::reply_err(&stream, "`velt dev` runs without `--js`");
            }
        },
        Ok(Request::WatchStop) => keep_stop_channel(stream, &state.stop_channels),
        Err(e) => {
            let _ = handover::reply_err(&stream, &e.to_string());
        }
    }
}

/// Answer a listen request: the socket bound earlier for this address and number, or a new one. Where the
/// port is fixed the second can't be bound, which is the program's answer.
fn hand_over(stream: &Stream, which: (String, u32), sockets: &Sockets) {
    let Ok(mut sockets) = sockets.lock() else {
        return;
    };
    if !sockets.contains_key(&which) {
        match TcpListener::bind(&which.0) {
            Ok(listener) => {
                sockets.insert(which.clone(), listener);
            }
            Err(e) => {
                let _ = handover::reply_err(stream, &e.to_string());
                return;
            }
        }
    }
    let _ = handover::reply_ok(stream, &sockets[&which]);
}

/// Keep a program's stop channel until the supervisor stops that program.
#[cfg(windows)]
fn keep_stop_channel(stream: Stream, channels: &StopChannels) {
    let Ok(pid) = handover::peer_pid(&stream) else {
        return;
    };
    if handover::reply_watching(&stream).is_ok() {
        if let Ok(mut channels) = channels.lock() {
            channels.insert(pid, stream);
        }
    }
}

/// Unix stops programs with SIGTERM; a stop channel is refused.
#[cfg(unix)]
fn keep_stop_channel(stream: Stream, _: &StopChannels) {
    let _ = handover::reply_err(&stream, "stop channels are for Windows (SIGTERM here)");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host closes the connection once it has said that every file is read, and ends when its build
    /// failed: each report is taken as its own also where it has closed the
    /// connection before anybody asks the system who it was, which macOS doesn't tell then.
    #[test]
    fn a_failed_build_is_its_host_s_after_the_host_has_gone() {
        let mut server = Server::bind().unwrap();
        let files = vec![std::path::PathBuf::from("/a/there/new.velt").into()];
        handover::report_read(server.name()).unwrap();
        let (tell, reports) = std::sync::mpsc::channel();
        let state = State {
            sockets: Sockets::default(),
            stop_channels: StopChannels::default(),
            offered: Offered::default(),
            script: None,
            reports: Box::new(move |report| tell.send(report).unwrap()),
        };
        let own = |pid: Option<u32>| match handover::TELLS_WHO {
            true => pid == Some(std::process::id()),
            false => pid.is_none_or(|pid| pid == std::process::id()),
        };
        serve(server.accept().unwrap(), &state);
        assert!(matches!(reports.try_recv(), Ok(Report::Read(pid)) if own(pid)));
        handover::report_build(server.name(), Some("[]"), &files).unwrap();
        serve(server.accept().unwrap(), &state);
        let Ok(Report::Built(built)) = reports.try_recv() else {
            panic!("the report was not taken");
        };
        assert!(!built.ok && built.files == files);
        assert!(own(built.pid));
    }
}

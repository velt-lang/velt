//! `velt dev --control`: the loop for a program that starts `velt dev`, an editor say
//! (docs/internals/contracts/cli.md "velt dev --control"). Commands come in lines on the input, what
//! happened goes out in lines on the output ([`words`]), and nothing is built or run that no command
//! asked for: no build at the start or when a file changes, and no start again after a panic.
//!
//! One thread reads commands, one listens to the hosts, and one waits for the running host's answer
//! to a reload; each sends what it has to this loop, which waits for nothing else. So `stop` and the
//! end of the input are heard whatever goes on. They win over every start that has not happened yet
//! ([`Control::start_ready`]).

mod lines;
mod local;
mod stdio;
mod words;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cli::{DevArgs, DevMode};
use crate::driver::{BuildError, Session};

use super::child::{Launch, Running};
use super::handover::reload::{request_reload, Reloaded};
use super::handover::{reply_go, Stream};
use super::interrupt;
use super::listeners::{Built, Handover, Report};
use super::supervisor::{build_exe, host_launch, next_output, swapped};
use super::swap::CRASH_ON_RELOAD_ENV;
use super::versions::Versions;
use super::watch::POLL;
use crate::dev::local_files::{later, LocalFiles};

pub use lines::Lines;
use words::{event, text, Input, Order, Restart};

/// The version of the words.
const CONTROL: u32 = 1;
/// How long a program gets to end once it is asked to.
const GRACE: Duration = Duration::from_secs(5);
/// How long a host that went away may still be heard, or seen to end.
const LATE: Duration = Duration::from_secs(1);

/// Why a program restarts whose host no longer takes a change in.
const SILENT: &str = "the running program stopped answering";

/// Why a build that is to restart nothing starts no program.
const LEFT: &str = "the program has ended";

/// What the loop hears.
enum Heard {
    Input(Input),
    Host(Report),
    /// The running host's answer to a reload.
    Reloaded(std::io::Result<Reloaded>),
    /// `--exe`: the executable, or what is wrong and what may be left of it.
    Linked(Result<Launch, (String, Option<PathBuf>)>),
}

/// Who works on a build.
enum Worker {
    /// The running host, which can't be stopped in it: once it has answered.
    Running,
    /// A new host.
    Host(Running),
    /// `--exe`: a thread, which can't be stopped either.
    Linker,
    /// It is built, and starts once the version before it has ended.
    Ready(Next),
}

enum Next {
    Host(Running, Stream),
    Exe(Launch),
}

/// The build that is under way.
struct Build {
    order: Order,
    /// When it was asked for.
    since: Instant,
    worker: Worker,
    read: bool,
    /// Why the program restarts: what the running host said.
    reason: Option<String>,
    /// It ended the version before it.
    replaces: bool,
    /// Since when its host is gone without a word.
    lost: Option<Instant>,
}

struct Control {
    args: DevArgs,
    out: Lines,
    env: Vec<(OsString, OsString)>,
    hosts: Handover,
    heard: Receiver<Heard>,
    tell: Sender<Heard>,
    /// What was heard before its turn.
    waiting: VecDeque<Heard>,
    /// `stop` or the end of the input was read.
    over: Arc<AtomicBool>,
    running: Option<(Running, Instant)>,
    /// The running host's reload channel.
    channel: Option<Arc<Stream>>,
    /// Programs that were asked to end, and until when they may.
    leaving: Vec<(Running, Instant)>,
    /// Hosts whose build failed, which end by themselves.
    done: Vec<(Running, Instant)>,
    /// The last program ended by itself with code 0: somebody left it, and only a build that may restart
    /// starts one again.
    left: bool,
    build: Option<Build>,
    /// The build that takes the place of one that can't be stopped, and when it was asked for.
    next: Option<(Order, Instant)>,
    /// The `package.local.velt` files, which are fixed at the start, and what was last said of them.
    local: LocalFiles,
    said: Option<String>,
    versions: Arc<Mutex<Option<Versions>>>,
}

/// Runs until the starter says `stop` or is gone.
pub fn run(args: DevArgs) -> Result<std::convert::Infallible, String> {
    let local = LocalFiles::hold(args.build.input.as_deref());
    let (input, output) = stdio::take().map_err(|e| format!("cannot take the input: {e}"))?;
    let out = Lines::to(output)?;
    crate::style::by_a_thread();
    out.send(event(
        "hello",
        &[
            ("control", CONTROL.to_string()),
            ("velt", text(env!("CARGO_PKG_VERSION"))),
            (
                "commands",
                format!("{:?}", words::COMMANDS).replace(' ', ""),
            ),
        ],
    ));
    let (tell, heard) = std::sync::mpsc::channel();
    let over = Arc::new(AtomicBool::new(false));
    let (to, ends) = (tell.clone(), over.clone());
    let read = move || {
        words::read(input, |given| {
            if given == Input::Stop {
                ends.store(true, Ordering::SeqCst);
            }
            let _ = to.send(Heard::Input(given));
        })
    };
    (std::thread::Builder::new().name("velt-dev-input".into()))
        .spawn(read)
        .map_err(|e| format!("cannot start a thread: {e}"))?;
    let to = Mutex::new(tell.clone());
    let hosts = Handover::start(None, move |report| {
        if let Ok(to) = to.lock() {
            let _ = to.send(Heard::Host(report));
        }
    })?;
    interrupt::install();
    let env = vec![(crate::dev::SOCKET_ENV.into(), hosts.name().to_os_string())];
    let mut control = Control {
        args,
        out,
        env,
        hosts,
        heard,
        tell,
        waiting: VecDeque::new(),
        over,
        running: None,
        channel: None,
        leaving: vec![],
        done: vec![],
        left: false,
        build: None,
        next: None,
        local,
        said: None,
        versions: Arc::default(),
    };
    loop {
        if let Some(code) = interrupt::interrupted() {
            control.end(code);
        }
        let heard = match control.waiting.pop_front() {
            Some(heard) => Some(heard),
            None => match control.heard.recv_timeout(POLL) {
                Ok(heard) => Some(heard),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Err("nobody is heard".into()),
            },
        };
        for file in control.local.appeared() {
            control.say_local(&[], std::slice::from_ref(&file), Some(&later(&file)));
        }
        // The programs first: an answer may be of one that has ended since.
        control.look();
        if let Some(heard) = heard {
            control.take(heard);
        }
    }
}

impl Control {
    fn take(&mut self, heard: Heard) {
        match heard {
            Heard::Input(Input::Stop) => self.end(0),
            Heard::Input(Input::Bad(line, why)) => {
                let fields = [("line", text(&line)), ("message", text(&why))];
                self.out.send(event("bad", &fields));
            }
            Heard::Input(Input::Build(order)) => self.ask(order),
            Heard::Host(Report::Read(pid)) => {
                if self.is_new_host(pid) {
                    self.say_read();
                }
            }
            Heard::Host(Report::Built(built)) => self.built(built),
            // (No program is handed over under `--control`.)
            Heard::Host(Report::Told(..)) => {}
            Heard::Reloaded(answer) => self.reloaded(answer),
            Heard::Linked(linked) => self.linked(linked),
        }
    }

    /// A build is asked for: it takes the place of the one under way.
    fn ask(&mut self, order: Order) {
        let asked = Instant::now();
        match self.build.as_ref().map(|b| &b.worker) {
            None => return self.begin(order, asked),
            Some(Worker::Running | Worker::Linker) => {
                if let Some((before, _)) = self.next.replace((order, asked)) {
                    self.superseded(&before, false);
                }
                return;
            }
            Some(Worker::Host(_) | Worker::Ready(_)) => {}
        }
        if let Some(build) = self.build.take() {
            self.give_up(build);
        }
        self.begin(order, asked);
    }

    /// Ends a build whose code doesn't run yet.
    fn give_up(&mut self, build: Build) {
        match build.worker {
            Worker::Host(host) | Worker::Ready(Next::Host(host, _)) => host.kill(&self.hosts),
            Worker::Ready(Next::Exe(exe)) => self.retire(exe.output),
            Worker::Running | Worker::Linker => {}
        }
        self.superseded(&build.order, false);
    }

    fn superseded(&self, order: &Order, swapped: bool) {
        let fields = [
            ("id", order.id.to_string()),
            ("swapped", swapped.to_string()),
        ];
        self.out.send(event("superseded", &fields));
    }

    fn begin(&mut self, order: Order, since: Instant) {
        let fields = [("id", order.id.to_string())];
        self.out.send(event("building", &fields));
        let mut build = Build {
            order,
            since,
            worker: Worker::Linker,
            read: false,
            reason: None,
            replaces: false,
            lost: None,
        };
        let restart = build.order.restart;
        if restart == Restart::Never && self.left {
            self.build = Some(build);
            return self.needs_restart(LEFT);
        }
        if self.args.mode == DevMode::Exe {
            self.build = Some(build);
            return self.link();
        }
        let reloads = restart != Restart::Always && self.running.is_some();
        if let Some(channel) = self.channel.clone().filter(|_| reloads) {
            let tell = self.tell.clone();
            let ask = move || {
                // Which files changed since the last build is not known here.
                let _ = tell.send(Heard::Reloaded(request_reload(
                    &channel,
                    &[],
                    |_| {},
                    &mut None,
                )));
            };
            if std::thread::Builder::new().spawn(ask).is_ok() {
                build.worker = Worker::Running;
                self.build = Some(build);
                return;
            }
        }
        self.build = Some(build);
        match reloads {
            // Its host can't be asked: it has stopped answering before.
            true => self.restart(SILENT.into()),
            false => self.start_host(),
        }
    }

    /// The build under way goes on in a new host.
    fn start_host(&mut self) {
        let host = host_launch(&self.args, &self.env).and_then(|launch| Running::start(&launch));
        let Some(build) = &mut self.build else {
            return;
        };
        (build.read, build.lost) = (false, None);
        match host {
            Ok(host) => build.worker = Worker::Host(host),
            Err(why) => self.failed(&failure(&why)),
        }
    }

    fn link(&mut self) {
        let (args, env) = (self.args.clone(), self.env.clone());
        let (versions, tell) = (self.versions.clone(), self.tell.clone());
        let link = move || {
            let mut sess = Session::new();
            sess.verbose = args.build.verbose;
            let next = |exe: &std::path::Path| {
                if std::env::var(CRASH_ON_RELOAD_ENV).is_ok_and(|how| how == "panic") {
                    panic!("ICE: asked for by {CRASH_ON_RELOAD_ENV}");
                }
                let mut versions = versions.lock().unwrap_or_else(|e| e.into_inner());
                next_output(&mut versions, exe)
            };
            let linked = or_internal_error(|| build_exe(&args, &env, &mut sess, &mut vec![], next));
            crate::commands::report(&sess, args.build.verbose);
            let linked = linked.map_err(|(err, output)| {
                crate::commands::failure_code(&err);
                (super::diagnostics(&sess, &err), output)
            });
            let _ = tell.send(Heard::Linked(linked));
        };
        if let Err(e) = std::thread::Builder::new().spawn(link) {
            self.failed(&failure(&format!("cannot start a thread: {e}")));
        }
    }

    /// Is `pid` the host that builds? (Where the platform doesn't tell, it is taken for it.)
    fn is_new_host(&self, pid: Option<u32>) -> bool {
        match self.build.as_ref().map(|b| &b.worker) {
            Some(Worker::Host(host)) => pid.is_none_or(|pid| pid == host.id()),
            _ => false,
        }
    }

    /// Every file of the build under way is read.
    fn say_read(&mut self) {
        if let Some(build) = self.build.as_mut().filter(|b| !b.read) {
            build.read = true;
            let fields = [("id", build.order.id.to_string())];
            self.out.send(event("read", &fields));
        }
    }

    /// The build that takes the place of the one under way begins, if there is one; the other's end is
    /// said, and whether it `swapped` its code in.
    fn next_instead(&mut self, swapped: bool) -> bool {
        let Some((next, asked)) = self.next.take() else {
            return false;
        };
        if let Some(build) = self.build.take() {
            self.superseded(&build.order, swapped);
        }
        self.begin(next, asked);
        true
    }

    /// The running host answered. Where that build was superseded, its end is said and the next one
    /// begins.
    fn reloaded(&mut self, answer: std::io::Result<Reloaded>) {
        let took = matches!(answer, Ok(Reloaded::Swapped { .. })) && self.running.is_some();
        if self.next_instead(took) {
            return;
        }
        match answer {
            Ok(Reloaded::Swapped { functions, .. }) if took => {
                self.say_read();
                self.finish("swapped", &[("functions", functions.to_string())]);
                self.tell_people(&swapped(functions));
            }
            Ok(Reloaded::Failed { diagnostics, .. }) => {
                self.say_read();
                self.failed(&diagnostics);
            }
            Ok(Reloaded::Restart { reason, .. }) if self.running.is_some() => {
                self.restart(reason);
            }
            // The program has ended (`look` has said so), or it will be seen to.
            _ if self.running.is_none() => self.after_the_end(),
            _ => {
                self.channel = None;
                if let Some(build) = &mut self.build {
                    build.lost = Some(Instant::now());
                }
            }
        }
    }

    /// The build under way needs a restart, for `reason`.
    fn restart(&mut self, reason: String) {
        let Some(build) = &mut self.build else {
            return;
        };
        if build.order.restart == Restart::Never {
            return self.needs_restart(&reason);
        }
        build.reason = Some(reason);
        self.start_host();
    }

    /// The program ended by itself while the running host built: a new one starts, unless the
    /// program was left on purpose and its state is not to be given up.
    fn after_the_end(&mut self) {
        let Some(build) = &self.build else {
            return;
        };
        if self.left && build.order.restart == Restart::Never {
            return self.needs_restart(LEFT);
        }
        self.start_host();
    }

    fn needs_restart(&mut self, reason: &str) {
        self.say_read();
        self.finish("needs_restart", &[("reason", text(reason))]);
        self.tell_people(&format!("needs a restart ({reason})"));
    }

    fn built(&mut self, built: Built) {
        if !self.is_new_host(built.pid) {
            return;
        }
        self.say_read();
        let Some(build) = &mut self.build else {
            return;
        };
        let worker = std::mem::replace(&mut build.worker, Worker::Linker);
        let Worker::Host(host) = worker else {
            build.worker = worker;
            return;
        };
        if built.ok {
            build.worker = Worker::Ready(Next::Host(host, built.stream));
            return self.make_room();
        }
        self.done.push((host, Instant::now() + GRACE));
        self.failed(
            &built
                .diagnostics
                .unwrap_or_else(|| failure("the build failed")),
        );
    }

    fn linked(&mut self, linked: Result<Launch, (String, Option<PathBuf>)>) {
        if let Some((next, asked)) = self.next.take() {
            if let Some(build) = self.build.take() {
                self.superseded(&build.order, false);
            }
            self.retire(match linked {
                Ok(exe) => exe.output,
                Err((_, output)) => output,
            });
            return self.begin(next, asked);
        }
        self.say_read();
        let Some(build) = &mut self.build else {
            return;
        };
        match linked {
            Err((diagnostics, output)) => {
                self.retire(output);
                self.failed(&diagnostics);
            }
            Ok(exe)
                if build.order.restart == Restart::Never
                    && (self.left || self.running.is_some()) =>
            {
                let reason = match self.left {
                    true => LEFT,
                    false => "an executable of `--exe` takes no change while it runs",
                };
                self.retire(exe.output);
                self.needs_restart(reason);
            }
            Ok(exe) => {
                build.worker = Worker::Ready(Next::Exe(exe));
                self.make_room();
            }
        }
    }

    /// The new version is built: the one that runs is asked to end.
    fn make_room(&mut self) {
        self.channel = None;
        if let Some((mut old, _)) = self.running.take() {
            old.ask(&self.hosts);
            self.leaving.push((old, Instant::now() + GRACE));
            if let Some(build) = &mut self.build {
                build.replaces = true;
            }
        }
        self.start_ready();
    }

    /// Starts the version that is built once none before it runs: the one place where a program
    /// starts, and not after `stop` or the end of the input.
    fn start_ready(&mut self) {
        let ready = matches!(&self.build, Some(b) if matches!(b.worker, Worker::Ready(_)));
        if !ready || !self.leaving.is_empty() || self.over.load(Ordering::SeqCst) {
            return;
        }
        let Some(build) = &mut self.build else {
            return;
        };
        let worker = std::mem::replace(&mut build.worker, Worker::Linker);
        let running = match worker {
            Worker::Ready(Next::Host(host, stream)) => {
                // A host that can't receive it has ended, which is seen next.
                let _ = reply_go(&stream);
                self.channel = Some(Arc::new(stream));
                Ok(host)
            }
            Worker::Ready(Next::Exe(exe)) => Running::start(&exe).map_err(|why| (why, exe.output)),
            other => {
                build.worker = other;
                return;
            }
        };
        match running {
            Ok(program) => {
                let pid = ("pid", program.id().to_string());
                self.running = Some((program, Instant::now()));
                self.left = false;
                let (replaces, reason) = (build.replaces, build.reason.take());
                if !replaces {
                    self.finish("started", &[pid]);
                    return self.tell_people("started");
                }
                let reason = reason.unwrap_or_else(|| match self.args.mode {
                    DevMode::Exe => "a new executable".into(),
                    _ => "a restart was asked for".into(),
                });
                self.finish("restarted", &[pid, ("reason", text(&reason))]);
                self.tell_people(&format!("restarted ({reason})"));
            }
            Err((why, output)) => {
                self.retire(output);
                crate::style::error(&why);
                self.failed(&failure(&why));
            }
        }
    }

    fn failed(&mut self, diagnostics: &str) {
        let running = self.running.is_some();
        let fields = [
            ("diagnostics", diagnostics.to_string()),
            ("running", running.to_string()),
        ];
        self.finish("failed", &fields);
        self.tell_people(match running {
            true => "build failed (the previous version keeps running)",
            false => "build failed",
        });
    }

    /// The end of the build under way.
    fn finish(&mut self, name: &str, more: &[(&str, String)]) {
        if let Some(build) = self.build.take() {
            let ms = build.since.elapsed().as_millis();
            let mut fields = vec![("id", build.order.id.to_string()), ("ms", ms.to_string())];
            fields.extend_from_slice(more);
            self.say_in_force();
            self.out.send(event(name, &fields));
        }
    }

    fn tell_people(&self, what: &str) {
        crate::style::line(format_args!("velt dev: {what}"));
    }

    /// Looks after the processes: one that ended by itself, those asked to end, a new host that is
    /// gone.
    fn look(&mut self) {
        let ended = self.running.as_mut().and_then(|(r, _)| r.ended());
        if let (Some(status), Some((program, since))) =
            (ended, self.running.take_if(|_| ended.is_some()))
        {
            self.exited(program, since, status);
        }
        for list in [&mut self.leaving, &mut self.done] {
            let mut still = vec![];
            for (mut program, until) in std::mem::take(list) {
                if program.exited().is_none() && Instant::now() < until {
                    still.push((program, until));
                } else if let Some(output) = program.end(&self.hosts) {
                    let mut versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
                    versions.iter_mut().for_each(|v| v.retire(output.clone()));
                }
            }
            *list = still;
        }
        if let Ok(mut versions) = self.versions.try_lock() {
            versions
                .iter_mut()
                .filter(|v| v.pending())
                .for_each(Versions::sweep);
        }
        self.look_at_the_build();
        self.start_ready();
    }

    fn look_at_the_build(&mut self) {
        let Some(build) = &mut self.build else {
            return;
        };
        let late = build.lost.is_some_and(|lost| lost.elapsed() > LATE);
        match &mut build.worker {
            // What it reported may still be on its way.
            Worker::Host(host) => match host.exited() {
                Some(code) if late => self.failed(&failure(&format!(
                    "the new version exited with code {code} before it was ready"
                ))),
                Some(_) if build.lost.is_none() => build.lost = Some(Instant::now()),
                _ => {}
            },
            Worker::Running if build.lost.is_some() && self.running.is_none() => {
                if !self.next_instead(false) {
                    self.after_the_end();
                }
            }
            Worker::Running if late => {
                build.lost = None;
                if !self.next_instead(false) {
                    self.restart(SILENT.into());
                }
            }
            _ => {}
        }
    }

    /// The program ended by itself.
    fn exited(&mut self, program: Running, since: Instant, status: ExitStatus) {
        let (code, signal) = how(status);
        let fields = [
            ("pid", program.id().to_string()),
            ("code", code.map_or("null".into(), |c| c.to_string())),
            ("signal", signal.as_deref().map_or("null".into(), text)),
            ("ms", since.elapsed().as_millis().to_string()),
        ];
        self.out.send(event("exited", &fields));
        self.channel = None;
        let output = program.end(&self.hosts);
        self.retire(output);
        self.left = code == Some(0);
        let how = signal.unwrap_or_else(|| format!("code {}", code.unwrap_or_default()));
        self.tell_people(&format!("program exited with {how}"));
    }

    /// Deletes a finished version's executable, now or later.
    fn retire(&self, output: Option<PathBuf>) {
        let mut versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(versions), Some(output)) = (versions.as_mut(), output) {
            versions.retire(output);
        }
    }

    /// Ends the program and every build, then this process with `code`.
    fn end(&mut self, code: i32) -> ! {
        // Its code may have been taken in just now.
        let mut took = false;
        while let Some(heard) = (self.waiting.pop_front()).or_else(|| self.heard.try_recv().ok()) {
            match heard {
                Heard::Reloaded(Ok(Reloaded::Swapped { .. })) => took = self.running.is_some(),
                Heard::Input(Input::Build(order)) => self.superseded(&order, false),
                _ => {}
            }
        }
        match self.build.take() {
            Some(build) if took => self.superseded(&build.order, true),
            Some(build) => self.give_up(build),
            None => {}
        }
        if let Some((next, _)) = self.next.take() {
            self.superseded(&next, false);
        }
        if let Some((mut program, _)) = self.running.take() {
            program.ask(&self.hosts);
            self.leaving.push((program, Instant::now() + GRACE));
        }
        while !self.leaving.is_empty() {
            self.look();
            std::thread::sleep(Duration::from_millis(2));
        }
        for (host, _) in self.done.drain(..) {
            host.kill(&self.hosts);
        }
        // An executable may be locked for a moment after its process has ended (Windows).
        for _ in 0..50 {
            let versions = self.versions.lock().unwrap_or_else(|e| e.into_inner());
            if !versions.as_ref().is_some_and(Versions::pending) {
                break;
            }
            drop(versions);
            std::thread::sleep(POLL);
            self.look();
        }
        self.out.flush(Duration::from_millis(300));
        crate::style::flush();
        std::process::exit(code)
    }
}

/// What `build` gives, or its failure where the compiler has an internal error in it: a panic, whose
/// message is in the error output already.
fn or_internal_error<T>(
    build: impl FnOnce() -> Result<T, (BuildError, Option<PathBuf>)>,
) -> Result<T, (BuildError, Option<PathBuf>)> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)).unwrap_or_else(|panic| {
        let said = (panic.downcast_ref::<String>().map(String::as_str))
            .or_else(|| panic.downcast_ref::<&str>().copied());
        Err((BuildError::Ice(said.unwrap_or("a panic").into()), None))
    })
}

/// `message` as `check --json` lists a failure without a place.
fn failure(message: &str) -> String {
    super::diagnostics(&Session::new(), &BuildError::Failed(message.into()))
}

/// How a program ended: its exit code (Windows: as an unsigned number), or the name of the signal that
/// ended it.
fn how(status: ExitStatus) -> (Option<i64>, Option<String>) {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return (None, Some(signal_name(signal)));
    }
    let code = status.code().unwrap_or(-1);
    (
        Some(match cfg!(windows) {
            true => i64::from(code as u32),
            false => i64::from(code),
        }),
        None,
    )
}

#[cfg(unix)]
fn signal_name(signal: i32) -> String {
    let known = [
        (libc::SIGHUP, "SIGHUP"),
        (libc::SIGINT, "SIGINT"),
        (libc::SIGQUIT, "SIGQUIT"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGTRAP, "SIGTRAP"),
        (libc::SIGABRT, "SIGABRT"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGKILL, "SIGKILL"),
        (libc::SIGUSR1, "SIGUSR1"),
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGUSR2, "SIGUSR2"),
        (libc::SIGPIPE, "SIGPIPE"),
        (libc::SIGALRM, "SIGALRM"),
        (libc::SIGTERM, "SIGTERM"),
        (libc::SIGXCPU, "SIGXCPU"),
        (libc::SIGSYS, "SIGSYS"),
    ];
    let name = known.iter().find(|(s, _)| *s == signal);
    name.map_or_else(|| format!("SIG{signal}"), |(_, name)| name.to_string())
}

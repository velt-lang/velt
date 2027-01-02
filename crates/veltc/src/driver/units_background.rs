//! std's unit (velt_sema `units`), made in the background. No build or check waits for it: one
//! that would start from std's unit and finds none for its std is a whole-program build, and as the last thing
//! its command does it starts this velt again ([`start_wanted`]), detached and at the lowest
//! priority, to make the unit ([`make_std`]). A later build finds it. `velt cache warm` makes it
//! too; a toolchain carries the one of its own std (`units_key`). This is for an edited std and a
//! compiler run from its checkout.
//!
//! The same for the unit of std with the packages of a program ([`want_packages`],
//! [`make_packages`]), unless `VELT_UNITS_PACKAGES` is `off`: a check that
//! finds std's unit and none with its packages goes over std's, and has the other made. It is of
//! the packages' files and versions, so another version of one makes another unit.
//!
//! **One at a time.** Whoever makes a unit holds a lock of the system's on [`LOCK`] in the units'
//! directory, which goes with the process however it ends; who doesn't get it ends at once.
//!
//! **Once per unit.** Before it starts, a [`Mark`] is made in the units' directory, by creating a
//! file that must not be there: of ten commands in a row, or at once, one starts something. Its
//! name is of this compiler and std, so another velt or an edit starts anew. A mark says
//! *started* for as long as making a unit may take, so a maker that was killed, or a machine
//! switched off, is tried again soon ([`Mark::ended`]); or, for a day, that the unit could not be made. A maker that
//! ends without the unit and with nothing known against it (the toolchain's directory was replaced
//! while it read std) says that it *failed*, and the next command starts one more; that one's mark
//! stands as if it still worked, so one that fails each time isn't started by every command.
//!
//! **What is left behind.** A unit is written beside its place and renamed, so it is there whole or
//! not at all. Files of makers that were killed are removed by a later one ([`super::units_dir`]).
//!
//! Not in CI, nor with `VELT_CACHE_WARM=off` or `VELT_UNITS=off`, nor on a machine without the
//! memory for it ([`super::units_memory`]) or on its battery ([`super::units_power`]); and not in a cache `VELT_BUILD_CACHE` names, which
//! tests make for themselves by the dozen, unless `VELT_CACHE_WARM` is `on`.

use std::ffi::OsString;
use std::fs::TryLockError;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use velt_sema::{units_say, RefusedPackages};

/// What a maker holds while it works, in the units' directory.
const LOCK: &str = "making.lock";

/// A maker ends itself after this long.
pub(crate) const TIME_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How long a mark that says a maker was started keeps others from starting: it has ended by then.
const STARTED_FOR: Duration = Duration::from_secs(10 * 60);

/// How long a maker has to take the lock: one whose mark is older and who holds none has ended.
const TAKES_THE_LOCK: Duration = Duration::from_secs(30);

/// How long one does whose maker reached its time limit: a machine this slow isn't kept busy.
const SLOW_FOR: Duration = Duration::from_secs(60 * 60);

/// How long where that happened twice: it says nothing of the packages.
const SLOW_TWICE_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long a mark that says the unit could not be made does, where that says nothing of the packages in it.
pub(super) const REFUSED_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a mark is kept that no command met. One that says what the packages are ([`NEVER`]) stands as long as it is
/// there: its name is of this velt and the packages' contents.
pub(super) const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// A unit this command lacked.
struct Wanted {
    mark: Mark,
    key: u64,
    what: Lacks,
    /// The arguments of the velt that makes it.
    args: Vec<OsString>,
}

/// The last one, for [`start_wanted`].
static WANTED: Mutex<Option<Wanted>> = Mutex::new(None);

/// What a build found missing of std's unit.
pub(super) enum Lacks {
    /// The facts kept with it, which are there last: nothing says that there is one.
    Facts,
    /// The unit those facts are of, or it doesn't load.
    Unit(velt_sema::MissedUnit),
}

/// This build would have started from std's unit: there is none for the key `key` of its std
/// (`units_key`).
pub(super) fn want_std(key: Option<u64>, what: Lacks) {
    let (Some(dir), Some(key)) = (super::all_std::units_dir(), key) else {
        return;
    };
    // The one that makes it works in another directory.
    let mark = Mark(vpm::relpath::absolute(&dir).join(format!("{key:016x}.mark")));
    let args = vec![
        "cache".into(),
        "make-std-unit".into(),
        "--mark".into(),
        mark.0.clone().into_os_string(),
    ];
    *wanted() = Some(Wanted {
        mark,
        key,
        what,
        args,
    });
}

/// This build would have started from the unit `missed`, of std and the packages of the program
/// `input`: it went over std's unit, and the packages were checked with the program. Makes nothing
/// where the packages are not to be in a unit (`velt_sema::units_packages_asked`).
pub(super) fn want_packages(input: &Path, missed: velt_sema::MissedUnit) {
    let Some(dir) = super::all_std::units_dir() else {
        return;
    };
    let dir = vpm::relpath::absolute(&dir);
    let mark = Mark(dir.join(format!("{}.mark", missed.name())));
    let args = vec![
        "cache".into(),
        "make-packages-unit".into(),
        "--mark".into(),
        mark.0.clone().into_os_string(),
        "--program".into(),
        vpm::relpath::absolute(input).into_os_string(),
    ];
    // With no unit of std there is no check over one, which finds this one missing: one of the two
    // is wanted at most.
    *wanted() = Some(Wanted {
        mark,
        key: 0,
        what: Lacks::Unit(missed),
        args,
    });
}

fn wanted() -> std::sync::MutexGuard<'static, Option<Wanted>> {
    WANTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts making the unit this command lacked, if there is one to make. The last thing a command
/// does, or the last before it runs the program it built: it waits for nothing.
pub(crate) fn start_wanted() {
    let Some(unit) = wanted().take() else { return };
    match start(&unit) {
        Ok(()) => units_say(format_args!("making the unit in the background")),
        Err(why) => units_say(format_args!(
            "the unit is not made in the background: {why}"
        )),
    }
}

/// May this velt start another in the background, for a unit or for packages (`commands::warm_packages`)?
/// Else why not.
pub(crate) fn may_start() -> Result<(), String> {
    // It makes what is missing itself when its turn comes, and would only wait for another that does.
    if crate::build_cache::in_background() {
        return Err("this velt works in the background itself".into());
    }
    if !crate::commands::warm::wanted_in_background() {
        return Err("$CI is set, or $VELT_CACHE_WARM is off".into());
    }
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let asked = set("VELT_CACHE_WARM").is_some_and(|v| v.trim().eq_ignore_ascii_case("on"));
    if !asked && set("VELT_BUILD_CACHE").is_some() {
        return Err("$VELT_BUILD_CACHE is set, and $VELT_CACHE_WARM is not `on`".into());
    }
    super::units_memory::enough()?;
    match asked {
        true => Ok(()),
        false => super::units_power::on_mains(),
    }
}

fn start(unit: &Wanted) -> Result<(), String> {
    may_start()?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let dir = unit.mark.dir()?;
    // The build cache knows its own directories by their names.
    if let Some(root) = crate::build_cache::root().filter(|_| super::units_dir::is_own(dir)) {
        let cache = crate::build_cache::with_limit(&root, u64::MAX);
        let _ = cache.own_dir_for_write("std-unit");
    }
    let _ = std::fs::create_dir_all(dir);
    unit.mark.start()?;
    // Another command's maker takes its mark away when the unit is there: this one looked before.
    let made = match &unit.what {
        Lacks::Facts => velt_sema::units_std_modules(unit.key).is_some(),
        Lacks::Unit(missed) => missed.is_written(),
    };
    if made {
        unit.mark.remove();
        return Err("another velt made it meanwhile".into());
    }
    let mut cmd = Command::new(exe);
    // With `VELT_UNITS=2` no packages go into the unit unless that is said, and this command may go by
    // the default (velt_sema `units::at`).
    let packages = std::env::var("VELT_UNITS_PACKAGES")
        .ok()
        .filter(|v| !v.is_empty());
    let packages = packages.unwrap_or_else(|| "1".into());
    cmd.args(&unit.args)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_PACKAGES", packages)
        .env("VELT_UNITS_DISK", dir)
        .env("VELT_UNITS_MAKE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let jobs = std::env::var_os("VELT_JOBS");
    crate::commands::warm::half_the_cores(&mut cmd, jobs.as_deref());
    crate::commands::warm::work_in(&mut cmd, dir);
    let started = crate::commands::warm::spawn_detached(&mut cmd);
    started.map(drop).map_err(|e| {
        unit.mark.remove();
        format!("cannot start it: {e}")
    })
}

/// `velt cache make-std-unit --mark <file>`: make std's unit in the directory of `mark`, by a check of a
/// program that asks nothing of std, with the environment [`start`] gave. Says nothing: nobody reads
/// it.
pub(crate) fn make_std(mark: &Path) -> Result<(), String> {
    let mark = Mark(mark.to_path_buf());
    let dir = mark.dir()?.to_path_buf();
    make(&mark, || {
        let of_program = crate::commands::warm::unit_program(&dir)?;
        let made = check(&of_program.join("main.velt"), None);
        let _ = std::fs::remove_dir_all(&of_program);
        Ok(match (made, velt_sema::have_unit()) {
            (true, true) => Made::Yes,
            (true, false) => Made::No("its unit could not be written".into()),
            (false, _) => Made::Later(Some("std's check failed".into())),
        })
    })
}

/// `velt cache make-packages-unit --mark <file> --program <file>`: make the unit of std and the packages
/// of `program`, by a check of it, with the environment [`start`] gave. A program with errors makes
/// it too, as its packages are checked first. What is found is of the program as it is now: a command that saw it with
/// other packages, or others' contents, has its mark taken away. It is refused for good for what a package is, and for a day for what
/// the program is; else (a program that can't be loaded now, a full disk) a later command tries again once the
/// mark is old.
pub(crate) fn make_packages(mark: &Path, program: &Path) -> Result<(), String> {
    let unit = mark.with_extension("unit");
    let mark = Mark(mark.to_path_buf());
    // Not the program itself, whose generators the command that lacked the unit has run.
    velt_sema::make_only_with_packages();
    make(&mark, || {
        check(program, None);
        // One that was there and doesn't load is none.
        let made = velt_sema::have_packages_unit() && unit.is_file();
        match (made, velt_sema::refused_packages()) {
            (true, _) => Ok(Made::Yes),
            // The unit is of what the files hold now: a package was edited since the command that
            // lacked this one. What they held then may come back, and has it made then.
            _ if velt_sema::have_packages_unit() || makes_another(&unit) => Ok(Made::Another),
            // Something only the program can answer: a check says it again each time.
            (false, Some(RefusedPackages::ForTheProgram(why))) => Ok(Made::No(why)),
            (false, Some(RefusedPackages::ForThem(why))) => Ok(Made::Never(why)),
            // Nothing is known against the packages: the program has errors, the disk is full.
            (false, None) => Ok(Made::Later(None)),
        }
    })
}

/// Does this process make another unit with packages than that of `file`, its mark or the unit itself?
fn makes_another(file: &Path) -> bool {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    velt_sema::makes_another(&name)
}

/// Does the mark of the unit `missed` say that it can't be made?
pub(super) fn is_refused(missed: &velt_sema::MissedUnit) -> bool {
    let Some(dir) = super::all_std::units_dir() else {
        return false;
    };
    let mark = Mark(dir.join(format!("{}.mark", missed.name())));
    mark.starts_with(NEVER) || mark.starts_with(REFUSED)
}

/// How the making of a unit ended.
enum Made {
    Yes,
    /// The unit of other contents, which the packages' files have by now.
    Another,
    /// It can't be made, and why.
    No(String),
    /// Nor ever, for what is in it.
    Never(String),
    /// It may be, another time; not when that fails too, where it says why.
    Later(Option<String>),
}

/// Checks `program`, making the unit it lacks. In this process: the time limit ends all of it.
fn check(program: &Path, target: Option<&str>) -> bool {
    let args = crate::cli::CheckArgs {
        input: Some(program.to_path_buf()),
        target: target.map(str::to_string),
        ..crate::cli::CheckArgs::default()
    };
    crate::commands::check::check_command(&args) == std::process::ExitCode::SUCCESS
}

/// Makes a unit by `f`, which says whether it is there then: alone, within the time limit, and with
/// the mark that says how it ended.
fn make(mark: &Mark, f: impl FnOnce() -> Result<Made, String>) -> Result<(), String> {
    let dir = mark.dir()?;
    let file = std::fs::File::create(dir.join(LOCK))
        .map_err(|e| format!("cannot create a lock in `{}`: {e}", dir.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        // Another unit is being made: this one is started by a later command.
        Err(TryLockError::WouldBlock) => {
            mark.remove();
            return Ok(());
        }
        // A file system without locks (some network homes): no maker would know of another, and each
        // command would start one that ends here.
        Err(TryLockError::Error(e)) => {
            mark.refuse(&format!("the directory can't be locked: {e}"));
            return Ok(());
        }
    }
    let slow = mark.clone();
    std::thread::spawn(move || {
        std::thread::sleep(TIME_LIMIT);
        // The machine is busy or slow: tried again later.
        const WHY: &str = "it took more than five minutes";
        match slow.starts_with(AFTER_SLOW) {
            _ if makes_another(&slow.0) => slow.remove(),
            true => slow.write(SLOW_TWICE, WHY),
            false => slow.write(SLOW, WHY),
        }
        std::process::exit(1);
    });
    let made = f();
    match &made {
        Ok(Made::Yes | Made::Another) => mark.remove(),
        Ok(Made::No(why)) | Err(why) => mark.refuse(why),
        Ok(Made::Never(why)) => mark.write(NEVER, why),
        Ok(Made::Later(why)) => match (mark.is_second(), why) {
            (false, _) => mark.write(FAILED, "another time"),
            (true, Some(why)) => mark.refuse(why),
            (true, None) => {}
        },
    }
    // One `VELT_UNITS_DISK` named is its owner's to clean.
    if super::units_dir::is_own(dir) {
        super::units_dir::keep_newest(dir);
    }
    drop(file);
    made.map(drop)
}

/// The lock of whoever makes a unit in `dir`, once nobody else has it; `None` where there can be
/// none.
pub(crate) fn lock(dir: &Path) -> Option<std::fs::File> {
    std::fs::create_dir_all(dir).ok()?;
    let file = std::fs::File::create(dir.join(LOCK)).ok()?;
    if matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
        eprintln!("velt: another velt makes a unit of the standard library: waiting for it");
        file.lock().ok()?;
    }
    Some(file)
}

/// The file in the units' directory that says a unit is being made, or can't be.
#[derive(Clone)]
struct Mark(PathBuf);

/// What a [`Mark`] is found to be.
enum Found {
    None,
    /// It says why nothing starts.
    Stands(String),
    Old,
    /// A maker failed for what may have been that once.
    Failed,
    /// One took too long, a while ago.
    WasSlow,
    /// A maker ended without a word, and the next one is this of the [`TRIES`].
    Ended(&'static str),
}

/// How the text of a mark begins that says the unit could not be made.
const REFUSED: &str = "refused";

/// The same where it never can.
const NEVER: &str = "never";

/// The same where it took too long.
const SLOW: &str = "slow";

/// The same for the maker after that one.
const SLOW_TWICE: &str = "slow twice";

/// The same where nothing is known against the unit.
const FAILED: &str = "failed";

/// How the mark of a maker begins that is started after one that [`FAILED`].
const AGAIN: &str = "started again";

/// The same after one that took too long ([`SLOW`]): when this one does too, the next one waits longer.
const AFTER_SLOW: &str = "started after a slow one";

/// How the marks of the makers begin that are started one after the other when each ended without a word:
/// killed, the machine switched off. After the last one the mark stands for its time ([`STARTED_FOR`]).
const TRIES: [&str; 3] = ["started", "started 2", "started 3"];

const STARTED: &str = "another velt was started for it";

impl Mark {
    fn dir(&self) -> Result<&Path, String> {
        (self.0.parent()).ok_or_else(|| format!("`{}` is in no directory", self.0.display()))
    }

    /// Makes the mark for a maker about to start, unless one stands.
    fn start(&self) -> Result<(), String> {
        let found = self.found();
        let how = match found {
            Found::Failed => AGAIN,
            Found::WasSlow => AFTER_SLOW,
            Found::Ended(next) => next,
            _ => TRIES[0],
        };
        match found {
            Found::Stands(why) => return Err(why),
            // When two find it old, the second may take away the mark the first made: then both
            // start, and the lock lets one work.
            Found::Old | Found::Failed | Found::WasSlow | Found::Ended(_) => self.remove(),
            Found::None => {}
        }
        let text = format!("{how}\n{}\n", crate::commands::version::version_line());
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.0);
        match file.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(STARTED.into()),
            Err(e) => Err(format!("cannot write `{}`: {e}", self.0.display())),
        }
    }

    fn found(&self) -> Found {
        let Ok(modified) = std::fs::metadata(&self.0).and_then(|m| m.modified()) else {
            return Found::None;
        };
        // A time in the future (the clock was set back) is no age.
        let Ok(age) = modified.elapsed() else {
            return Found::Old;
        };
        let text = std::fs::read_to_string(&self.0).unwrap_or_default();
        if text.starts_with(NEVER) {
            // It is in use: its time says so, by the day.
            if age > REFUSED_FOR {
                let file = std::fs::File::options().write(true).open(&self.0);
                let _ = file.and_then(|f| f.set_modified(std::time::SystemTime::now()));
            }
            let why = text.lines().nth(2).unwrap_or("no reason is noted");
            return Found::Stands(format!("it can't be made of these packages: {why}"));
        }
        match text.starts_with(REFUSED) {
            true if age < REFUSED_FOR => {
                let why = text.lines().nth(2).unwrap_or("no reason is noted");
                let tried = "it could not be made when that was tried within the last day";
                Found::Stands(format!("{tried}: {why}"))
            }
            false if text.starts_with(SLOW_TWICE) => match age < SLOW_TWICE_FOR {
                true => Found::Stands("making it took too long twice within the last week".into()),
                false => Found::WasSlow,
            },
            false if text.starts_with(SLOW) => match age < SLOW_FOR {
                true => Found::Stands("making it took too long within the last hour".into()),
                false => Found::WasSlow,
            },
            false if age < STARTED_FOR => match text.starts_with(FAILED) {
                true => Found::Failed,
                false => match self.ended(&text, age) {
                    Some(next) => Found::Ended(next),
                    None => Found::Stands(STARTED.into()),
                },
            },
            _ => Found::Old,
        }
    }

    /// The first line of the next maker's mark, when the one that this mark, `text`, is of has ended
    /// without a word and wasn't the last of the [`TRIES`]. The system takes the lock back however a
    /// maker ends.
    fn ended(&self, text: &str, age: Duration) -> Option<&'static str> {
        let tried = TRIES.iter().position(|t| text.lines().next() == Some(t))?;
        let next = TRIES.get(tried + 1)?;
        if age < TAKES_THE_LOCK {
            return None;
        }
        match std::fs::File::open(self.dir().ok()?.join(LOCK)) {
            Ok(lock) => lock.try_lock().is_ok().then_some(*next),
            Err(e) => (e.kind() == std::io::ErrorKind::NotFound).then_some(*next),
        }
    }

    /// Was this maker started after one that failed?
    fn is_second(&self) -> bool {
        self.starts_with(AGAIN)
    }

    fn starts_with(&self, how: &str) -> bool {
        std::fs::read_to_string(&self.0).is_ok_and(|t| t.starts_with(how))
    }

    /// Says that the unit could not be made and `why`, in the mark that stands. One that is gone (the cache was
    /// cleaned meanwhile, with what the maker worked on) stays gone: the next command tries again.
    fn refuse(&self, why: &str) {
        self.write(REFUSED, why);
    }

    /// How it ended (its first line) and `why`, in the mark that stands.
    fn write(&self, how: &str, why: &str) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&self.0);
        let version = crate::commands::version::version_line();
        let why = why.replace(['\n', '\r'], " ");
        let text = format!("{how}\n{version}\n{why}\n");
        let _ = file.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
    }

    fn remove(&self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aged(mark: &Mark, by: Duration) {
        let file = std::fs::File::options().write(true).open(&mark.0).unwrap();
        file.set_modified(std::time::SystemTime::now() - by)
            .unwrap();
    }

    #[test]
    fn a_mark_stands_for_its_time_and_no_longer() {
        let dir = tempfile::tempdir().unwrap();
        let mark = Mark(dir.path().join("a.mark"));
        assert_eq!(mark.start(), Ok(()));
        assert_eq!(mark.start(), Err(STARTED.to_string()));
        // The maker was killed, or the machine switched off: nothing waits for it for long.
        aged(&mark, STARTED_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        mark.refuse("two\nlines");
        aged(&mark, STARTED_FOR + Duration::from_secs(1));
        assert!(mark
            .start()
            .is_err_and(|e| e.ends_with("last day: two lines")));
        aged(&mark, REFUSED_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        mark.write(SLOW, "why");
        aged(&mark, STARTED_FOR + Duration::from_secs(1));
        assert!(mark.start().is_err_and(|e| e.ends_with("last hour")));
        aged(&mark, SLOW_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        assert!(mark.starts_with(AFTER_SLOW));
        // Twice says nothing of the packages either.
        mark.write(SLOW_TWICE, "why");
        aged(&mark, REFUSED_FOR * 2);
        assert!(mark.start().is_err_and(|e| e.ends_with("last week")));
        aged(&mark, SLOW_TWICE_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        // What the packages are stays so, and the mark in use is a new one again.
        mark.write(NEVER, "why");
        aged(&mark, KEPT_FOR * 2);
        assert!(mark.start().is_err_and(|e| e.ends_with("packages: why")));
        let now = std::fs::metadata(&mark.0).unwrap().modified().unwrap();
        assert!(now.elapsed().unwrap() < REFUSED_FOR);
        // Cleaned away while the maker worked: a maker that fails then leaves none.
        mark.remove();
        mark.refuse("late");
        assert_eq!(mark.start(), Ok(()));
        // One that failed is started once more at once, then not until that mark is old.
        assert!(!mark.is_second());
        mark.write(FAILED, "another time");
        assert_eq!(mark.start(), Ok(()));
        assert!(mark.is_second());
        assert_eq!(mark.start(), Err(STARTED.to_string()));
        aged(&mark, STARTED_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        assert!(!mark.is_second());
        // Another unit has a mark of its own.
        assert_eq!(Mark(dir.path().join("b.mark")).start(), Ok(()));
    }

    /// A maker that was killed holds no lock: the next command starts another, three in all, and one that
    /// works is left alone.
    #[test]
    fn a_maker_that_ended_without_a_word_is_followed_by_two_more() {
        let dir = tempfile::tempdir().unwrap();
        let mark = Mark(dir.path().join("a.mark"));
        let stands = Err(STARTED.to_string());
        let old = TAKES_THE_LOCK + Duration::from_secs(1);
        assert_eq!(mark.start(), Ok(()));
        // It may not have taken the lock yet.
        assert_eq!(mark.start(), stands);
        let lock = std::fs::File::create(dir.path().join(LOCK)).unwrap();
        lock.lock().unwrap();
        aged(&mark, old);
        assert_eq!(mark.start(), stands);
        drop(lock);
        assert_eq!(mark.start(), Ok(()));
        assert_eq!(mark.start(), stands);
        // Without the file of the lock nobody holds it.
        std::fs::remove_file(dir.path().join(LOCK)).unwrap();
        aged(&mark, old);
        assert_eq!(mark.start(), Ok(()));
        aged(&mark, old);
        assert_eq!(mark.start(), stands);
        aged(&mark, STARTED_FOR + Duration::from_secs(1));
        assert_eq!(mark.start(), Ok(()));
        aged(&mark, old);
        assert_eq!(mark.start(), Ok(()));
        // The one after a maker that failed is the last at once.
        mark.write(FAILED, "another time");
        assert_eq!(mark.start(), Ok(()));
        aged(&mark, old);
        assert_eq!(mark.start(), stands);
    }

    /// Of many commands at once, one starts a maker.
    #[test]
    fn one_of_many_makes_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let mark = Mark(dir.path().join("a.mark"));
        let gate = std::sync::Barrier::new(10);
        let started = std::thread::scope(|s| {
            let start = || {
                gate.wait();
                mark.start().is_ok()
            };
            let all: Vec<_> = (0..10).map(|_| s.spawn(start)).collect();
            (all.into_iter()).fold(0, |n, t| n + usize::from(t.join().unwrap()))
        });
        assert_eq!(started, 1);
    }

    /// Where nothing can be written, nothing is started, and the command says why if asked.
    #[test]
    fn no_mark_can_be_made_where_nothing_can_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let mark = Mark(file.join("a.mark"));
        assert!(mark.start().is_err_and(|e| e.contains("cannot write")));
    }
}

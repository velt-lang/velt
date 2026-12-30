//! The answer of a `velt check` kept for the next one: run again with nothing changed it prints
//! the same text, or the same `--json`, and exits with the same code without loading the program.
//!
//! What tells that nothing changed is a build's stamp (`driver/stamp.rs`): every file the check
//! read, what its imports looked at, the manifests and the lockfile, and what its generators and
//! its C headers read. (A check by std's unit, `driver/units_key.rs`, loads every file of std, as
//! stubs.) The key has, besides a build's options, what the check was asked: the modules it found
//! in the package, found anew each time, the working directory, which the paths it prints go from,
//! and whether each stream is colored.
//!
//! The answer lies in the build cache, one per question, the last one only, and only that of a check
//! that took a while ([`WORTH`]) and isn't of a [`SMALL`] file alone. A second time it lies there for other
//! checkouts of the program ([`elsewhere`]).
//!
//! In doubt a check runs. It keeps nothing when it ends in anything but diagnostics, and nothing
//! where its inputs aren't all known:
//! - with errors, a program with generated code: `generate::check` gives no inputs then;
//! - with anything a generator reported: it may have failed for want of something outside the
//!   program;
//! - a program whose packages have C libraries: a header's search isn't the compiler's own files,
//!   so the directories looked in (`CPATH` and the like, their order, and that a header of the same
//!   name isn't in an earlier one) aren't in the key; keeping them is a step of its own (#7066);
//! - a project whose manifest, lockfile or workspace file changed at or near the run's start: the
//!   graph was resolved before the stamp was made, so one changed in between would be stamped
//!   against the graph read from what it was before; the next run, when the file is settled, keeps
//!   it ([`project_settled`]).
//!
//! `--fix`, `--perf`, the package's lints, `--ts-compat`, `--std`, `--verbose` and
//! `--no-generators` run as they do without this, and so does a check with a `VELT_*` variable that
//! isn't known to leave the answer alone ([`QUIET_ENV`]).
//!
//! A file changed to other content of the same length with its modification time put back to the
//! one a check recorded is taken as unchanged, as a build's stamp takes it (`stamp::file_unchanged`):
//! the answer may be the one from before the change. An ordinary edit moves the time, so this needs
//! the time set back by hand; it is the limit every modification-time stamp has.

use std::time::{Duration, SystemTime};

use velt_build_cache::{Key, KeyHasher};
use vpm::probe::{content_hash, Seen};

mod elsewhere;

use elsewhere::Elsewhere;

use crate::backend::Backend;
use crate::cli::CheckArgs;
use crate::driver::{stamp, BuildOptions, CheckScope, Session};
use crate::style::{enabled, Stream};

/// The kind of the build cache's entries, and what one starts with.
const KIND: &str = "check";
const HEADER: &str = "velt-check-answer 1";

/// The least time a check takes whose answer is kept: a quicker one is made again in less than
/// keeping it is worth (hello world: 0.09 s, and 5% more instructions to keep it).
const WORTH: Duration = Duration::from_millis(200);

/// A file in no package that is smaller than this many bytes is checked without noting what is read,
/// which is 2% of hello world's check.
const SMALL: u64 = 2048;

/// `always`: every answer is kept, however quick or small what it is of (for tests). `compare`: that too, and
/// a program with a kept answer is checked all the same; another answer is an internal error.
const KEEP_ENV: &str = "VELT_CHECK_KEEP";

fn keeps_all() -> bool {
    std::env::var(KEEP_ENV).is_ok_and(|v| v == "always" || v == "compare")
}

/// Is a kept answer only compared with the one of a check?
pub(super) fn compares() -> bool {
    std::env::var(KEEP_ENV).is_ok_and(|v| v == "compare")
}

/// The `VELT_*` variables a check whose answer is kept may run with, besides those that say which velt
/// runs ([`stamp::CHOOSES_VELT`]); the key has their values.
/// Others ask for something to be printed or tried, which a kept answer would leave out.
const QUIET_ENV: &[&str] = &[
    "VELT_BUILD_CACHE",
    "VELT_BUILD_CACHE_SIZE",
    KEEP_ENV,
    "VELT_CLI",
    "VELT_HOME",
    "VELT_JOBS",
    "VELT_REGISTRY",
    "VELT_STD",
    "VELT_SUPPORT_LIB",
    "VELT_UNITS",
    "VELT_UNITS_DISK",
    "VELT_UNITS_PACKAGES",
    "VELT_UNITS_RELEASE",
    "VELT_UNITS_SAY",
    "VELT_ZIG",
];

/// What a check printed, and its exit code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Answer {
    pub out: String,
    pub err: String,
    pub code: u8,
}

impl Answer {
    pub fn print(&self) {
        eprint!("{}", self.err);
        print!("{}", self.out);
    }
}

/// A question an answer may be kept for.
pub(super) struct Asked {
    key: Key,
    elsewhere: Option<Elsewhere>,
}

/// What is asked.
struct Question<'a> {
    args: &'a CheckArgs,
    opts: &'a BuildOptions,
    scope: &'a CheckScope,
    dir: std::path::PathBuf,
}

impl Question<'_> {
    /// Adds all but where the program lies to `h`, each text as `said` gives it.
    fn add_to(&self, h: &mut KeyHasher, said: &dyn Fn(String) -> String) {
        let input = vpm::relpath::absolute(&self.opts.input);
        let options =
            stamp::options_key_at(self.opts, Backend::Cranelift, &said(format!("{input:?}")));
        h.part(&options.0);
        let colored = (enabled(Stream::Stdout), enabled(Stream::Stderr));
        let (args, dir, scope) = (self.args, &self.dir, self.scope);
        h.part(said(format!("{args:?} {dir:?} {colored:?} {scope:?}")).as_bytes());
        // Where std is, when nothing names it, is asked of the executable, which the options' key has.
        h.part(format!("{:?}", velt_loader::std_root()).as_bytes());
    }
}

/// May an answer to `args` be kept at all?
pub(super) fn applies(args: &CheckArgs) -> bool {
    let CheckArgs {
        input: _,
        json: _,
        perf,
        deps,
        ts_compat,
        std,
        fix,
        locked: _,
        no_generators,
        target: _,
        verbose,
    } = args;
    let plain = !perf && !deps && ts_compat.is_none() && !std && fix.is_none();
    plain && !no_generators && !verbose && stamp::enabled() && quiet_env()
}

fn quiet_env() -> bool {
    std::env::vars_os().all(|(name, _)| {
        let name = name.to_string_lossy();
        let quiet = |names: &[&str]| names.contains(&name.as_ref());
        !name.starts_with("VELT_") || quiet(QUIET_ENV) || quiet(stamp::CHOOSES_VELT)
    })
}

/// What `args`, resolved to `opts` and `scope`, asks.
pub(super) fn asked(args: &CheckArgs, opts: &BuildOptions, scope: &CheckScope) -> Option<Asked> {
    crate::build_cache::cache()?;
    let small = || std::fs::metadata(&opts.input).is_ok_and(|m| m.len() < SMALL);
    if opts.packages.is_none() && !keeps_all() && small() {
        return None;
    }
    let question = Question {
        args,
        opts,
        scope,
        dir: std::env::current_dir().ok()?,
    };
    let mut h = KeyHasher::new();
    h.part(HEADER.as_bytes());
    question.add_to(&mut h, &|text| text);
    Some(Asked {
        key: h.finish(),
        elsewhere: Elsewhere::of(&question),
    })
}

impl Asked {
    /// The kept answer, when nothing it was made of changed: the one of this place, else one of a check
    /// elsewhere that read the same.
    pub fn kept(&self) -> Option<Answer> {
        let own = || self.kept_here();
        let cache = crate::build_cache::cache()?;
        own().or_else(|| self.elsewhere.as_ref()?.kept(cache, &self.key))
    }

    fn kept_here(&self) -> Option<Answer> {
        let entry = crate::build_cache::cache()?.get_key(KIND, &self.key)?;
        let (text, answer) = parse(&entry)?;
        // Every time in the text is of a file settled when it was read (`vpm::probe`).
        stamp::check(text, &self.key, Some(u128::MAX))?;
        Some(answer)
    }

    /// Keep `answer`, the result of a check of `opts` that began at `began` and read what `sess` and
    /// `seen` say (`project` the manifests, lockfile and workspace it read), if all it was made of is
    /// known (module docs) and no project file changed near the start.
    pub fn keep(
        &self,
        (sess, seen): (&Session, &Seen),
        opts: &BuildOptions,
        (began, project): (SystemTime, &Seen),
        answer: &Answer,
    ) {
        let quick = began.elapsed().is_ok_and(|took| took < WORTH);
        if quick && !keeps_all() {
            return;
        }
        if !project_settled(project, began) {
            return;
        }
        let Some(cache) = crate::build_cache::cache().filter(|_| inputs_known(sess, opts)) else {
            return;
        };
        let text = stamp::check_text(&self.key, &sess.sm, seen, &sess.generator_inputs);
        cache.replace_key(KIND, &self.key, &render(&text, answer));
        if let Some(elsewhere) = &self.elsewhere {
            elsewhere.keep(cache, &text, answer);
        }
    }
}

/// Were the project files (manifests, lockfile, workspace) all settled before the run began: each
/// read's modification time older than `began` by the build cache's margin? One changed at or after
/// the start may have changed between resolve() reading it and here, with the graph then built from
/// what it was before, so the answer isn't kept; the next run, when it is settled, keeps it. (A file
/// replaced by one with an older time, `mv`, is the limit a modification-time stamp has.)
fn project_settled(project: &Seen, began: SystemTime) -> bool {
    /// FAT's 2 s, the coarsest time a file system keeps (`vpm::probe::is_settled`).
    const MARGIN: u128 = 2_000_000_000;
    let Ok(began) = began.duration_since(SystemTime::UNIX_EPOCH) else {
        return false;
    };
    let began = began.as_nanos();
    (project.read.values()).all(|r| r.stat.is_some_and(|(_, time)| time + MARGIN < began))
}

/// Are the inputs of a check of `opts` that ended with `sess`'s diagnostics all known (module docs)?
fn inputs_known(sess: &Session, opts: &BuildOptions) -> bool {
    // A C library's headers are searched by the compiler, not read through `vpm::probe`, and the
    // search paths aren't in the key, so a header reached through one could change unseen: a program
    // with C libraries keeps nothing until that search is in the key (#7066).
    let c_libraries = (opts.packages.iter())
        .flat_map(|g| g.packages())
        .any(|p| !p.c_libraries.is_empty());
    let errors = sess.diagnostics.iter().any(|d| d.is_error());
    let generated = errors && sess.declares_generated || !sess.generator_reports.is_empty();
    !generated && !c_libraries
}

/// The cache's entry for `answer` with stamp `text`: a line with the hash of all that follows it, one
/// with the exit code and the lengths of the first two parts, then the text and what was printed.
fn render(text: &str, answer: &Answer) -> Vec<u8> {
    let (stamp, out, code) = (text.len(), answer.out.len(), answer.code);
    let body = format!("{code} {stamp} {out}\n{text}{}{}", answer.out, answer.err);
    let hash = content_hash(body.as_bytes());
    format!("{HEADER} {hash}\n{body}").into_bytes()
}

/// [`render`]'s stamp text and answer; `None` for an entry that isn't whole.
fn parse(entry: &[u8]) -> Option<(&str, Answer)> {
    let (head, body) = std::str::from_utf8(entry).ok()?.split_once('\n')?;
    let hash = content_hash(body.as_bytes());
    (head.strip_prefix(HEADER)?.strip_prefix(' ')? == hash).then_some(())?;
    let (fields, body) = body.split_once('\n')?;
    let mut fields = fields.split(' ');
    let code = fields.next()?.parse().ok()?;
    let mut length = || fields.next()?.parse::<usize>().ok();
    let (text, rest) = body.split_at_checked(length()?)?;
    let (out, err) = rest.split_at_checked(length()?)?;
    let (out, err) = (out.to_string(), err.to_string());
    Some((text, Answer { out, err, code }))
}

/// Said to who asks what is checked.
pub(super) fn say_used() {
    if std::env::var_os("VELT_UNITS_SAY").is_some() {
        eprintln!("velt-units: nothing changed since the last check: its answer is used again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_that_is_not_whole_is_no_answer() {
        let answer = Answer {
            out: "out é\n".into(),
            err: "err\n".into(),
            code: 1,
        };
        let entry = render("the stamp\nend 0\n", &answer);
        assert_eq!(parse(&entry), Some(("the stamp\nend 0\n", answer)));
        for cut in 0..entry.len() {
            assert_eq!(parse(&entry[..cut]), None, "cut at {cut}");
        }
        for at in 0..entry.len() {
            let mut damaged = entry.clone();
            damaged[at] ^= 1;
            assert_eq!(parse(&damaged), None, "damaged at {at}");
        }
    }
}

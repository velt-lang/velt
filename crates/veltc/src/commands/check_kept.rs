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
//! that took a while ([`WORTH`]) and isn't of a [`SMALL`] file alone.
//!
//! In doubt a check runs. It keeps nothing when it ends in anything but diagnostics, and nothing
//! where its inputs aren't all known:
//! - with errors, a program with generated code: `generate::check` gives no inputs then;
//! - with anything a generator reported: it may have failed for want of something outside the
//!   program;
//! - with any diagnostic, a program whose packages have C libraries: a header is recorded once it
//!   passed.
//!
//! `--fix`, `--perf`, the package's lints, `--ts-compat`, `--std`, `--verbose` and
//! `--no-generators` run as they do without this, and so does a check with a `VELT_*` variable that
//! isn't known to leave the answer alone ([`QUIET_ENV`]).

use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use velt_build_cache::{Key, KeyHasher};
use vpm::probe::Seen;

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

/// `always`: every answer is kept, however quick or small what it is of (for tests).
const KEEP_ENV: &str = "VELT_CHECK_KEEP";

fn keeps_all() -> bool {
    std::env::var(KEEP_ENV).is_ok_and(|v| v == "always")
}

/// The `VELT_*` variables a check whose answer is kept may run with; the key has their values.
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
        !name.starts_with("VELT_") || QUIET_ENV.contains(&name.as_ref())
    })
}

/// What `args`, resolved to `opts` and `scope`, asks.
pub(super) fn asked(args: &CheckArgs, opts: &BuildOptions, scope: &CheckScope) -> Option<Asked> {
    crate::build_cache::cache()?;
    let small = || std::fs::metadata(&opts.input).is_ok_and(|m| m.len() < SMALL);
    if opts.packages.is_none() && !keeps_all() && small() {
        return None;
    }
    let mut h = KeyHasher::new();
    h.part(HEADER.as_bytes());
    h.part(&stamp::options_key(opts, Backend::Cranelift).0);
    let dir = std::env::current_dir().ok()?;
    let colored = (enabled(Stream::Stdout), enabled(Stream::Stderr));
    h.part(format!("{args:?} {dir:?} {colored:?} {scope:?}").as_bytes());
    // Where std is, when nothing names it, is asked of the executable, which the options' key has.
    h.part(format!("{:?}", velt_loader::std_root()).as_bytes());
    Some(Asked { key: h.finish() })
}

impl Asked {
    /// The kept answer, when nothing it was made of changed.
    pub fn kept(&self) -> Option<Answer> {
        let entry = crate::build_cache::cache()?.get_key(KIND, &self.key)?;
        let (text, answer) = parse(&entry)?;
        // Every time in the text is of a file settled when it was read (`vpm::probe`).
        stamp::check(text, &self.key, Some(u128::MAX))?;
        Some(answer)
    }

    /// Keep `answer`, the result of a check of `opts` that began at `began` and read what `sess` and
    /// `seen` say, if all it was made of is known (module docs).
    pub fn keep(
        &self,
        (sess, seen): (&Session, &Seen),
        opts: &BuildOptions,
        began: SystemTime,
        answer: &Answer,
    ) {
        let quick = began.elapsed().is_ok_and(|took| took < WORTH);
        if quick && !keeps_all() {
            return;
        }
        let Some(cache) = crate::build_cache::cache().filter(|_| inputs_known(sess, opts)) else {
            return;
        };
        let text = stamp::check_text(&self.key, &sess.sm, seen, &sess.generator_inputs);
        cache.replace_key(KIND, &self.key, &render(&text, answer));
    }
}

/// Are the inputs of a check of `opts` that ended with `sess`'s diagnostics all known (module docs)?
fn inputs_known(sess: &Session, opts: &BuildOptions) -> bool {
    let c_libraries = (opts.packages.iter())
        .flat_map(|g| g.packages())
        .any(|p| !p.c_libraries.is_empty());
    let errors = sess.diagnostics.iter().any(|d| d.is_error());
    let generated = errors && sess.declares_generated || !sess.generator_reports.is_empty();
    !generated && !(c_libraries && !sess.diagnostics.is_empty())
}

/// The cache's entry for `answer` with stamp `text`: a line with the hash of all that follows it, one
/// with the exit code and the lengths of the first two parts, then the text and what was printed.
fn render(text: &str, answer: &Answer) -> Vec<u8> {
    let (stamp, out, code) = (text.len(), answer.out.len(), answer.code);
    let body = format!("{code} {stamp} {out}\n{text}{}{}", answer.out, answer.err);
    let hash = velt_build_cache::hex(&Sha256::digest(body.as_bytes()));
    format!("{HEADER} {hash}\n{body}").into_bytes()
}

/// [`render`]'s stamp text and answer; `None` for an entry that isn't whole.
fn parse(entry: &[u8]) -> Option<(&str, Answer)> {
    let (head, body) = std::str::from_utf8(entry).ok()?.split_once('\n')?;
    let hash = velt_build_cache::hex(&Sha256::digest(body.as_bytes()));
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

//! `velt build --js <file> [-o <dir>]`: the file and what it imports, written as JavaScript
//! modules for a page (`velt_js`), with a source map each and `js.json`, the list of them.
//!
//! The build has the condition `browser`, so a `#name` can give a page another file than a program.
//! What may reach a page is held by three rules, each an error with the imports that lead there
//! ([`reach`]): nothing of the standard library's values, no file that a `#name` gives to another
//! build, and the files a page shares with the program mean the same in both: they are checked and
//! linted as `velt check --ts-compat` does. The page's own files are the first one, and what a
//! `#name` gives to `browser` with all that only it imports.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use velt_common::Diagnostic;

use super::build::{failure_code, report};
use super::{lint, ts_compat};
use crate::cli::BuildArgs;
use crate::driver::{self, BuildError, Session};

mod output;
mod reach;

pub(super) fn build_command(args: &BuildArgs) -> ExitCode {
    let mut sess = Session::new();
    sess.verbose = args.verbose;
    let result = build(&mut sess, args);
    report(&sess, args.verbose);
    match result {
        Ok(dir) => {
            if args.json {
                let list = std::fs::read_to_string(dir.join(output::LIST));
                print!("{}", list.unwrap_or_default());
            }
            ExitCode::SUCCESS
        }
        Err(e) => failure_code(&e),
    }
}

/// The folder written to.
fn build(sess: &mut Session, args: &BuildArgs) -> Result<PathBuf, BuildError> {
    let input = args.input.as_deref().unwrap_or(Path::new(""));
    super::project::check_input_file(input).map_err(BuildError::Failed)?;
    let opts = super::check::options_for(input, args.locked)?;
    let loaded = driver::load_for_js(sess, &opts)?;
    let reached = reach::from_entry(sess, &opts, &loaded);
    // What nothing in the script needs may be as it is: only the files it holds count.
    let files: Vec<_> = reached.files.iter().map(|f| f.file).collect();
    sess.diagnostics.retain(|d| match d.labels.first() {
        Some(l) => files.contains(&l.span.file),
        None => true,
    });
    sess.diagnostics.extend(reached.errors);
    failed(sess)?;
    shared(sess, &reached.shared, args.locked)?;
    let base = driver::default_dir(input);
    let stem = input.file_stem().unwrap_or_default();
    let dir = match &args.output {
        Some(dir) => dir.clone(),
        None => base.join("js").join(stem),
    };
    output::write(sess, &opts, &loaded, &reached.files, &dir)?;
    failed(sess)?;
    Ok(dir)
}

fn failed(sess: &Session) -> Result<(), BuildError> {
    match sess.diagnostics.iter().any(Diagnostic::is_error) {
        true => Err(BuildError::Diagnostics),
        false => Ok(()),
    }
}

/// The files a page shares with the program: checked as Velt, and what would run otherwise in
/// JavaScript is an error, whatever the package's lint levels say.
fn shared(sess: &mut Session, files: &[PathBuf], locked: bool) -> Result<(), BuildError> {
    if files.is_empty() {
        return Ok(());
    }
    // A session of its own: the same files are loaded here for a program.
    let mut check = Session::new();
    let (result, findings) = ts_compat::lint_files(&mut check, files, locked);
    let package = lint::Package::around(&files[0]);
    let diags = findings
        .iter()
        // A file that is only imported for its types is not among them, and needn't be.
        .filter(|f| f.code != "outside-import")
        .filter_map(|f| velt_lint::ts_compat(f, &package.levels))
        .collect();
    let linted: Vec<_> = findings.iter().map(|f| f.span.file).collect();
    let ran = |code: &str| code.starts_with("ts-compat/");
    check
        .diagnostics
        .extend(velt_lint::finish(diags, &check.sm, &linted, &ran));
    let result = result.and(failed(&check));
    // Its files are its own: what it found is shown with them, and the errors at the end.
    match result.is_err() {
        true => *sess = check,
        false => report(&check, false),
    }
    result
}

//! `velt build --js <file> [-o <dir>]`: the file and what it imports, written as JavaScript
//! modules for a page (`velt_js`), with a source map each and `js.json`, the list of them.
//!
//! The build has the condition `browser`, so a `#name` can give a page another file than a program.
//! What may reach a page is held by three rules, each an error with the imports that lead there
//! ([`reach`]): nothing of the standard library's values, no file that a `#name` gives to another
//! build, and the files a page shares with the program mean the same in both: they are checked and
//! linted as `velt check --ts-compat` does. The page's own files are the first one, and what a
//! `#name` gives to `browser` with all that only it imports.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use velt_common::Diagnostic;
use velt_js::{How, Tsx};

use super::build::{failure_code, report};
use super::{lint, ts_compat};
use crate::cli::BuildArgs;
use crate::driver::{self, BuildError, BuildOptions, Session};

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
    let page =
        Page::read(std::mem::take(sess), input, args.locked, args.release).map_err(|failed| {
            let (read, e) = *failed;
            *sess = read;
            e
        })?;
    shared(sess, input, &page.shared, (args.locked, args.release))?;
    let dir = match &args.output {
        Some(dir) => dir.clone(),
        None => (driver::default_dir(input).join("js")).join(input.file_stem().unwrap_or_default()),
    };
    output::write(&page, &dir)?;
    *sess = page.sess;
    Ok(dir)
}

/// The modules of a page's script, read and found to be such as a page may have; the files it shares
/// with the program are not checked yet.
pub(crate) struct Page {
    sess: Session,
    opts: BuildOptions,
    loaded: velt_loader::Loaded,
    files: Vec<reach::File>,
    shared: Vec<PathBuf>,
}

/// A module as JavaScript, and its source map as JSON.
pub(crate) struct Module {
    pub text: String,
    pub map: String,
}

impl Page {
    /// Reads what `input` reaches. An error comes with the session, which has the diagnostics and the
    /// files read. `release`: for `--release`, without the condition `development`.
    pub(crate) fn read(
        mut sess: Session,
        input: &Path,
        locked: bool,
        release: bool,
    ) -> Result<Page, Box<(Session, BuildError)>> {
        let opts = super::project::check_input_file(input)
            .map_err(BuildError::Failed)
            .and_then(|()| super::check::options_for(input, locked));
        let mut opts = match opts {
            Ok(opts) => opts,
            Err(e) => return Err(Box::new((sess, e))),
        };
        opts.release = release;
        let loaded = match driver::load_for_js(&mut sess, &opts) {
            Ok(loaded) => loaded,
            Err(e) => return Err(Box::new((sess, e))),
        };
        let reached = reach::from_entry(&sess, &opts, &loaded);
        // What nothing in the script needs may be as it is: only the files it holds count.
        let files: Vec<_> = reached.files.iter().map(|f| f.file).collect();
        sess.diagnostics.retain(|d| match d.labels.first() {
            Some(l) => files.contains(&l.span.file),
            None => true,
        });
        sess.diagnostics.extend(reached.errors);
        if let Err(e) = failed(&sess) {
            return Err(Box::new((sess, e)));
        }
        Ok(Page {
            sess,
            opts,
            loaded,
            files: reached.files,
            shared: reached.shared,
        })
    }

    /// How many files the script has; the page's first is 0.
    pub(crate) fn len(&self) -> usize {
        self.files.len()
    }

    /// Where they were read.
    pub(crate) fn sources(&self) -> Vec<PathBuf> {
        let path = |f: &reach::File| self.sess.sm.get(f.file).path.clone();
        self.files.iter().map(path).collect()
    }

    /// Does the program have some of them too?
    pub(crate) fn shares(&self) -> bool {
        !self.shared.is_empty()
    }

    /// The files of the script that file `i` imports.
    pub(crate) fn imports(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.files[i].imports.iter().filter_map(|(_, to)| *to)
    }

    /// Is file `i` of another package than the program's?
    pub(crate) fn is_package_s(&self, i: usize) -> bool {
        self.loaded.modules[self.files[i].module].package.is_some()
    }

    /// The packages that the modules import and the script hasn't: whoever joins the modules finds
    /// them, or the page says where they are.
    pub(crate) fn external(&self) -> BTreeSet<&str> {
        let imports = self.files.iter().flat_map(|f| &f.imports);
        let left = imports.filter(|(_, to)| to.is_none());
        left.map(|(spec, _)| spec.as_str()).collect()
    }

    /// `src/page.tsx` for a file of the program's own package, `<package>/<module>` for another's.
    pub(crate) fn name(&self, i: usize) -> String {
        let module = &self.loaded.modules[self.files[i].module];
        if module.package.is_some() {
            return module.path.clone();
        }
        let above = self.opts.input.parent().unwrap_or(Path::new(""));
        let root = vpm::manifest::find_package_root(above).unwrap_or_else(|| above.to_path_buf());
        let absolute = |p: &Path| vpm::relpath::normalize(&vpm::relpath::absolute(p));
        let path = &self.sess.sm.get(module.file).path;
        vpm::relpath::relative(&absolute(path), &absolute(&root))
    }

    /// Does file `i` export `name`?
    pub(crate) fn gives(&self, i: usize, name: &str) -> bool {
        reach::gives(&self.loaded, &self.files, i, name)
    }

    /// File `i` as JavaScript, with `address` of each file it imports.
    pub(crate) fn write(&self, i: usize, address: &dyn Fn(usize) -> String) -> Module {
        let f = &self.files[i];
        let source = self.sess.sm.get(f.file).text();
        let to = |spec: &str| (f.imports.iter()).find(|i| i.0 == spec).and_then(|i| i.1);
        let how = How {
            tsx: self.form(i),
            specifier: &|spec| to(spec).map_or_else(|| spec.to_string(), address),
        };
        let out = velt_js::written(&self.loaded.modules[f.module].ast, source, &how);
        let out = out.expect("ICE: a module that was written once is refused");
        Module {
            map: out.map.to_json(&self.name(i), source, &out.text),
            text: out.text,
        }
    }

    /// The form the TSX of file `i` is written in: shapes when its runtime has their functions, else the
    /// calls every runtime has.
    fn form(&self, i: usize) -> Tsx<'static> {
        const SHAPES: [&str; 7] = [
            "template",
            "block",
            "child",
            "spread",
            "model",
            "style",
            "attributes",
        ];
        let mut imports = self.files[i].imports.iter();
        let runtime = imports.find(|(spec, _)| spec == reach::RUNTIME);
        let gives = |to, n: &&str| reach::gives(&self.loaded, &self.files, to, n);
        match runtime.and_then(|(_, to)| *to) {
            Some(to) if SHAPES.iter().all(|n| gives(to, n)) => Tsx::Shapes(reach::RUNTIME),
            _ => Tsx::Calls(reach::RUNTIME),
        }
    }
}

fn failed(sess: &Session) -> Result<(), BuildError> {
    match sess.diagnostics.iter().any(Diagnostic::is_error) {
        true => Err(BuildError::Diagnostics),
        false => Ok(()),
    }
}

/// The files a page shares with the program: checked as Velt, and what would run otherwise in
/// JavaScript is an error, whatever the package's lint levels say.
fn shared(
    sess: &mut Session,
    entry: &Path,
    files: &[PathBuf],
    (locked, release): (bool, bool),
) -> Result<(), BuildError> {
    if files.is_empty() {
        return Ok(());
    }
    // A session of its own: the same files are loaded here for a program.
    let mut check = Session::new();
    let (result, findings) = ts_compat::lint_files(&mut check, entry, files, (locked, release));
    let package = lint::Package::around(entry);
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

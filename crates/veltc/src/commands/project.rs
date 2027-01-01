//! The package a build happens in: found by searching upward for `package.velt`, with its
//! dependencies installed so the loader can resolve package imports. `velt` installs them and
//! leaves a record, which is used while nothing it was made from changed ([`vpm::record`]).

use std::path::{Path, PathBuf};

use velt_toolchain::cli::Cli;
use vpm::{Manifest, OpenOptions, PackageGraph};

/// An installed package.
pub struct Project {
    /// Package root (directory of package.velt), absolute.
    pub root: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// Installed dependency graph (root package first).
    pub graph: PackageGraph,
    /// The `package.local.velt` files that changed it.
    pub local_files: Vec<PathBuf>,
}

impl Project {
    /// The package enclosing `start`, installed with the native libraries for `target`;
    /// `Ok(None)` if `start` is not inside a package.
    pub fn find(start: &Path, locked: bool, target: &str) -> Result<Option<Project>, String> {
        match vpm::manifest::package_around(start)? {
            Some(root) => Project::open(
                &root,
                OpenOptions {
                    locked,
                    target: Some(target),
                },
            )
            .map(Some),
            None => Ok(None),
        }
    }

    /// Installs the package enclosing `start` before a build that opens it again: what every open warns of
    /// is left to that one.
    pub fn settle(start: &Path, locked: bool, target: &str) -> Result<(), String> {
        Project::settled(start, locked, target).map(drop)
    }

    /// The package enclosing `start`, installed first if it has to be, with nothing said.
    pub fn settled(start: &Path, locked: bool, target: &str) -> Result<Option<Project>, String> {
        let target = Some(target);
        match vpm::manifest::package_around(start)? {
            Some(root) => Project::opened(&root, OpenOptions { locked, target }, false).map(Some),
            None => Ok(None),
        }
    }

    /// The package enclosing the current directory, or an actionable error.
    pub fn current(opts: OpenOptions) -> Result<Project, String> {
        Project::open(&Project::current_root()?, opts)
    }

    /// Root of the package enclosing the current directory (not installed).
    pub fn current_root() -> Result<PathBuf, String> {
        let cwd = std::env::current_dir()
            .map_err(|e| format!("cannot read the current directory: {e}"))?;
        vpm::manifest::package_around(&cwd)?.ok_or_else(|| no_package_message(&cwd))
    }

    /// The package rooted at `root`, installed first if it has to be. A compiler with no `velt` to
    /// do that (cargo's own build, which compiles `velt` itself) opens packages whose dependencies
    /// are all directories.
    ///
    /// A process that works in the background, which nobody asked for, installs nothing: whoever
    /// removes or changes a package meanwhile would find it fetched again, from the registry of
    /// another command, and files written that he didn't expect. It is an error there.
    pub fn open(root: &Path, opts: OpenOptions) -> Result<Project, String> {
        Project::opened(root, opts, true)
    }

    /// The package rooted at `root` when it is installed as it is written. It installs nothing and says
    /// nothing.
    pub fn installed(root: &Path, opts: OpenOptions) -> Result<Option<Project>, String> {
        let root = vpm::relpath::absolute(root);
        let manifest = Manifest::from_dir(&root)?;
        let Some(opened) = vpm::record::installed(&root, opts)? else {
            return Ok(None);
        };
        Ok(Some(Project {
            root,
            manifest: opened.local.manifest.unwrap_or(manifest),
            graph: opened.graph,
            local_files: opened.local.files,
        }))
    }

    /// [`Project::open`]; `warns`: also of what is so each time, not only of what the install did.
    fn opened(root: &Path, opts: OpenOptions, warns: bool) -> Result<Project, String> {
        let root = vpm::relpath::absolute(root);
        let manifest = Manifest::from_dir(&root)?;
        // A member's `velt` is its workspace's; a broken workspace is reported by the install.
        let member = vpm::workspace::Workspace::find(&root)
            .ok()
            .flatten()
            .and_then(|ws| ws.member_at(&root).map(|m| ws.effective_manifest(m)));
        if warns {
            warn_toolchain_mismatch(member.as_ref().unwrap_or(&manifest));
        }
        let opened = match Cli::find() {
            Some(_)
                if crate::build_cache::in_background()
                    || crate::dev::ahead::refuse("install packages").is_err() =>
            {
                vpm::record::installed(&root, opts)?.ok_or_else(|| not_installed(&root))?
            }
            Some(cli) => vpm::record::open(&root, opts, &cli)?,
            None => vpm::record::Opened {
                graph: vpm::local::graph(&root, opts.target)?,
                warnings: vec![],
                local: Default::default(),
            },
        };
        let short = (opened.local.short.as_ref()).filter(|_| !crate::style::verbose());
        if let Some(line) = short.or(opened.local.line.as_ref()).filter(|_| warns) {
            crate::style::line(format_args!("note: {line}"));
        }
        for warning in &opened.warnings {
            crate::style::warning(warning);
        }
        let unreachable = warns.then(|| vpm::host::unreachable_conditions(&opened.graph));
        for c in unreachable.into_iter().flatten() {
            crate::style::warning(&format!(
                "`imports` in {}/package.velt names the condition `{c}`, which is not a built-in one \
                 ({}) nor any dependency's host condition: its variants are never chosen",
                root.display(),
                vpm::imports::CONDITIONS.join(", ")
            ));
        }
        Ok(Project {
            root,
            manifest: opened.local.manifest.unwrap_or(manifest),
            graph: opened.graph,
            local_files: opened.local.files,
        })
    }

    /// The runnable entry file (`package.entry`, default `src/main.velt`, `src/main.ts` or
    /// `src/main.tsx`).
    pub fn entry(&self) -> Result<PathBuf, String> {
        let entry = &self.manifest.package.entry;
        if entry == vpm::manifest::DEFAULT_ENTRY {
            if let Some(file) = vpm::sources::default_module(&self.root, entry)? {
                return Ok(file);
            }
        } else if self.root.join(entry).is_file() {
            return Ok(self.root.join(entry));
        }
        Err(missing_entry_message(&self.root, &self.manifest))
    }

    /// The package's `build.cpu`.
    pub fn build_cpu(&self) -> Option<String> {
        self.manifest.build.as_ref()?.cpu.clone()
    }

    /// `<root>/target/velt`, where package builds put their outputs.
    pub fn target_dir(&self) -> PathBuf {
        self.root.join("target").join("velt")
    }
}

fn not_installed(root: &Path) -> String {
    format!(
        "the packages of `{}` are not installed as they were, and nothing is installed in the background",
        root.display()
    )
}

/// Why the package at `root` has nothing to build: it names the missing entry, and says the
/// package is a library only when the entry is the default (`src/main.velt`) and `src/lib.velt`
/// (or `.ts`, `.tsx`) exists (a custom entry that is missing is a mistake in package.velt, not a
/// library).
fn missing_entry_message(root: &Path, manifest: &Manifest) -> String {
    let entry = &manifest.package.entry;
    let mut msg = format!(
        "package `{}` has no `{entry}` to build",
        manifest.package.name
    );
    let library =
        vpm::sources::default_module(root, vpm::manifest::LIB_ENTRY).is_ok_and(|f| f.is_some());
    if entry == vpm::manifest::DEFAULT_ENTRY && library {
        msg.push_str(" (it is a library: import it from another package instead)");
    }
    msg
}

/// The error for a package command run outside any package: what is missing, and the two ways
/// forward (a single file, if there are source files here, or making a package).
fn no_package_message(cwd: &Path) -> String {
    if let Some(ws) = vpm::workspace::find_root(cwd) {
        return format!(
            "no `package.velt` in `{}`, which is in the workspace of `{}`\n  hint: run the command in a member's directory",
            cwd.display(),
            ws.join(vpm::workspace::WORKSPACE_FILE).display()
        );
    }
    let mut msg = format!(
        "no `package.velt` in `{}` or any parent directory, so there is no package here",
        cwd.display()
    );
    let files = velt_files(cwd);
    if let Some(first) = files.first() {
        msg.push_str(&format!(
            "\n  hint: to build or run a single file, name it: `velt run {first}`"
        ));
        if files.len() > 1 {
            msg.push_str(&format!(" (files here: {})", files.join(", ")));
        }
    }
    msg.push_str(
        "\n  hint: to make this directory a package, run `velt init` (or `velt new <name>` for a new directory)",
    );
    msg
}

/// Names of the source files (`.velt`, `.ts`, `.tsx`; not tests) directly in `dir`, sorted (at
/// most five).
fn velt_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| vpm::sources::is_source_name(n) && !super::test::discover::is_test_file(n))
        .collect();
    names.sort();
    names.truncate(5);
    names
}

/// Check that the input file of `velt build`/`run`/`dev` exists; if not, suggest what the user
/// probably meant (the same name with `.velt`, a similarly named file, or the package inside a
/// directory).
pub fn check_input_file(file: &Path) -> Result<(), String> {
    use velt_common::shown::shown;
    if file.is_file() {
        return Ok(());
    }
    if file.is_dir() {
        let hint = if file.join(vpm::manifest::MANIFEST_FILE).is_file() {
            format!(
                "it is a package: run `velt build`/`velt run` without a file inside `{}`",
                shown(file)
            )
        } else {
            "name a `.velt`, `.ts` or `.tsx` file".to_string()
        };
        return Err(format!("`{}` is a directory ({hint})", shown(file)));
    }
    let mut msg = format!("`{}` does not exist", shown(file));
    let with_ext = file.with_extension("velt");
    if file.extension().is_none() && with_ext.is_file() {
        msg.push_str(&format!("; did you mean `{}`?", shown(&with_ext)));
        return Err(msg);
    }
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let files = velt_files(dir);
    let candidates: Vec<&str> = files.iter().map(String::as_str).collect();
    if let Some(similar) = crate::cli::suggest::closest(&name, &candidates) {
        msg.push_str(&format!("; did you mean `{}`?", shown(&dir.join(similar))));
    }
    Err(msg)
}

/// Warn when the package's `velt` field doesn't accept this velt (#948): it was started
/// directly, or the launcher ran it for `$VELT_TOOLCHAIN`, which the user chose.
pub fn warn_toolchain_mismatch(manifest: &Manifest) {
    if std::env::var_os("VELT_LAUNCHER").is_some_and(|v| !v.is_empty()) {
        return;
    }
    if let Some(warning) = toolchain_mismatch(manifest, env!("CARGO_PKG_VERSION")) {
        crate::style::warning(&warning);
    }
}

/// The warning for `manifest` run by velt `version`, if its `velt` field doesn't accept it.
fn toolchain_mismatch(manifest: &Manifest, version: &str) -> Option<String> {
    let pin = manifest.toolchain.as_deref()?;
    let req = velt_toolchain::Requirement::parse(pin).ok()?;
    let version = velt_toolchain::Version::parse(version).ok()?;
    (!req.matches(&version)).then(|| {
        format!(
            "{} asks for velt \"{pin}\", but this is velt {version}; it may not build the package",
            vpm::manifest::MANIFEST_FILE
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_this_velt_does_not_satisfy_is_a_warning() {
        let manifest = |pin: &str| {
            let src = format!(
                "import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = \
                 {{ name: \"a\", version: \"1.0.0\"{pin} }};\n"
            );
            Manifest::read(velt_common::FileId(0), &src).unwrap()
        };
        assert_eq!(toolchain_mismatch(&manifest(""), "0.1.0"), None);
        assert_eq!(
            toolchain_mismatch(&manifest(", velt: \"0.1\""), "0.1.4"),
            None
        );
        assert_eq!(
            toolchain_mismatch(&manifest(", velt: \"0.2\""), "0.1.0").as_deref(),
            Some(
                "package.velt asks for velt \"0.2\", but this is velt 0.1.0; it may not build the \
                 package"
            )
        );
        assert!(toolchain_mismatch(&manifest(", velt: \"=0.1.3\""), "0.1.4").is_some());
    }

    #[test]
    fn missing_input_hints() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("hello.velt"), "").unwrap();
        std::fs::create_dir(dir.join("pkg")).unwrap();
        std::fs::write(dir.join("pkg/package.velt"), "").unwrap();
        assert!(check_input_file(&dir.join("hello.velt")).is_ok());
        let err = check_input_file(&dir.join("hello")).unwrap_err();
        assert!(
            err.contains("did you mean") && err.contains("hello.velt"),
            "{err}"
        );
        let err = check_input_file(&dir.join("helo.velt")).unwrap_err();
        assert!(err.contains("does not exist; did you mean"), "{err}");
        let err = check_input_file(&dir.join("pkg")).unwrap_err();
        assert!(
            err.contains("is a directory") && err.contains("it is a package"),
            "{err}"
        );
        let err = check_input_file(&dir.join("zzz.velt")).unwrap_err();
        assert!(err.ends_with("does not exist"), "{err}");
    }

    #[test]
    fn missing_entry_says_library_only_for_the_default_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = |entry: &str| {
            let src = format!(
                "export const pkg: Package = {{ name: \"util\", version: \"0.1.0\", entry: \"{entry}\" }};"
            );
            Manifest::parse(&src).unwrap()
        };
        let default = manifest(vpm::manifest::DEFAULT_ENTRY);
        let custom = manifest("src/app.velt");
        let msg = missing_entry_message(tmp.path(), &default);
        assert_eq!(msg, "package `util` has no `src/main.velt` to build");
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(tmp.path().join(vpm::manifest::LIB_ENTRY), "").unwrap();
        let msg = missing_entry_message(tmp.path(), &default);
        assert!(msg.ends_with("(it is a library: import it from another package instead)"));
        let msg = missing_entry_message(tmp.path(), &custom);
        assert_eq!(msg, "package `util` has no `src/app.velt` to build");
    }

    #[test]
    fn no_package_hints() {
        let tmp = tempfile::tempdir().unwrap();
        let msg = no_package_message(tmp.path());
        assert!(
            msg.contains("no `package.velt`") && msg.contains("velt init"),
            "{msg}"
        );
        assert!(!msg.contains("single file"));
        std::fs::write(tmp.path().join("app.velt"), "").unwrap();
        std::fs::write(tmp.path().join("x.test.velt"), "").unwrap();
        let msg = no_package_message(tmp.path());
        assert!(
            msg.contains("`velt run app.velt`") && !msg.contains("files here"),
            "{msg}"
        );
        // A workspace's root is no file to run.
        std::fs::write(tmp.path().join("velt.workspace.velt"), "").unwrap();
        let msg = no_package_message(tmp.path());
        assert!(
            msg.contains("in the workspace of") && msg.contains("a member's directory"),
            "{msg}"
        );
        assert!(!msg.contains("velt run"), "{msg}");
    }
}

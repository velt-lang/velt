//! The key of an executable's build: a hash of everything the rest of the build reads that this
//! build made. That is the optimized VIR the backend would receive (its derived `Debug` form, every
//! field: the text form leaves out some, such as a static's relocations), each object it would link
//! that came from std's caches (std cache objects and prebuilt hook modules, by their bytes), the
//! code generation options, the C libraries and which runtime it links. What the key leaves out is
//! the code that turns it into a program (the backends, the linker, the runtime), which the golden
//! test hashes by their sources (crates/veltc/tests/golden_skip/mod.rs).
//!
//! - `VELT_VIR_KEY=1`: the build stops where code generation would start and gives the key instead
//!   of the executable; `velt build` prints it, and `velt run` prints it and runs nothing.
//! - `VELT_VIR_KEY_OUT=<file>` (the golden test): the build writes to that file the hash of
//!   `$VELT_VIR_KEY_SALT` (what the test adds: its own inputs) and the key, and goes on. With
//!   `VELT_VIR_KEY_PASSED=<file>`, a list of such hashes of runs that passed (one per line), a
//!   hash in it ends the build there instead, as with `VELT_VIR_KEY=1`, and the file's second line
//!   says `passed`: what would be built and run is what passed.

use std::fmt::Write as _;

use velt_build_cache::KeyHasher;
use velt_vir::vir;

use super::{BuildError, BuildOptions, Session};
use crate::backend::Backend;

/// Body-order tests compare everything the backend gets by content. References to
/// functions use symbols, so every function is compared too. Keep duplicate entries.
pub(super) fn by_content(program: &vir::Program) -> String {
    use velt_vir::fingerprint::{fingerprint, Canon, Mode};
    let names = Canon::new(program, Mode::Link);
    let mut lines = vec![];
    for f in &program.funcs {
        let flags = (
            f.linkage,
            &f.param_attrs,
            f.baseline,
            f.cold,
            f.rare,
            f.inline,
            f.stops_unwind,
            f.called_by_name,
        );
        lines.push(format!(
            "fn {} {:032x} {flags:?}",
            f.symbol,
            names.function(f)
        ));
    }
    for i in 0..program.aggs.len() {
        let text = names.agg(vir::AggId(i as u32));
        lines.push(format!("layout {:032x}", fingerprint(text)));
    }
    for i in 0..program.statics.len() {
        let key = names.static_fingerprint(vir::StaticId(i as u32));
        lines.push(format!("static {key:032x}"));
    }
    for i in 0..program.externs.len() {
        lines.push(format!(
            "extern {}",
            names.extern_text(vir::ExternId(i as u32))
        ));
    }
    lines.sort_unstable();
    lines.join("\n")
}

/// `VELT_VIR_KEY=1`: the build gives its key instead of an executable.
fn print_only() -> bool {
    std::env::var_os("VELT_VIR_KEY").is_some_and(|v| v == "1")
}

/// `$VELT_VIR_KEY_OUT`, where the key's hash goes.
fn out() -> Option<std::path::PathBuf> {
    std::env::var_os("VELT_VIR_KEY_OUT")
        .filter(|v| !v.is_empty())
        .map(Into::into)
}

/// Whether this build finds its key: it then builds the program again rather than reuse an
/// executable by its stamp, which never reaches the key.
pub(super) fn wanted() -> bool {
    print_only() || out().is_some()
}

/// What an executable's build does with its key (`program` is about to be compiled): `Some` ends
/// the build there, with the artifact to give instead of the executable (module docs). A source
/// generator's host is built and run as usual: what it generates is in the program's VIR.
pub(super) fn stop_here(
    sess: &Session,
    opts: &BuildOptions,
    target: &str,
    backend: Backend,
    program: &vir::Program,
) -> Result<Option<String>, BuildError> {
    if !wanted() || sess.generator_build {
        return Ok(None);
    }
    let text = key(sess, opts, target, backend, program)?;
    if print_only() {
        return Ok(Some(text));
    }
    let Some(out) = out() else {
        return Ok(None);
    };
    let mut salted = KeyHasher::new();
    salted.part(
        std::env::var("VELT_VIR_KEY_SALT")
            .unwrap_or_default()
            .as_bytes(),
    );
    salted.part(b"\n");
    salted.part(text.as_bytes());
    let hash = salted.finish().hex();
    let passed = std::env::var_os("VELT_VIR_KEY_PASSED")
        .filter(|v| !v.is_empty())
        .and_then(|list| std::fs::read_to_string(list).ok())
        // Each line is a 64-digit hash, so a match of the 64 digits is a whole line: one search
        // of the text, not a split into lines (the list holds up to 200,000).
        .is_some_and(|list| list.contains(hash.as_str()));
    let written = format!("{hash}\n{}", if passed { "passed\n" } else { "" });
    std::fs::write(&out, written)
        .map_err(|e| BuildError::Failed(format!("cannot write `{}`: {e}", out.display())))?;
    Ok(passed.then(String::new))
}

/// A `fmt::Write` that hashes what is written, so the `Debug` form of a large program is never
/// held as one string.
struct Hashing(KeyHasher);

impl std::fmt::Write for Hashing {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.part(s.as_bytes());
        Ok(())
    }
}

/// The key of `program` (optimized, about to be compiled by `backend` for `target`) and of what
/// the build links with it: one `name value` line per part.
fn key(
    sess: &Session,
    opts: &BuildOptions,
    target: &str,
    backend: Backend,
    program: &vir::Program,
) -> Result<String, BuildError> {
    let mut vir = Hashing(KeyHasher::new());
    write!(vir, "{program:?}").map_err(|_| BuildError::Ice("ICE: hashing the VIR".into()))?;
    let mut text = String::from("velt vir key 1\n");
    let _ = writeln!(text, "vir {}", vir.0.finish().hex());
    let _ = writeln!(text, "target {target}");
    let _ = writeln!(text, "backend {backend:?}");
    let _ = writeln!(text, "release {}", opts.release);
    let _ = writeln!(text, "cpu {:?}", opts.cpu);
    let _ = writeln!(text, "debug-info {}", opts.debug_info);
    let _ = writeln!(text, "line-info {}", opts.has_line_info());
    let _ = writeln!(
        text,
        "debug-runtime {}",
        super::debug_runtime::debug_runtime()
    );
    let _ = writeln!(text, "c-libs {}", sess.c_libs.join(" "));
    // The warnings `velt build` and `velt run` print, which a golden's expected stderr may hold.
    let mut said = KeyHasher::new();
    said.part(sess.render_diagnostics().as_bytes());
    let _ = writeln!(text, "diagnostics {}", said.finish().hex());
    // The objects the link adds, in link order, by their bytes: what a cache holds under a key
    // the build looked up, which a change the key misses would leave stale.
    for object in &sess.std_objects {
        let bytes = std::fs::read(object)
            .map_err(|e| BuildError::Failed(format!("cannot read `{}`: {e}", object.display())))?;
        let mut h = KeyHasher::new();
        h.part(&bytes);
        let _ = writeln!(text, "object {}", h.finish().hex());
    }
    Ok(text)
}

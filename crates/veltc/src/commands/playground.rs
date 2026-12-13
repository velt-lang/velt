//! `veltc playground`: what the playground's server (packages/velt-cli) needs of the compiler: a
//! program built for the browser, and the JavaScript that runs it there.
//!
//! Only `velt/…` imports are allowed: relative or package imports would let a visitor read files on
//! the server through the diagnostics' source excerpts.

use std::path::Path;

use velt_common::FileId;
use velt_syntax::ast::ItemKind;

use crate::backend::Backend;
use crate::driver::{self, Artifact, BuildError, BuildOptions, Session};

/// The browser target the playground builds for.
const TARGET: &str = "wasm32-unknown-unknown";

/// What runs a module in the browser, as `velt build --target wasm32-unknown-unknown` writes it.
pub const GLUE: &str = include_str!("../../js/velt_web.mjs");

/// Build `<dir>/main.velt` to the module `<dir>/main.wasm`, or say why not: the diagnostics, which
/// name the file `main.velt`.
pub fn build(dir: &Path, release: bool) -> Result<(), String> {
    velt_link::find_runtime_lib(TARGET)?;
    let input = dir.join("main.velt");
    let source = std::fs::read_to_string(&input)
        .map_err(|e| format!("error: cannot read `{}`: {e}", input.display()))?;
    check_imports(&source)?;
    let opts = BuildOptions {
        input,
        root_source: Some(source),
        output: Some(dir.join("main.wasm")),
        release,
        target: Some(TARGET.into()),
        backend: Some(Backend::Llvm),
        ..Default::default()
    };
    let mut sess = Session::new();
    let result = driver::build(&mut sess, &opts);
    // Show `main.velt:3:5`, not the scratch directory.
    let prefix = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);
    let diagnostics = sess.render_diagnostics().replace(&prefix, "");
    match result {
        Ok(Artifact::Executable(_)) => Ok(()),
        Ok(other) => Err(format!(
            "error: internal: unexpected build output {other:?}"
        )),
        Err(BuildError::Diagnostics) => Err(diagnostics),
        Err(BuildError::Failed(msg)) => Err(format!("{diagnostics}\nerror: {msg}")),
        Err(BuildError::Ice(msg)) => Err(format!("error: internal compiler error: {msg}")),
    }
}

/// Reject imports other than `velt/…` (see the module docs).
fn check_imports(source: &str) -> Result<(), String> {
    let (module, _) = velt_syntax::parse_file(FileId(0), source);
    for item in &module.items {
        if let ItemKind::Import(import) = &item.kind {
            if !(import.from).starts_with(velt_common::std_modules::SPECIFIER_PREFIX) {
                return Err(format!(
                    "error: the playground only allows imports from \"velt/…\", not \"{}\"",
                    import.from
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_std_imports() {
        assert!(check_imports("import { readFile } from \"velt/fs\";\nfunction main() {}").is_ok());
        for spec in ["./x", "../../etc/passwd", "pkg"] {
            let src = format!("import {{ x }} from \"{spec}\";\nfunction main() {{}}");
            assert!(
                check_imports(&src).unwrap_err().contains("only allows"),
                "{spec}"
            );
        }
    }
}

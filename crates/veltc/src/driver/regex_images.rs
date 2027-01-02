//! Which builds have the program's regular expressions compiled (`crate::generate::regex`): release builds of a
//! WebAssembly module, whose size a page pays for.

use velt_sema::hir;

use super::{wasm32, BuildError, BuildOptions, Emit, Session, VirFor};
use crate::generate::regex;

/// Is the check to leave out std's pattern compiler where it knows every pattern?
pub(super) fn wanted(sess: &Session, opts: &BuildOptions, dest: VirFor) -> bool {
    let links = dest == VirFor::Link && opts.emit == Emit::Exe;
    links && opts.release && wasm32(opts) && !sess.generator_build && regex::on()
}

/// What lowering is given of the patterns of `checked` (`LowerOptions::regex_images`).
pub(super) fn of(sess: &mut Session, checked: &hir::Program) -> Result<Option<String>, BuildError> {
    if !sess.regex_images {
        return Ok(None);
    }
    let noted = &checked.std_noted;
    if noted.iter().any(|n| n == velt_sema::REGEX_TEXT) {
        return Ok(None);
    }
    let patterns: Vec<_> = (noted.iter())
        .filter_map(|n| velt_sema::regex_noted(n))
        .collect();
    match patterns.is_empty() {
        true => Ok(Some("0".to_string())),
        false => {
            let (images, files) = regex::images(&patterns).map_err(BuildError::Failed)?;
            sess.generator_inputs.extend(files);
            Ok(Some(images))
        }
    }
}

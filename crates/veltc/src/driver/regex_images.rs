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

/// How long the compiled patterns of a program may be together, in bytes. They are text that packs to a sixth,
/// so up to here a module is smaller to send with them than with the 49 KB that compile patterns; large counts
/// (`[a-z]{0,10000}`) come to more.
const MOST: usize = 256_000;

/// Has the patterns of `checked` compiled for its lowering. False: they are too long, and the program is to be
/// checked and built as one that compiles them itself.
pub(super) fn make(sess: &mut Session, checked: &hir::Program) -> Result<bool, BuildError> {
    let made = of(sess, checked)?;
    if made.as_ref().is_some_and(|m| m.len() > MOST) {
        return Ok(false);
    }
    sess.patterns_made = made;
    Ok(true)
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

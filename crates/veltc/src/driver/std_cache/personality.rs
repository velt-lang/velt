//! The exceptions' personality for a release build that takes std functions' objects from the
//! std cache (#4951). Those objects declare it (`velt_codegen_llvm::emit_served_object`), and
//! the program's unit of `velt_main` defines it only where the program's own code has pads. One
//! that has none, but whose link takes an object that names the personality, gets it from an
//! object of its own (`velt_codegen_llvm::emit_personality_object`), compiled once per target
//! and kept in the build cache as an entry of its own kind ([`KIND`]), apart from the std
//! functions' objects (`stdfn`), whose entries are one per std function a build finds or
//! compiles. A program that needs none carries none, and doesn't compile it.

use std::path::PathBuf;

use velt_vir::eh::{self, Catching};
use velt_vir::vir;

use super::{compile, key, Place};
use crate::driver::BuildOptions;

/// The build cache's kind for the personality's object.
const KIND: &str = "stdeh";

/// Add the personality's object to `objects` (the std objects this build links, from `place`)
/// where one of them names the personality and `program` (as compiled) doesn't define it.
pub(super) fn add(
    objects: &mut Vec<PathBuf>,
    program: &vir::Program,
    opts: &BuildOptions,
    cg: &velt_codegen_cl::CodegenOptions,
    place: &Place,
) {
    if !needed(objects, program, &cg.target) {
        return;
    }
    match object(opts, cg, place) {
        Ok(Some(path)) => objects.push(path),
        Ok(None) => {}
        Err(why) => eprintln!(
            "velt: std cache: no object for `{}`: {why}",
            eh::PERSONALITY
        ),
    }
}

/// Does the link of `objects` need the personality from an object of its own: the target has
/// it, `program` doesn't define it (it has no pads: `velt_codegen_llvm`'s `eh::definitions`),
/// and one of `objects` names it?
fn needed(objects: &[PathBuf], program: &vir::Program, target: &str) -> bool {
    let calls = |f: fn(&str) -> bool| program.externs.iter().any(|e| f(&e.symbol));
    Catching::of_triple(target) == Catching::Itanium
        && !(calls(eh::is_try) || calls(eh::is_resume))
        && (objects.iter()).any(|o| std::fs::read(o).is_ok_and(|bytes| names_personality(&bytes)))
}

/// Does an object's file name the personality (a symbol it defines or refers to)? LLVM drops a
/// declaration nothing names, so an object whose code has no pads doesn't.
pub(super) fn names_personality(object: &[u8]) -> bool {
    let name = eh::PERSONALITY.as_bytes();
    object.windows(name.len()).any(|w| w == name)
}

/// The personality's object for `cg`, placed in `place` for the link: from the build cache,
/// compiled and stored there when it lacks it. `None` on a target without it.
fn object(
    opts: &BuildOptions,
    cg: &velt_codegen_cl::CodegenOptions,
    place: &Place,
) -> Result<Option<PathBuf>, String> {
    let name = "personality";
    let cache = crate::build_cache::cache();
    let key = key::Inputs::of(opts, cg).key([key::Code {
        symbol: eh::PERSONALITY.into(),
        text: "the personality's object 1".into(),
        attrs: String::new(),
    }]);
    if let Some(found) = cache.as_ref().and_then(|c| c.path_of(KIND, &key)) {
        return place.put_named(name, &found).map(Some);
    }
    let Some(object) = velt_codegen_llvm::emit_personality_object(cg)? else {
        return Ok(None);
    };
    if let Some(stored) = cache
        .as_ref()
        .and_then(|c| compile::store_kind(c, KIND, &key, &object))
    {
        return place.put_named(name, &stored).map(Some);
    }
    let to = place.dir.join(format!("{name}.{}", place.ext));
    std::fs::create_dir_all(&place.dir)
        .and_then(|()| std::fs::write(&to, &object))
        .map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(Some(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_names_the_personality_where_its_bytes_hold_the_symbol() {
        assert!(names_personality(b"\0_velt_eh_personality\0"));
        assert!(!names_personality(b"\0velt_eh_resume\0velt_eh_person"));
    }
}

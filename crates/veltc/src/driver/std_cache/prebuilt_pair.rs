//! An object in two versions, stored and shipped as one file (the executor's native one, and the
//! kept std functions' whose optimized code has pads, `compile::alone`): with cleanup pads,
//! for a program that catches panics, whose frames drop what they own when one unwinds, and
//! without, for any other. The pads name the unwinder's functions, which the link then takes
//! from the C compiler's library (#5514), and are a tenth of the code; a program that catches
//! nothing never runs them. Which one a program links is known when it is lowered, after the
//! check has called the object's functions, so the object found has both.
//!
//! The file holds [`MAGIC`], both lengths (8 bytes each, little endian), the object without
//! pads and the one with them. Its key, manifest and hash are those of any object.

use std::path::{Path, PathBuf};

use velt_vir::vir::{self, Callee, Const, Operand, Rvalue, Stmt, Terminator, Ty};

/// What a file with two objects starts with: no object format's first bytes.
const MAGIC: &[u8; 8] = b"veltpai2";
const HEADER: usize = MAGIC.len() + 16;

/// The two objects as one file.
pub(super) fn join(plain: &[u8], catching: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + plain.len() + catching.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(plain.len() as u64).to_le_bytes());
    out.extend_from_slice(&(catching.len() as u64).to_le_bytes());
    out.extend_from_slice(plain);
    out.extend_from_slice(catching);
    out
}

/// Position the file at the chosen object and give its length. A single object
/// (`None`) can be linked as it is. Read just the header even for a large pair.
fn select(file: &mut std::fs::File, catching: bool) -> std::io::Result<Option<u64>> {
    use std::io::{ErrorKind, Read, Seek, SeekFrom};

    let mut word = [0; 8];
    match file.read_exact(&mut word) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
        // An older compiler's pair has no second length. Never link it as a single object.
        Ok(()) if &word == b"veltpair" => return Err(ErrorKind::InvalidData.into()),
        Ok(()) if &word != MAGIC => return Ok(None),
        Ok(()) => {}
    }
    let mut lengths = [0; 16];
    file.read_exact(&mut lengths)?;
    let plain = u64::from_le_bytes(lengths[..8].try_into().unwrap());
    let pads = u64::from_le_bytes(lengths[8..].try_into().unwrap());
    let second = (HEADER as u64)
        .checked_add(plain)
        .ok_or(ErrorKind::InvalidData)?;
    let end = second.checked_add(pads).ok_or(ErrorKind::InvalidData)?;
    match file.metadata()?.len().cmp(&end) {
        std::cmp::Ordering::Less => return Err(ErrorKind::UnexpectedEof.into()),
        std::cmp::Ordering::Greater => return Err(ErrorKind::InvalidData.into()),
        std::cmp::Ordering::Equal => {}
    }
    if catching {
        file.seek(SeekFrom::Start(second))?;
        Ok(Some(pads))
    } else {
        Ok(Some(plain))
    }
}

/// The object of `program`; with `plain` ([`without_pads`]), which the executor's has, the file
/// ([`join`]) of the two, of each of which a debug link takes parts.
pub(super) fn compile(
    plain: Option<&vir::Program>,
    program: &vir::Program,
    opts: &velt_codegen_cl::CodegenOptions,
) -> Result<Vec<u8>, String> {
    let Some(plain) = plain else {
        return velt_codegen_llvm::emit_hook_object(program, opts);
    };
    let parts = |p: &vir::Program| velt_codegen_llvm::emit_parts_object(p, opts);
    let (plain, catching) = std::thread::scope(|s| {
        let other = s.spawn(|| parts(plain));
        let catching = parts(program);
        (other.join(), catching)
    });
    let plain = plain.map_err(|_| "compiling it without pads panicked")??;
    Ok(join(&plain, &catching?))
}

/// Place `objects` (pinned when found) in `place` for the link, as `hook<n>`: of one that comes in
/// two versions ([`join`]), the one for a program that `catches` panics or doesn't. An
/// `Err` is this build's own output directory failing, not the cache.
pub(super) fn put(
    place: &super::Place,
    objects: &[PathBuf],
    catches: bool,
) -> Result<Vec<PathBuf>, String> {
    let one = |(n, from): (usize, &PathBuf)| put_one(place, &format!("hook{n}"), from, catches);
    objects.iter().enumerate().map(one).collect()
}

/// The object `from`, or, where the file has two, the one for a program that catches panics, as `name` in
/// `dir`.
pub(super) fn catching(dir: &Path, name: &str, from: &Path) -> std::io::Result<PathBuf> {
    let mut file = std::fs::File::open(from)?;
    let Some(len) = select(&mut file, true)? else {
        return Ok(from.to_path_buf());
    };
    let to = dir.join(name);
    let mut part = std::io::Read::take(file, len);
    std::io::copy(&mut part, &mut std::fs::File::create(&to)?)?;
    Ok(to)
}

/// [`put`] of one object, as `name`.
pub(super) fn put_one(
    place: &super::Place,
    name: &str,
    from: &std::path::Path,
    catches: bool,
) -> Result<PathBuf, String> {
    let failed = |e: std::io::Error| format!("{}: {e}", from.display());
    let mut file = std::fs::File::open(from).map_err(failed)?;
    match select(&mut file, catches).map_err(failed)? {
        Some(len) => place.put_part(name, file, len),
        None => place.put_named(name, from),
    }
}

/// Write `object`, as a cached file has it, as object `name` in `place`: of two ([`join`]), the one for a
/// program that `catches` panics or doesn't.
pub(super) fn put_bytes(
    place: &super::Place,
    name: &str,
    object: &[u8],
    catches: bool,
) -> Option<PathBuf> {
    let length = |at: usize| {
        let bytes = object.get(at..at + 8)?;
        usize::try_from(u64::from_le_bytes(bytes.try_into().ok()?)).ok()
    };
    let part = match object.starts_with(MAGIC) {
        true => {
            let plain = HEADER.checked_add(length(MAGIC.len())?)?;
            let (without, with) = (object.get(HEADER..plain)?, object.get(plain..)?);
            (with.len() == length(MAGIC.len() + 8)?).then_some(if catches {
                with
            } else {
                without
            })?
        }
        false => object,
    };
    let to = place.dir.join(format!("{name}.{}", place.ext));
    std::fs::create_dir_all(&place.dir).ok()?;
    std::fs::write(&to, part).ok()?;
    Some(to)
}

/// Does a call in `program` go on in a cleanup pad when the callee panics?
pub(super) fn has_pads(program: &vir::Program) -> bool {
    let pad = |b: &vir::BasicBlock| {
        matches!(
            b.term,
            Terminator::Call {
                unwind: Some(_),
                ..
            }
        )
    };
    (program.funcs.iter()).any(|f| f.blocks.iter().any(pad))
}

/// Does `program` catch panics: do its frames have pads, or is one the catch?
pub(super) fn catches(program: &vir::Program) -> bool {
    let its =
        |e: &vir::ExternFn| velt_vir::eh::is_resume(&e.symbol) || velt_vir::eh::is_try(&e.symbol);
    program.externs.iter().any(its)
}

/// The name the extern that goes on with an unwind has in [`without_pads`], where nothing calls
/// it: by its own, velt_opt and the backend know a program with pads.
const NO_RESUME: &str = "velt_eh_no_resume";

/// The unwinder's function that raises an exception (std/lang/hooks/unwind_itanium.velt), and what
/// it returns where nothing on the stack takes it (`_URC_END_OF_STACK`).
const RAISE: &str = "_Unwind_RaiseException";
const END_OF_STACK: i128 = 5;

/// `program` (lowered, not optimized, without locations) for a program in which nothing catches a
/// panic: without cleanup pads, and with each raise answered as the unwinder answers it there, upon
/// which std ends the process (unwind.velt `panicRaise`, which raises only for a catch that runs).
/// The catch itself goes with the functions no entry of the object reaches (`entries::export`).
pub(super) fn without_pads(program: &vir::Program) -> vir::Program {
    let mut p = program.clone();
    let raises = |c: &Callee| matches!(c, Callee::Extern(e) if program.externs[e.0 as usize].symbol == RAISE);
    for f in &mut p.funcs {
        for b in &mut f.blocks {
            let Terminator::Call {
                callee,
                dest,
                next,
                unwind,
                ..
            } = &mut b.term
            else {
                continue;
            };
            *unwind = None;
            if raises(callee) {
                let answer = Operand::Const(Const::int(END_OF_STACK), Ty::I32);
                b.stmts
                    .extend(dest.take().map(|d| Stmt::Assign(d, Rvalue::Use(answer))));
                b.term = Terminator::Goto(*next);
            }
        }
        // The pads, which nothing leads to now.
        let mut seen = vec![false; f.blocks.len()];
        let mut todo = vec![0usize];
        while let Some(at) = todo.pop() {
            if at < seen.len() && !std::mem::replace(&mut seen[at], true) {
                todo.extend(leads_to(&f.blocks[at].term));
            }
        }
        for (b, _) in f.blocks.iter_mut().zip(seen).filter(|(_, seen)| !seen) {
            b.stmts.clear();
            b.term = Terminator::Unreachable;
        }
    }
    for e in &mut p.externs {
        if velt_vir::eh::is_resume(&e.symbol) {
            e.symbol = NO_RESUME.into();
        }
    }
    p
}

/// The blocks a function goes on at after `t`, in a program without pads.
fn leads_to(t: &Terminator) -> Vec<usize> {
    let to: Vec<vir::BlockId> = match t {
        Terminator::Goto(b) => vec![*b],
        Terminator::Branch { then, els, .. } => vec![*then, *els],
        Terminator::Switch { cases, default, .. } => {
            cases.iter().map(|c| c.1).chain([*default]).collect()
        }
        Terminator::Call { next, .. } => vec![*next],
        _ => vec![],
    };
    to.into_iter().map(|b| b.0 as usize).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_gives_back_each_object() {
        use std::io::Seek;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pair");
        let open = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            std::fs::File::open(&path).unwrap()
        };
        let pair = join(b"\x7fELF plain", b"\x7fELF with pads");
        for (catches, start, len) in [(false, 24, 10), (true, 34, 14)] {
            let mut file = open(&pair);
            assert_eq!(select(&mut file, catches).unwrap(), Some(len));
            assert_eq!(file.stream_position().unwrap(), start);
        }
        assert_eq!(select(&mut open(b"\x7fELF alone"), true).unwrap(), None);
        assert!(select(&mut open(b"veltpair"), false).is_err());
        for len in MAGIC.len()..pair.len() {
            for catches in [false, true] {
                let error = select(&mut open(&pair[..len]), catches).unwrap_err();
                assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof, "{len}");
            }
        }
        for start in [8, 16] {
            let mut bad = pair.clone();
            bad[start..start + 8].copy_from_slice(&u64::MAX.to_le_bytes());
            assert!(select(&mut open(&bad), true).is_err());
        }
        let mut bad = pair;
        bad.push(0);
        assert!(select(&mut open(&bad), true).is_err());
    }
}

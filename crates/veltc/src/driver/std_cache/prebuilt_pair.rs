//! An object in two versions, stored and shipped as one file (the executor's native one, and the
//! kept std functions' whose optimized code has pads, `compile::alone`): with cleanup pads,
//! for a program that catches panics, whose frames drop what they own when one unwinds, and
//! without, for any other. The pads name the unwinder's functions, which the link then takes
//! from the C compiler's library (#5514), and are a tenth of the code; a program that catches
//! nothing never runs them. Which one a program links is known when it is lowered, after the
//! check has called the object's functions, so the object found has both.
//!
//! The file holds [`MAGIC`], both lengths (8 bytes each, little endian), the object without
//! pads and the one with them. The first can itself be a pair (see [`super::compact`]).
//! Its key, manifest and hash are those of any object.

use std::path::PathBuf;

use crate::driver::{BuildError, BuildOptions, OutputPaths, Session};
use velt_vir::vir::{self, Callee, Const, Operand, Rvalue, Stmt, Terminator, Ty};

/// What a file with two objects starts with: no object format's first bytes.
const MAGIC: &[u8; 8] = b"veltpai2";
pub(super) const HEADER: usize = MAGIC.len() + 16;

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
    let mut header = [0; HEADER];
    header[..8].copy_from_slice(&word);
    file.read_exact(&mut header[8..])?;
    let (plain, pads) = lengths(&header, file.metadata()?.len())?;
    if catching {
        file.seek(SeekFrom::Start(HEADER as u64 + plain))?;
        Ok(Some(pads))
    } else {
        Ok(Some(plain))
    }
}

/// Both lengths are checked against the enclosing member, including for nested pairs.
pub(super) fn lengths(header: &[u8; HEADER], size: u64) -> std::io::Result<(u64, u64)> {
    use std::io::ErrorKind;
    if !header.starts_with(MAGIC) {
        return Err(ErrorKind::InvalidData.into());
    }
    let first = u64::from_le_bytes(header[8..16].try_into().unwrap());
    let second = u64::from_le_bytes(header[16..].try_into().unwrap());
    let end = (HEADER as u64)
        .checked_add(first)
        .and_then(|n| n.checked_add(second))
        .ok_or(ErrorKind::InvalidData)?;
    match size.cmp(&end) {
        std::cmp::Ordering::Less => Err(ErrorKind::UnexpectedEof.into()),
        std::cmp::Ordering::Greater => Err(ErrorKind::InvalidData.into()),
        std::cmp::Ordering::Equal => Ok((first, second)),
    }
}

/// The object of `program`; with `plain` ([`without_pads`]), which the executor's has, the file
/// ([`join`]) of the two, of each of which a debug link takes parts.
pub(super) fn compile(
    plain: Option<vir::Program>,
    program: &vir::Program,
    opts: &velt_codegen_cl::CodegenOptions,
    compact: bool,
) -> Result<Vec<u8>, String> {
    let Some(plain) = plain else {
        return velt_codegen_llvm::emit_hook_object(program, opts);
    };
    let parts = |p: &vir::Program| velt_codegen_llvm::emit_parts_object(p, opts);
    let (full, catching) = std::thread::scope(|s| {
        let other = s.spawn(|| parts(&plain));
        let catching = parts(program);
        (other.join(), catching)
    });
    let mut full = full.map_err(|_| "compiling it without pads panicked")??;
    if compact {
        let alternative = super::compact::compile(plain, opts, &full)?;
        let pair = join(&full, &alternative);
        // Include the export index and both headers. The checking allocator of a debug
        // compiler changes these sizes and never goes into a release package.
        if !crate::driver::debug_runtime() {
            check_download_size(pair.len() - full.len())?;
        }
        full = pair;
    }
    Ok(join(&full, &catching?))
}

fn check_download_size(extra: usize) -> Result<(), String> {
    if extra > 900_000 {
        return Err(format!(
            "the compact executor adds {extra} bytes to the Linux x64 package (limit 900000)"
        ));
    }
    Ok(())
}

/// Place the program's prebuilt objects under the output lock. Only the executor
/// with a smaller alternative can wait for the other link inputs.
pub(super) fn place(
    sess: &mut Session,
    opts: &BuildOptions,
    target: &str,
    program: &vir::Program,
    objects: &[PathBuf],
) -> Result<(), BuildError> {
    let place =
        OutputPaths::new(&opts.input, opts.output.as_deref(), opts.emit, target).std_objects();
    if sess.turn.is_none() {
        sess.turn = place.lock(sess.verbose);
    }
    // No std object placed: what an earlier build left there goes.
    if sess.std_objects.is_empty() {
        place.clear();
    }
    let catches = catches(program);
    let defer = super::compact::defer(opts, target, catches);
    let pending = defer.then_some(&mut sess.pending_executor);
    let placed = put(&place, objects, catches, pending).map_err(BuildError::Failed)?;
    sess.std_objects.extend(placed);
    if super::stats() {
        crate::style::line(format_args!(
            "velt: prebuilt hooks: {} objects linked",
            objects.len()
        ));
    }
    Ok(())
}

/// Place `objects` (pinned when found) in `place` for the link, as `hook<n>`: of one that comes in
/// two versions ([`join`]), the one for a program that `catches` panics or doesn't. An
/// `Err` is this build's own output directory failing, not the cache.
pub(super) fn put(
    place: &super::Place,
    objects: &[PathBuf],
    catches: bool,
    mut pending: Option<&mut Option<super::compact::Pending>>,
) -> Result<Vec<PathBuf>, String> {
    let one = |(n, from): (usize, &PathBuf)| {
        put_one(
            place,
            &format!("hook{n}"),
            from,
            catches,
            pending.as_deref_mut(),
        )
    };
    objects.iter().enumerate().map(one).collect()
}

/// [`put`] of one object, as `name`.
pub(super) fn put_one(
    place: &super::Place,
    name: &str,
    from: &std::path::Path,
    catches: bool,
    pending: Option<&mut Option<super::compact::Pending>>,
) -> Result<PathBuf, String> {
    let failed = |e: std::io::Error| format!("{}: {e}", from.display());
    let mut file = std::fs::File::open(from).map_err(failed)?;
    let Some(len) = select(&mut file, catches).map_err(failed)? else {
        return place.put_named(name, from);
    };
    if catches || !name.starts_with("hook") || len < HEADER as u64 {
        return place.put_part(name, file, len);
    }
    // Only the plain member of a shipped hook can itself be a pair. Keep the
    // file open at the full object until the linker has the complete input list.
    use std::io::{Read, Seek};
    let mut header = [0; HEADER];
    file.read_exact(&mut header).map_err(failed)?;
    if !header.starts_with(MAGIC) {
        file.seek_relative(-(HEADER as i64)).map_err(failed)?;
        return place.put_part(name, file, len);
    }
    let (full, extra) = lengths(&header, len).map_err(failed)?;
    if let Some(slot) = pending.filter(|s| s.is_none()) {
        *slot = Some(super::compact::Pending {
            name: name.into(),
            file,
            full,
            extra,
        });
        return Ok(place.dir.join(format!("{name}.{}", place.ext)));
    }
    place.put_part(name, file, full)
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
    fn an_oversize_executor_fails_packaging() {
        check_download_size(900_000).unwrap();
        let error = check_download_size(900_001).unwrap_err();
        assert!(error.contains("900001") && error.contains("900000"));
    }

    #[test]
    fn only_a_plain_link_can_defer_an_alternative() {
        let tmp = tempfile::tempdir().unwrap();
        let place = super::super::Place {
            dir: tmp.path().join("placed"),
            ext: "o".into(),
        };
        let from = tmp.path().join("executor");
        let file = join(&join(b"full", &join(b"other", b"bad")), b"pads");
        std::fs::write(&from, file).unwrap();
        let mut pending = None;
        let path = put_one(&place, "hook", &from, true, Some(&mut pending)).unwrap();
        assert!(pending.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), b"pads");
        put_one(&place, "hook", &from, false, None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"full");
        put_one(&place, "hook", &from, false, Some(&mut pending)).unwrap();
        let mut inputs = crate::link::Inputs::new(std::slice::from_ref(&path));
        pending.unwrap().place(&place, &mut inputs, true).unwrap();
        // An unknown alternative always falls back to the full object.
        assert_eq!(std::fs::read(&path).unwrap(), b"full");
    }

    #[test]
    fn a_nested_pair_cannot_borrow_bytes_from_the_cleanup_pads() {
        let tmp = tempfile::tempdir().unwrap();
        let place = super::super::Place {
            dir: tmp.path().join("placed"),
            ext: "o".into(),
        };
        let from = tmp.path().join("executor");
        let mut inner = join(b"full", b"alternative");
        inner.pop();
        std::fs::write(&from, join(&inner, b"pads")).unwrap();
        assert!(put_one(&place, "hook0", &from, false, None).is_err());
        let pads = put_one(&place, "hook0", &from, true, None).unwrap();
        assert_eq!(std::fs::read(pads).unwrap(), b"pads");
    }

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

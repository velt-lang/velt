//! The texts that say where in the source something is (vir `StaticData::position`) after an edit
//! that moved them: a function whose code stayed keeps running, and the objects its code names get
//! the texts the new version has there, so that its messages show where the code is now.

use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::FxHashSet;
use velt_vir::vir::{Const, Function, Program};

use super::DevSession;

/// The zeros after a position's text in a version of `velt dev`: a thread that reads one while the
/// new one is written may take the text of one and the length of the other, which differ by the
/// digits of a line and a column.
const ROOM: usize = 24;

/// The texts of `program`'s positions, by static, with their room.
pub(crate) fn texts(program: &Program) -> rustc_hash::FxHashMap<usize, Vec<u8>> {
    (program.statics.iter().filter(|s| s.position))
        .filter_map(|s| match s.relocs.first() {
            Some((_, Const::Static(t))) => Some(t.0 as usize),
            _ => None,
        })
        .filter_map(|t| Some((t, roomy(&program.statics.get(t)?.bytes))))
        .collect()
}

fn roomy(text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    out.extend([0; ROOM]);
    out
}

/// The positions `func`'s code names, as indices of `program`'s statics.
pub(super) fn named(program: &Program, func: &Function) -> Vec<usize> {
    (velt_vir::fingerprint::positions(program, func).into_iter())
        .map(|s| s.0 as usize)
        .collect()
}

impl DevSession {
    /// Writes the positions of `program` into the objects the running code of its functions names,
    /// but for the functions just `compiled`, whose code names the new ones. `changed`: the
    /// functions lowered again (`None`: every one); no other's positions moved.
    pub(super) fn move_positions(
        &self,
        program: &Program,
        changed: Option<&[usize]>,
        compiled: &FxHashSet<&str>,
    ) {
        let all: Vec<usize>;
        let changed = match changed {
            Some(c) => c,
            None => {
                all = (0..program.funcs.len()).collect();
                &all
            }
        };
        for func in changed.iter().filter_map(|&i| program.funcs.get(i)) {
            let Some(at) = self.positions.get(&func.symbol) else {
                continue;
            };
            if compiled.contains(func.symbol.as_str()) {
                continue;
            }
            let now = named(program, &func.whole());
            if now.len() != at.len() {
                continue;
            }
            for (&address, i) in at.iter().zip(now) {
                write(program, i, address);
            }
        }
    }
}

/// Writes position `i` of `program` into the string object at `address`, one a version of this
/// session defined for a position. Its new text is never freed: running code may hold it.
fn write(program: &Program, i: usize, address: usize) {
    let data = &program.statics[i];
    let text = data.relocs.first().and_then(|(_, target)| match target {
        Const::Static(s) => program.statics.get(s.0 as usize),
        _ => None,
    });
    let (Some(text), Some(Ok(w1))) = (text, data.bytes.get(8..16).map(<[u8; 8]>::try_from)) else {
        return;
    };
    let w1 = u64::from_le_bytes(w1);
    // SAFETY: a version defines a position as a writable 24-byte object aligned to 8 (module.rs),
    // which lives as long as the session; running code only reads it, and these two words are
    // written as atomics.
    let object = unsafe { &*(address as *const [AtomicU64; 3]) };
    let old = object[0].load(Ordering::Relaxed) as *const u8;
    // Of the same length, so that every byte compared is one of the old text's.
    let same = object[1].load(Ordering::Relaxed) == w1
        // SAFETY: as said; the text lives as long as the object.
        && (text.bytes.iter().enumerate()).all(|(k, b)| unsafe { *old.add(k) } == *b);
    if same {
        return;
    }
    let new: &'static [u8] = Box::leak(roomy(&text.bytes).into_boxed_slice());
    object[0].store(new.as_ptr() as u64, Ordering::Release);
    object[1].store(w1, Ordering::Release);
}

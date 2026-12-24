//! One question answered otherwise (#5249), to see what depends on it: with
//! `VELT_ASKED_FLIP=kind:n:k` the questions of a kind about every `n`th thing, by a hash, get
//! another answer ([`Say::other`]) wherever they are asked. The program that comes out is wrong,
//! and is only compared with the one lowered as it is: they differ in what one question answers,
//! so a function whose code differs asked it.

use std::hash::{Hash, Hasher};

use super::record::{Said, RECORDS};

struct Flip {
    kind: String,
    every: u64,
    which: u64,
}

fn asked_for() -> Option<Flip> {
    let v = std::env::var("VELT_ASKED_FLIP").ok()?;
    let mut parts = v.split(':');
    Some(Flip {
        kind: parts.next()?.to_string(),
        every: parts.next()?.parse().ok().filter(|&n| n > 0)?,
        which: parts.next()?.parse().ok()?,
    })
}

thread_local! {
    static FLIP: Option<Flip> = asked_for();
}

/// Is some question answered otherwise?
#[inline(always)]
pub(super) fn on() -> bool {
    RECORDS && FLIP.with(Option::is_some)
}

/// Is question `what` about `of` one of those?
#[inline(always)]
pub(super) fn flips(what: &str, of: impl FnOnce() -> Said) -> bool {
    on() && flips_this(what, of)
}

#[cold]
#[inline(never)]
fn flips_this(what: &str, of: impl FnOnce() -> Said) -> bool {
    FLIP.with(|f| {
        let Some(f) = f.as_ref().filter(|f| f.kind == what) else {
            return false;
        };
        let mut h = rustc_hash::FxHasher::default();
        of().hash(&mut h);
        h.finish() % f.every == f.which
    })
}

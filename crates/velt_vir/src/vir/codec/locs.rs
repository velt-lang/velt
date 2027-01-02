//! The places of a function's statements ([`Function::locs`]) as runs of the same one.

use super::*;

/// [`Function::locs`]: each block's number of them, and before the first of a run how long it is, over
/// the ends of blocks too, and which.
pub(super) fn enc_locs(locs: &[Vec<Option<SrcLoc>>], w: &mut Writer) {
    w.int(locs.len() as u64);
    let mut left = 0;
    for (b, block) in locs.iter().enumerate() {
        w.int(block.len() as u64);
        let mut at = 0;
        while let Some(loc) = block.get(at) {
            if left == 0 {
                left = run_of(locs, b, at);
                w.int(left as u64);
                loc.enc(w);
            }
            let here = left.min(block.len() - at);
            (at, left) = (at + here, left - here);
        }
    }
}

/// How many in a row are the one block `b` has at `at`.
fn run_of(locs: &[Vec<Option<SrcLoc>>], b: usize, at: usize) -> usize {
    let loc = locs[b][at];
    let mut n = 0;
    let mut rest = &locs[b][at..];
    for next in &locs[b + 1..] {
        match rest.iter().position(|l| *l != loc) {
            Some(end) => return n + end,
            None => n += rest.len(),
        }
        rest = next;
    }
    n + rest.iter().position(|l| *l != loc).unwrap_or(rest.len())
}

/// What [`enc_locs`] wrote. There is one for each statement and each block's end, which take a byte each
/// at least: more of them than there were bytes can't be true.
pub(super) fn dec_locs(r: &mut Reader) -> Vec<Vec<Option<SrcLoc>>> {
    let blocks = r.length();
    let mut out = Vec::with_capacity(blocks.min(RESERVE / size_of::<Vec<Option<SrcLoc>>>()));
    let (mut left, mut loc) = (0, None);
    for _ in 0..blocks {
        let n = r.counted();
        let mut block = Vec::with_capacity(n);
        while block.len() < n {
            if left == 0 {
                (left, loc) = (usize::try_from(r.int()).unwrap_or(0), Codec::dec(r));
                if left == 0 || r.failed {
                    r.fail();
                    return vec![];
                }
            }
            let here = left.min(n - block.len());
            block.resize(block.len() + here, loc);
            left -= here;
        }
        out.push(block);
    }
    if left > 0 {
        r.fail();
    }
    out
}

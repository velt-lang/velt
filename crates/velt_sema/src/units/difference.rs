//! A unit as its difference to another, for a toolchain that carries both: std's unit with a
//! package in it is std's own nearly byte for byte, in pieces that moved.
//!
//! [`make`] writes the pieces of the base to copy and the bytes between them, [`apply`] puts the
//! unit together. What comes out is checked against the whole unit's length and checksum, so a
//! difference that was cut off or damaged, or one to another base, gives nothing.

use std::hash::Hasher;

use rustc_hash::FxHashMap;

/// The version of the form: the first bytes of every difference.
const FORMAT: &[u8; 8] = b"vdiff\x00\x00\x01";

/// What is looked up in the base, in bytes.
const PIECE: usize = 16;

/// The base's pieces are noted at each multiple of this.
const STEP: usize = 8;

/// The shortest piece to go on with where the last one ended, after a value that differs: most of
/// what differs is a number here and there, and the pieces between them are short.
const GOES_ON: usize = 6;

fn checksum(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

fn piece(bytes: &[u8], at: usize) -> Option<u128> {
    let piece = bytes.get(at..at + PIECE)?;
    Some(u128::from_le_bytes(piece.try_into().ok()?))
}

/// How many bytes `a` and `b` start with in common.
fn common(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

fn put(out: &mut Vec<u8>, mut n: usize) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// How far `to` is from `from`, forwards or back, small for a short way.
fn way(from: usize, to: usize) -> usize {
    match to >= from {
        true => (to - from) << 1,
        false => ((from - to) << 1) - 1,
    }
}

/// The place [`way`] was made for.
fn gone(from: usize, way: usize) -> Option<usize> {
    match way & 1 {
        0 => from.checked_add(way >> 1),
        _ => from.checked_sub((way >> 1) + 1),
    }
}

/// `unit` as the difference to `base`: after [`FORMAT`] the lengths of the base, of the unit and
/// of the pieces' list, and the unit's checksum; the list, for each piece how many new bytes come
/// before it, where it is from the end of the last one, and its length; then the new bytes. The two
/// kinds stand apart as a download is compressed, which does better so.
pub(crate) fn make(base: &[u8], unit: &[u8]) -> Vec<u8> {
    let mut places: FxHashMap<u128, Vec<usize>> = FxHashMap::default();
    for at in (0..base.len()).step_by(STEP) {
        if let Some(p) = piece(base, at) {
            places.entry(p).or_default().push(at);
        }
    }
    let (mut list, mut new) = (vec![], vec![]);
    // What is written so far, and where in the base the last piece ended.
    let (mut done, mut after, mut at) = (0, 0, 0);
    while at < unit.len() {
        let next = after + (at - done);
        let mut best = (0, 0);
        let goes_on = base.get(next..).map_or(0, |b| common(&unit[at..], b));
        if goes_on >= GOES_ON {
            best = (goes_on, next);
        }
        let known = piece(unit, at).and_then(|p| places.get(&p));
        if let Some(known) = known.filter(|_| goes_on < 2 * PIECE) {
            // Of many the ones nearby: what stood together mostly still does.
            let i = known.partition_point(|&p| p < next);
            for &from in &known[i.saturating_sub(2)..known.len().min(i + 2)] {
                let len = common(&unit[at..], &base[from..]);
                if len > best.0 {
                    best = (len, from);
                }
            }
        }
        let (len, from) = best;
        if len == 0 {
            at += 1;
            continue;
        }
        let back = (unit[done..at].iter().rev())
            .zip(base[..from].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (start, from, len) = (at - back, from - back, len + back);
        put(&mut list, start - done);
        put(&mut list, way(after, from));
        put(&mut list, len);
        new.extend_from_slice(&unit[done..start]);
        at = start + len;
        (done, after) = (at, from + len);
    }
    new.extend_from_slice(&unit[done..]);
    let mut out = FORMAT.to_vec();
    for n in [base.len(), unit.len(), list.len()] {
        out.extend((n as u64).to_le_bytes());
    }
    out.extend(checksum(unit).to_le_bytes());
    out.extend(list);
    out.extend(new);
    out
}

/// Reads what [`make`] wrote; nothing past its end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (read, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(read)
    }

    fn word(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    fn length(&mut self) -> Option<usize> {
        usize::try_from(self.word()?).ok()
    }

    fn number(&mut self) -> Option<usize> {
        let mut n = 0u64;
        for shift in (0..63).step_by(7) {
            let byte = self.bytes(1)?[0];
            n |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return usize::try_from(n).ok();
            }
        }
        None
    }
}

/// The unit that `difference` is of, from the `base` it was made for; `None` when it is damaged or
/// of another base.
pub(crate) fn apply(base: &[u8], difference: &[u8]) -> Option<Vec<u8>> {
    let mut new = Reader(difference.strip_prefix(FORMAT.as_slice())?);
    let (base_len, len, list) = (new.length()?, new.length()?, new.length()?);
    let sum = new.word()?;
    let mut list = Reader(new.bytes(list)?);
    if base_len != base.len() {
        return None;
    }
    // Grown as it fills: a damaged length asks for no memory.
    let mut unit = Vec::with_capacity(len.min(2 * base.len()));
    let mut after = 0;
    while !list.0.is_empty() {
        let n = list.number()?;
        unit.extend_from_slice(new.bytes(n)?);
        let from = gone(after, list.number()?)?;
        after = from.checked_add(list.number()?)?;
        let piece = base.get(from..after)?;
        if piece.len() > len.checked_sub(unit.len())? {
            return None;
        }
        unit.extend_from_slice(piece);
    }
    unit.extend_from_slice(new.0);
    (unit.len() == len && checksum(&unit) == sum).then_some(unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes without a pattern.
    fn noise(seed: u64, n: usize) -> Vec<u8> {
        let mut x = seed;
        let next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        };
        std::iter::repeat_with(next).take(n).collect()
    }

    fn base_and_unit() -> (Vec<u8>, Vec<u8>) {
        let base = noise(7, 20_000);
        let unit = [
            &noise(8, 33),
            &base[5_001..9_000],
            &noise(9, 1),
            &base[9_001..20_000],
            &base[..5_003],
            &noise(10, 700),
        ]
        .concat();
        (base, unit)
    }

    #[test]
    fn a_unit_comes_out_as_it_went_in() {
        let (base, unit) = base_and_unit();
        let made = make(&base, &unit);
        assert!(made.len() < 800, "{}", made.len());
        assert!(apply(&base, &made).as_ref() == Some(&unit));
        for (base, unit) in [
            (&base[..], &base[..]),
            (&base, &[]),
            (&[], &unit),
            (&base[..3], b"ab"),
        ] {
            assert!(apply(base, &make(base, unit)).as_deref() == Some(unit));
        }
    }

    #[test]
    fn a_damaged_one_gives_nothing() {
        let (base, unit) = base_and_unit();
        let made = make(&base, &unit);
        for end in 0..made.len() {
            assert!(apply(&base, &made[..end]).is_none(), "cut off at {end}");
        }
        for at in 0..made.len() {
            for bit in 0..8 {
                let mut damaged = made.clone();
                damaged[at] ^= 1 << bit;
                assert!(apply(&base, &damaged).is_none(), "bit {bit} of byte {at}");
            }
        }
        assert!(apply(&base, &[&made[..], &[0]].concat()).is_none());
    }

    #[test]
    fn one_of_another_base_gives_nothing() {
        let (base, unit) = base_and_unit();
        let made = make(&base, &unit);
        let mut other = base.clone();
        other[6_000] ^= 1;
        assert!(apply(&other, &made).is_none());
        assert!(apply(&base[1..], &made).is_none());
    }
}

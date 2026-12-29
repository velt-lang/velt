//! An integer of 128 bits that doesn't make what holds it larger.

use std::fmt;

/// A `u128` in 8-byte aligned words. A `u128` itself has to stand at a multiple of 16 bytes, and with
/// it every node that may hold one: a tree's expressions, all of them, for the few integers.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct U128([u64; 2]);

impl U128 {
    pub const fn new(v: u128) -> U128 {
        U128([v as u64, (v >> 64) as u64])
    }

    pub const fn get(self) -> u128 {
        (self.0[1] as u128) << 64 | self.0[0] as u128
    }
}

impl From<u128> for U128 {
    fn from(v: u128) -> U128 {
        U128::new(v)
    }
}

impl fmt::Debug for U128 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

impl fmt::Display for U128 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::U128;

    #[test]
    fn keeps_every_value_in_eight_byte_words() {
        let edges = [0, 1, u64::MAX.into(), u128::from(u64::MAX) + 1, u128::MAX];
        for v in edges {
            let kept = U128::new(v);
            assert_eq!(kept.get(), v);
            assert_eq!(format!("{kept} {kept:?}"), format!("{v} {v}"));
        }
        assert_eq!(std::mem::align_of::<U128>(), 8);
    }
}

//! The value of an integer constant.

use std::fmt;

/// An `i128` in 8-byte aligned words. An `i128` itself has to stand at a multiple of 16 bytes,
/// which made every operand, and so every statement and terminator of a program, larger than what
/// is in it: a lowered program is mostly these.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Int([u64; 2]);

impl Int {
    pub const fn new(v: i128) -> Int {
        Int([v as u64, (v >> 64) as u64])
    }

    pub const fn get(self) -> i128 {
        (self.0[1] as i128) << 64 | self.0[0] as i128
    }
}

impl PartialEq<i128> for Int {
    fn eq(&self, other: &i128) -> bool {
        self.get() == *other
    }
}

impl fmt::Debug for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_every_value() {
        let edges = [
            0,
            1,
            -1,
            i128::from(i64::MIN),
            i128::from(i64::MAX),
            i128::from(u64::MAX),
            i128::from(u64::MAX) + 1,
            -i128::from(u64::MAX) - 1,
            i128::MIN,
            i128::MAX,
        ];
        for v in edges {
            assert_eq!(Int::new(v).get(), v);
            assert_eq!(
                format!("{:?} {}", Int::new(v), Int::new(v)),
                format!("{v} {v}")
            );
        }
    }

    /// What a program's memory is made of (a debug build of a large program holds hundreds of
    /// thousands of each).
    #[test]
    fn the_parts_of_a_program_stay_small() {
        use crate::vir::{BasicBlock, LocalDecl, Operand, Stmt};
        use std::mem::size_of;
        assert!(size_of::<Operand>() <= 40);
        assert!(size_of::<Stmt>() <= 128);
        assert!(size_of::<BasicBlock>() <= 112);
        assert!(size_of::<LocalDecl>() <= 48);
    }
}

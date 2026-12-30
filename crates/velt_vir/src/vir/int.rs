//! The value of an integer constant.

use std::fmt;

/// The value of an integer constant: 96 bits, of which the types there are need 65 (any `i64`, any
/// `u64`): the low 64 and the high 32. Packed to 4-byte alignment it leaves an operand 24 bytes; an
/// `i128` has to stand at a multiple of 16, and as two 8-byte words made it 40. A lowered program is
/// mostly operands.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C, packed(4))]
pub struct Int {
    low: u64,
    high: i32,
}

impl Int {
    pub const fn new(v: i128) -> Int {
        match Int::of(v) {
            Some(int) => int,
            None => panic!("ICE: an integer constant of more than 96 bits"),
        }
    }

    /// `v`, if it has no more than 96 bits.
    pub const fn of(v: i128) -> Option<Int> {
        let int = Int {
            low: v as u64,
            high: (v >> 64) as i32,
        };
        if int.get() == v {
            Some(int)
        } else {
            None
        }
    }

    pub const fn get(self) -> i128 {
        (self.high as i128) << 64 | self.low as i128
    }
}

/// What a program's memory is made of: a large one holds millions of each.
#[cfg(target_pointer_width = "64")]
const _: () = {
    use super::{Const, Operand, Rvalue, Stmt};
    assert!(size_of::<Const>() == 16 && size_of::<Operand>() == 24);
    assert!(size_of::<Rvalue>() == 56 && size_of::<Stmt>() == 80);
};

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
            i128::from(u64::MAX) << 31,
            -(1 << 95),
            (1 << 95) - 1,
        ];
        for v in edges {
            assert_eq!(Int::new(v).get(), v);
            assert_eq!(
                format!("{:?} {}", Int::new(v), Int::new(v)),
                format!("{v} {v}")
            );
        }
    }

    #[test]
    fn holds_no_more_than_96_bits() {
        for v in [1 << 95, -(1 << 95) - 1, i128::MIN, i128::MAX] {
            assert_eq!(Int::of(v), None);
        }
    }

    /// What a program's memory is made of (a debug build of a large program holds hundreds of
    /// thousands of each).
    #[test]
    fn the_parts_of_a_program_stay_small() {
        use crate::vir::{BasicBlock, LocalDecl, Operand, Stmt};
        use std::mem::size_of;
        assert!(size_of::<Operand>() <= 24);
        assert!(size_of::<Stmt>() <= 80);
        assert!(size_of::<BasicBlock>() <= 112);
        assert!(size_of::<LocalDecl>() <= 48);
    }
}

//! The value of an integer constant.

use std::fmt;

/// An integer constant of any type.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Int(i128);

impl Int {
    pub const fn new(v: i128) -> Int {
        Int(v)
    }

    pub const fn get(self) -> i128 {
        self.0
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
}

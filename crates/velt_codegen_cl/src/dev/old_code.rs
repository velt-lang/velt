//! How much code of old versions a session has kept. Nothing knows when the last call of an old
//! function returns, so the code of a swap stays for the life of the process, and the host restarts
//! once there is much of it.

/// The swaps a session always has before it restarts, however large they are.
const SWAPS: u32 = 200;
/// The functions compiled in swaps after which it restarts. Of a program a few functions of which
/// change with each save, that is thousands of saves: a value that is dragged is a save every few
/// milliseconds, and a restart in the middle loses the program's state.
const FUNCTIONS: usize = 20_000;
/// A swap has pages of its own, however few functions it has: it counts as this many.
const LEAST: usize = 10;

/// The swaps of a session so far.
#[derive(Default)]
pub(super) struct OldCode {
    swaps: u32,
    functions: usize,
}

impl OldCode {
    /// One more swap, of `functions`.
    pub fn add(&mut self, functions: usize) {
        self.swaps += 1;
        self.functions += functions.max(LEAST);
    }

    /// How many there were.
    pub fn swaps(&self) -> u32 {
        self.swaps
    }

    /// Why the host restarts now, once there is too much.
    pub fn full(&self) -> Option<String> {
        (self.swaps >= SWAPS && self.functions >= FUNCTIONS)
            .then(|| format!("reclaiming the memory of {} hot swaps", self.swaps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many swaps of `functions` a session has before it restarts.
    fn swaps(functions: usize) -> u32 {
        let mut old = OldCode::default();
        while old.full().is_none() {
            old.add(functions);
        }
        old.swaps()
    }

    #[test]
    fn small_swaps_leave_room_for_more_of_them() {
        assert_eq!(swaps(1), 2000);
        assert_eq!(swaps(10), 2000);
        assert_eq!(swaps(40), 500);
        assert_eq!(swaps(100), 200);
        assert_eq!(swaps(5000), 200);
    }
}

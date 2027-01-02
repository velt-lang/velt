//! How much memory the swaps of a session have kept. Nothing knows when the last call of an old
//! function returns, so the code of a swap stays for the life of the process, and the host restarts
//! once there is much of it.

/// The swaps a session always has before it restarts, however large they are.
const SWAPS: u32 = 200;
/// The bytes kept after which it restarts. Of a program a few small functions of which change with
/// each save, that is thousands of saves: a value that is dragged is a save every few milliseconds,
/// and a restart in the middle loses the program's state.
const BYTES: usize = 128 << 20;
/// What a swap keeps however little code it has: pages of its own for the code and the data, and the
/// process's notes of them.
const LEAST: usize = 48 << 10;

/// The swaps of a session so far.
#[derive(Default)]
pub(super) struct OldCode {
    swaps: u32,
    bytes: usize,
    retired: usize,
    /// The notes of names that are gone (`left.rs`).
    left: usize,
}

impl super::DevSession {
    /// The current size of all records kept for names that went away.
    /// A record is shared by every swap since that name first left.
    pub fn retired_bytes_are(&mut self, bytes: usize) {
        self.old_code.retired = bytes;
    }
}

impl OldCode {
    /// One more swap, which keeps `bytes`.
    pub fn add(&mut self, bytes: usize) {
        self.swaps += 1;
        self.bytes += bytes + LEAST;
    }

    /// The size of the notes of what earlier versions had, whose code is among the bytes already.
    pub fn left_bytes_are(&mut self, bytes: usize) {
        self.left = bytes;
    }

    /// How many there were.
    pub fn swaps(&self) -> u32 {
        self.swaps
    }

    /// The bytes they keep.
    pub fn bytes(&self) -> usize {
        (self.bytes)
            .saturating_add(self.retired)
            .saturating_add(self.left)
    }

    /// Why the host restarts now, once there is too much.
    pub fn full(&self) -> Option<String> {
        (self.swaps >= SWAPS && self.bytes() >= BYTES)
            .then(|| format!("reclaiming the memory of {} hot swaps", self.swaps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many swaps that keep `bytes` a session has before it restarts.
    fn swaps(bytes: usize) -> u32 {
        let mut old = OldCode::default();
        while old.full().is_none() {
            old.add(bytes);
        }
        old.swaps()
    }

    #[test]
    fn retired_names_count_towards_the_same_limit() {
        let mut old = OldCode::default();
        for _ in 0..SWAPS {
            old.add(0);
        }
        old.retired = BYTES - old.bytes() - 1;
        assert!(old.full().is_none());
        old.left_bytes_are(1);
        assert!(old.full().is_some());
    }

    #[test]
    fn small_swaps_leave_room_for_more_of_them() {
        assert!(swaps(1 << 10) > 2000);
        assert!((1000..1500).contains(&swaps(64 << 10)));
        assert_eq!(swaps(700 << 10), 200);
        assert_eq!(swaps(4 << 20), 200);
    }
}

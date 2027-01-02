use std::cell::Cell;

use super::Rounds;
use crate::hir::DefId;

thread_local! {
    /// How often a reader was compared with another.
    pub(super) static COMPARED: Cell<u64> = const { Cell::new(0) };
}

/// The comparisons it takes to note `n` functions as readers of one definition, each twice.
fn noting(n: usize) -> u64 {
    let before = COMPARED.get();
    let mut rounds = Rounds::new(n, []);
    for reader in (0..n).chain(0..n) {
        rounds.read(reader, DefId(0));
    }
    let compared = COMPARED.get() - before;
    assert_eq!(rounds.readers(DefId(0)).count(), n);
    compared
}

/// Every function of a wide file may call one method of std: noting the next reader doesn't look
/// through those before it, which would be 8 times as many comparisons for each.
#[test]
fn a_reader_is_noted_without_a_search_through_the_others() {
    let (few, many) = (noting(1_000), noting(8_000));
    assert!(
        few < 4_000 && many < 32_000,
        "{few} for 1,000, {many} for 8,000"
    );
}

/// A change is seen by the readers after the one visited in the same round, and by the others in the
/// next one, each once and in the functions' order.
#[test]
fn a_change_brings_its_readers_back_in_order() {
    let d = DefId(7);
    let mut rounds = Rounds::new(6, [(5, d), (1, d), (1, d)]);
    let mut visits = vec![];
    while let Some(at) = rounds.pop() {
        visits.push(at);
        if visits.len() == 3 {
            rounds.read(0, d);
            rounds.read(4, d);
            rounds.read(4, d);
        }
        // (While the function at 3 is visited for the first time.)
        if visits.len() == 4 {
            rounds.changed(d);
        }
    }
    assert_eq!(visits, [0, 1, 2, 3, 4, 5, 0, 1]);
}

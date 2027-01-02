//! The rows of the hook table for the debug check of captured variables' cells under the executor in
//! Velt (std/lang/hooks/sched_cells.velt, #2832). Kept apart from the rest of the table ([`super`]),
//! which [`with_cell_hooks`] gives to `with_transfer_hooks!` with these rows after it.

/// `with_transfer_hooks!` over the rows given, then the cell check's.
macro_rules! with_cell_hooks {
    ($($rows:tt)*) => {
        with_transfer_hooks! {
            $($rows)*
            // sched_cells.velt: the debug cell check under the executor in Velt (debug builds).
            /// A new cell (`(cell, name)`), a use, a hand-over to another task (`(cell)`), a fresh copy
            /// for another task (`(cell, from)`) and a free (velt_vir `lower/cells.rs`).
            sched_cell_new => lang_hooks_sched_cells, "schedCellNew", sig((usize, &string) -> void), lowered, prebuilt;
            sched_cell_use => lang_hooks_sched_cells, "schedCellUse", sig((usize) -> void), lowered, prebuilt;
            sched_cell_give => lang_hooks_sched_cells, "schedCellGive", sig((usize) -> void), lowered, prebuilt;
            sched_cell_copy => lang_hooks_sched_cells, "schedCellCopy", sig((usize, usize) -> void), lowered, prebuilt;
            sched_cell_free => lang_hooks_sched_cells, "schedCellFree", sig((usize) -> void), lowered, prebuilt;
            /// `(on)`: a call whose promise goes to another task is being made (1), or no more (0).
            sched_cell_handing => lang_hooks_sched_cells, "schedCellHanding", sig((u8) -> void), lowered, prebuilt;
            /// `(on)`: this thread took a lock whose callback it runs (1), or is about to release it (0).
            sched_cell_locked => lang_hooks_sched_cells, "schedCellLocked", sig((u8) -> void), lowered, prebuilt;
        }
    };
}

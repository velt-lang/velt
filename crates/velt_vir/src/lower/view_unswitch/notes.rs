//! What lowering notes of a function's accesses to arrays and tuples that may be views, for the copies of
//! its loops and runs (module docs of view_unswitch).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::lower::FnLower;
use crate::vir::{self, BlockId, Local, Operand, Place, Proj, Ty};

/// What lowering noted for [`FnLower::version_view_loops`].
#[derive(Default)]
pub(in crate::lower) struct ViewLoops {
    /// The view bit tests: the `Bool` local holding the result, the local holding the box
    /// whose header it read with the header's type (when a local holds it).
    pub(in crate::lower) tests: Vec<(Local, Option<(Local, Ty)>)>,
    /// The tests of an element access's index against the header's length, whose false side
    /// tests the view bit (array_view_index.rs).
    pub(in crate::lower) slows: FxHashSet<Local>,
    /// The tests of a header's length against 0, whose false side is a plain array's (a view's
    /// own header has length 0).
    pub(in crate::lower) zeros: FxHashSet<Local>,
    /// Those of `tests` that ask whether the array is empty, as a view's header is: a plain array may be
    /// too, and then nothing more is done.
    pub(in crate::lower) asks: FxHashSet<Local>,
    /// The bounds check behind each of `slows`, by its test: of the plain array's length again, or of
    /// a view's.
    pub(in crate::lower) again: FxHashMap<Local, Local>,
    /// The range error of a plain array past its length, by the test in `slows`: a block nothing leads
    /// to, for the copies.
    pub(in crate::lower) past: FxHashMap<Local, BlockId>,
    /// The next bounds check lowered is the one behind this test of an element access.
    pending: Option<Local>,
    /// The header each of the tests above read.
    pub(in crate::lower) hdrs: FxHashMap<Local, Place>,
    /// The quiet functions called directly (quiet.rs), each an instance of its definition,
    /// and whether the instance takes its caller's location as a last argument (track_caller.rs).
    pub(in crate::lower) quiet: FxHashMap<vir::FuncId, (velt_sema::hir::DefId, bool)>,
    /// The loops lowered: their header (the block entered from before the loop) and the
    /// range of blocks made while lowering them.
    pub(in crate::lower) loops: Vec<(BlockId, u32, u32)>,
    /// The view word tests of tuple views (tuple_view.rs): false in a copy entered while no
    /// tuple view is alive (module docs, "Tuple views").
    pub(in crate::lower) tuples: FxHashSet<Local>,
    /// The drop glue called directly whose drop runs no code (`Cx::drop_runs_no_code`): a
    /// call of it makes no tuple view.
    pub(in crate::lower) silent: FxHashSet<vir::FuncId>,
}

impl FnLower<'_, '_> {
    /// The test `is` reads the view bit of the header at `hdr`. A branch on it must go to its
    /// first target for a view (the copy of a versioned loop goes to the second).
    pub(in crate::lower) fn note_view_test(&mut self, hdr: &Place, is: &Operand) {
        let Operand::Copy(Place { local, proj }) = is else {
            return;
        };
        if !proj.is_empty() {
            return;
        }
        let held = match &hdr.proj[..] {
            [Proj::Deref(t)] if self.locals[hdr.local.0 as usize].ty == Ty::Ptr => {
                Some((hdr.local, *t))
            }
            _ => None,
        };
        self.view_loops.tests.push((*local, held));
        self.view_loops.hdrs.insert(*local, hdr.clone());
    }

    /// The test `empty` asks whether the array of the header at `hdr` is empty (`view_asked`).
    pub(in crate::lower) fn note_view_ask(&mut self, hdr: &Place, empty: &Operand) {
        self.note_view_test(hdr, empty);
        if let Operand::Copy(Place { local, .. }) = empty {
            self.view_loops.asks.insert(*local);
        }
    }

    /// The test `inb` is an element access's `i < len` of the header at `hdr`, whose false side
    /// tests the view bit.
    pub(in crate::lower) fn note_view_slow(&mut self, hdr: &Place, inb: &Operand) {
        if let Operand::Copy(Place { local, proj }) = inb {
            if proj.is_empty() {
                self.view_loops.slows.insert(*local);
                self.view_loops.hdrs.insert(*local, hdr.clone());
            }
        }
    }

    /// The block `past` is the range error of a plain array where the test `inb` is false.
    pub(in crate::lower) fn note_view_past(&mut self, inb: &Operand, past: BlockId) {
        if let Operand::Copy(Place { local, .. }) = inb {
            self.view_loops.past.insert(*local, past);
        }
    }

    /// The next bounds check ([`Self::note_view_check`]) is the one behind the test `inb`.
    pub(in crate::lower) fn view_check_next(&mut self, inb: &Operand) {
        if let Operand::Copy(Place { local, .. }) = inb {
            self.view_loops.pending = Some(*local);
        }
    }

    /// The test `ok` is a bounds check.
    pub(in crate::lower) fn note_view_check(&mut self, ok: &Operand) {
        if let (Some(slow), Operand::Copy(p)) = (self.view_loops.pending.take(), ok) {
            self.view_loops.again.insert(p.local, slow);
        }
    }

    /// `f`, an instance of `def`, is a quiet function called directly (`by_arg`: its last
    /// argument is the caller's location).
    pub(in crate::lower) fn note_quiet_call(
        &mut self,
        f: vir::FuncId,
        def: velt_sema::hir::DefId,
        by_arg: bool,
    ) {
        if !self.cx.boxing.array_views.is_empty() || !self.cx.boxing.tuple_views.is_empty() {
            self.view_loops.quiet.insert(f, (def, by_arg));
        }
    }

    /// The test `empty` is the header at `hdr`'s `length == 0`.
    pub(in crate::lower) fn note_view_zero(&mut self, hdr: &Place, empty: &Operand) {
        if let Operand::Copy(Place { local, proj }) = empty {
            if proj.is_empty() {
                self.view_loops.zeros.insert(*local);
                self.view_loops.hdrs.insert(*local, hdr.clone());
            }
        }
    }

    /// The test `is` reads a tuple view's word (tuple_view.rs). A branch on it must go to its
    /// first target for a view.
    pub(in crate::lower) fn note_tuple_view_test(&mut self, is: &Operand) {
        if let Operand::Copy(Place { local, proj }) = is {
            if proj.is_empty() {
                self.view_loops.tuples.insert(*local);
            }
        }
    }

    /// The drop glue `f` of `ty` is called directly: in a program with tuple views, a call of
    /// it makes none when the drop runs no code.
    pub(in crate::lower) fn note_drop_call(&mut self, f: vir::FuncId, ty: velt_sema::hir::TyId) {
        if !self.cx.boxing.tuple_views.is_empty() && self.cx.drop_runs_no_code(ty) {
            self.view_loops.silent.insert(f);
        }
    }
}

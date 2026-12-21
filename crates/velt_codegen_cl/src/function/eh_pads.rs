//! Calls with cleanup pads in an object for Windows x64 (crate::eh_pads): a plain call tagged with
//! `PAD_TAG`, then a check of the object's slot. The slot holds this frame's `rbp` only when the
//! frame's language handler unwound to this call; then the call goes to the pad with the
//! exception object (kept for `velt_eh_resume`, which raises it again).

use cranelift_codegen::ir::{self, condcodes::IntCC, types, DebugTag, InstBuilder, MemFlags};
use velt_vir::vir::{BlockId, Callee};

use super::Translator;
use crate::eh_pads::{SehPads, PAD_TAG};
use crate::CodegenResult;

/// `EXCEPTION_NONCONTINUABLE`, as std raises it.
const NONCONTINUABLE: i64 = 1;

impl Translator<'_, '_> {
    /// The module's cleanup pads and the pad of a call with the unwind edge `unwind`, if the call
    /// is a plain call and a check: one of a Velt function or a function value, in an object for
    /// Windows x64, not in a function C calls (an unwind stops before it).
    pub(super) fn checked_pad(
        &self,
        callee: &Callee,
        unwind: Option<BlockId>,
    ) -> Option<(SehPads, BlockId)> {
        let pads = self
            .decls
            .seh_pads
            .filter(|_| !self.function.stops_unwind)?;
        let pad = unwind?;
        velt_vir::eh::may_unwind(callee).then_some((pads, pad))
    }

    /// `callee(args)` and the check after it, which goes to `pad`'s landing block when the
    /// handler unwound to this call; continues in a new block. The call's result, if any.
    pub(super) fn checked_call(
        &mut self,
        callee: &Callee,
        args: &[ir::Value],
        pad: BlockId,
        pads: SehPads,
    ) -> CodegenResult<Option<ir::Value>> {
        let inst = self.emit_call(callee, args)?;
        (self.builder.func.debug_tags).set(inst, [DebugTag::User(PAD_TAG)]);
        let result = self.builder.inst_results(inst).first().copied();
        let flags = MemFlags::trusted();
        let slot = self.slot_address(pads);
        let frame = self.builder.ins().load(types::I64, flags, slot, 0);
        let (ok, unwound) = (self.builder.create_block(), self.builder.create_block());
        self.builder.ins().brif(frame, unwound, &[], ok, &[]);
        let landing = self.landing(pad, pads)?;
        self.builder.set_cold_block(unwound);
        self.builder.switch_to_block(unwound);
        let rbp = self.builder.ins().get_frame_pointer(types::I64);
        let mine = self.builder.ins().icmp(IntCC::Equal, frame, rbp);
        self.builder.ins().brif(mine, landing, &[], ok, &[]);
        self.builder.switch_to_block(ok);
        Ok(result)
    }

    /// The block a check goes to for `pad`: it takes the object from the slot, clears the slot
    /// and goes to the pad. One per pad; the current block must be filled.
    fn landing(&mut self, pad: BlockId, pads: SehPads) -> CodegenResult<ir::Block> {
        if let Some(&b) = self.landings.get(&pad.0) {
            return Ok(b);
        }
        let b = self.builder.create_block();
        self.landings.insert(pad.0, b);
        self.builder.set_cold_block(b);
        self.builder.switch_to_block(b);
        let flags = MemFlags::trusted();
        let slot = self.slot_address(pads);
        let object = self.builder.ins().load(types::I64, flags, slot, 8);
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().store(flags, zero, slot, 0);
        let exn = self.exn_var();
        self.builder.def_var(exn, object);
        let pad_block = self.block(pad)?;
        self.builder.ins().jump(pad_block, &[]);
        Ok(b)
    }

    /// `velt_eh_resume` here: `RaiseException(SEH_CODE, EXCEPTION_NONCONTINUABLE, 1, &object)`
    /// of the object the landing block took (the object's own address is its word at 8,
    /// unwind_seh.velt), which doesn't return.
    pub(super) fn checked_resume(&mut self, pads: SehPads) {
        let exn = self.exn_var();
        let object = self.builder.use_var(exn);
        let param = self.builder.ins().iadd_imm(object, 8);
        let code = self
            .builder
            .ins()
            .iconst(types::I32, i64::from(velt_vir::eh::SEH_CODE));
        let flags = self.builder.ins().iconst(types::I32, NONCONTINUABLE);
        let count = self.builder.ins().iconst(types::I32, 1);
        let raise = self.func_ref(pads.raise);
        self.builder.ins().call(raise, &[code, flags, count, param]);
        self.builder.ins().trap(ir::TrapCode::unwrap_user(1));
    }

    /// The address of the slot on this thread.
    fn slot_address(&mut self, pads: SehPads) -> ir::Value {
        let gv = match self.data_refs.get(&pads.slot) {
            Some(g) => *g,
            None => {
                let g = self
                    .module
                    .declare_data_in_func(pads.slot, self.builder.func);
                self.data_refs.insert(pads.slot, g);
                g
            }
        };
        self.builder.ins().tls_value(types::I64, gv)
    }
}

//! Calls with cleanup pads on Windows x64 (crate::eh_pads): a plain call tagged with `PAD_TAG`, then
//! a check of the function's slot for the exception object. It holds one only when the frame's
//! language handler unwound to this call; then the call goes to the pad with the object (kept for
//! `velt_eh_resume`, which raises it again).

use cranelift_codegen::ir::{self, types, DebugTag, InstBuilder};
use cranelift_codegen::ir::{StackSlotData, StackSlotKey, StackSlotKind};
use velt_vir::vir::{BlockId, Callee, Terminator};

use super::Translator;
use crate::eh_pads::{PAD_TAG, SLOT_KEY};
use crate::ids::Func;
use crate::CodegenResult;

/// `EXCEPTION_NONCONTINUABLE`, as std raises it.
const NONCONTINUABLE: i64 = 1;

impl Translator<'_, '_> {
    /// The pad of a call with the unwind edge `unwind`, if the call
    /// is a plain call and a check: one of a Velt function or a function value, on Windows x64, not in a function C calls (an unwind stops before it).
    pub(super) fn checked_pad(&self, callee: &Callee, unwind: Option<BlockId>) -> Option<BlockId> {
        let pads = self.module.seh_pads && !self.module.stops_unwind(self.function);
        unwind.filter(|_| pads && velt_vir::eh::may_unwind(callee))
    }

    /// At the function's start: the slot for the exception object, empty, if a call of it has such
    /// a pad.
    pub(super) fn make_pad_slot(&mut self) {
        let padded = self.function.blocks.iter().any(|b| match &b.term {
            Terminator::Call { callee, unwind, .. } => self.checked_pad(callee, *unwind).is_some(),
            _ => false,
        });
        if !padded {
            return;
        }
        let slot = self
            .builder
            .create_sized_stack_slot(StackSlotData::new_with_key(
                StackSlotKind::ExplicitSlot,
                8,
                3,
                StackSlotKey::new(SLOT_KEY),
            ));
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().stack_store(zero, slot, 0);
        self.pad_slot = Some(slot);
    }

    /// `callee(args)` and the check after it, which goes to `pad`'s landing block when the
    /// handler unwound to this call; continues in a new block. The call's result, if any.
    pub(super) fn checked_call(
        &mut self,
        callee: &Callee,
        args: &[ir::Value],
        pad: BlockId,
    ) -> CodegenResult<Option<ir::Value>> {
        let inst = self.emit_call(callee, args)?;
        (self.builder.func.debug_tags).set(inst, [DebugTag::User(PAD_TAG)]);
        let result = self.builder.inst_results(inst).first().copied();
        let slot = self.pad_slot()?;
        let object = self.builder.ins().stack_load(types::I64, slot, 0);
        let ok = self.builder.create_block();
        let made = self.landings.get(&pad.0).copied();
        let landing = made.unwrap_or_else(|| self.builder.create_block());
        self.builder.ins().brif(object, landing, &[], ok, &[]);
        if made.is_none() {
            self.landings.insert(pad.0, landing);
            self.land(landing, pad)?;
        }
        self.builder.switch_to_block(ok);
        Ok(result)
    }

    /// Fills `b`, the block the checks go to for `pad`: it takes the object from the slot, clears the
    /// slot and goes to the pad. The current block must be filled.
    fn land(&mut self, b: ir::Block, pad: BlockId) -> CodegenResult<()> {
        self.builder.set_cold_block(b);
        self.builder.switch_to_block(b);
        let slot = self.pad_slot()?;
        let object = self.builder.ins().stack_load(types::I64, slot, 0);
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().stack_store(zero, slot, 0);
        let exn = self.exn_var();
        self.builder.def_var(exn, object);
        let pad_block = self.block(pad)?;
        self.builder.ins().jump(pad_block, &[]);
        Ok(())
    }

    /// `velt_eh_resume` here: `RaiseException(SEH_CODE, EXCEPTION_NONCONTINUABLE, 1, &object)`
    /// of the object the landing block took (the object's own address is its word at 8,
    /// unwind_seh.velt), which doesn't return.
    pub(super) fn checked_resume(&mut self) -> CodegenResult<()> {
        let exn = self.exn_var();
        let object = self.builder.use_var(exn);
        let param = self.builder.ins().iadd_imm(object, 8);
        let code = self
            .builder
            .ins()
            .iconst(types::I32, i64::from(velt_vir::eh::SEH_CODE));
        let flags = self.builder.ins().iconst(types::I32, NONCONTINUABLE);
        let count = self.builder.ins().iconst(types::I32, 1);
        let raise = self.func_ref(Func::Raise)?;
        self.builder.ins().call(raise, &[code, flags, count, param]);
        self.builder.ins().trap(ir::TrapCode::unwrap_user(1));
        Ok(())
    }

    fn pad_slot(&self) -> CodegenResult<ir::StackSlot> {
        let slot = self.pad_slot;
        slot.ok_or_else(|| "ICE: a call with a cleanup pad without the function's slot".into())
    }
}

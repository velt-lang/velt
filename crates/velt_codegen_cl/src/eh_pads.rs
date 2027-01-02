//! Cleanup pads on Windows x64, in an object and in the JIT alike (`velt_vir::eh::Catching::Seh`,
//! docs/internals/design/unwinding.md "Windows"). Cranelift has no `try_call` for the Windows
//! convention, so a call with a cleanup pad is a plain call, tagged ([`PAD_TAG`]), followed by a
//! check (function/eh_pads.rs): one load from the function's own frame and a branch on the way that
//! returned.
//!
//! A function with such calls has a word in its frame for the exception object, zero from its
//! start ([`SLOT_KEY`]), and names a language handler in its `UNWIND_INFO` (one per module,
//! [`define_handler`]), whose data is where that word is and the return addresses of its tagged
//! calls. When Velt's exception (`SEH_CODE`) passes the function in the search phase at one of
//! those calls, the handler stores the exception object in the word and calls `RtlUnwindEx` to the
//! call's return address, as `__C_specific_handler` does for an `__except` target: the frames above
//! run their cleanups (LLVM's funclets) and the call "returns" with the callee-saved registers
//! restored. The check after it finds the object, clears the word, and goes to the pad with the
//! object; the pad's `velt_eh_resume` raises the same object again (`RaiseException`), and the
//! search goes on from there. The word is the frame's own, so a function that a cleanup above calls
//! while the unwind runs, and another thread, have theirs.
//!
//! std raises Velt's exception only under a `catchUnwind` on the thread (`velt_eh_catches`), so
//! a frame that cleans up this way always has a catch above it to continue to. Everything here is
//! emitted code: no runtime function.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, AbiParam, DebugTag, InstBuilder, MemFlags, UserFuncName};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::{CompiledCode, MachDebugTagPos};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, FuncOrDataId, Linkage, Module};
use velt_vir::eh;

use crate::unwind::{FunctionUnwind, Unwind, XdataReloc};
use crate::CodegenResult;

/// The debug tag of a call with a cleanup pad: its return address goes in the handler's data.
pub(crate) const PAD_TAG: u32 = 0x5645_4c50;

/// The key of the stack slot the handler leaves the exception object in (0 when none): no local's
/// number, which the other keys are.
pub(crate) const SLOT_KEY: u64 = u64::MAX;

/// The handler's name.
const HANDLER: &str = "velt_eh_pad_handler";

/// The calls with cleanup pads of a compiled function: where its slot is, from its frame's `rbp`,
/// and the calls' return addresses (offsets from its start); none of them, and no slot, when empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PadCalls {
    pub slot: i32,
    pub rets: Vec<u32>,
}

/// What a module's calls with cleanup pads use: `RaiseException`, which `velt_eh_resume` calls, and
/// the handler.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SehPads {
    pub raise: FuncId,
    pub handler: FuncId,
}

/// `rbp` in the unwind codes' register numbering: the frame register of every Cranelift frame.
const RBP: u8 = 5;

/// `EXCEPTION_RECORD`: the code, the flags, the first parameter (the object).
const RECORD_CODE: i32 = 0;
const RECORD_FLAGS: i32 = 4;
const RECORD_OBJECT: i32 = 32;
/// The flags of the unwind phase (`EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND |
/// EXCEPTION_TARGET_UNWIND | EXCEPTION_COLLIDED_UNWIND`): the handler acts in the search only.
const UNWINDING: i64 = 0x66;
/// `DISPATCHER_CONTEXT`: `ControlPc`, `ImageBase`, `ContextRecord`, `HandlerData`,
/// `HistoryTable`.
const DISPATCH_PC: i32 = 0;
const DISPATCH_BASE: i32 = 8;
const DISPATCH_CONTEXT: i32 = 40;
const DISPATCH_DATA: i32 = 56;
const DISPATCH_HISTORY: i32 = 64;
/// `ExceptionContinueSearch`.
const CONTINUE_SEARCH: i64 = 1;

/// `RaiseException`'s signature.
pub(crate) fn raise_signature(call_conv: CallConv) -> ir::Signature {
    let mut sig = ir::Signature::new(call_conv);
    (sig.params).extend([types::I32, types::I32, types::I32, types::I64].map(AbiParam::new));
    sig
}

/// Declare what calls with cleanup pads use in `module`, after the program's externs (std
/// declares `RaiseException` itself: that declaration is used then): where the program has pads
/// (`has_pads`, it declares `velt_eh_resume`) and the module is for Windows x64. The handler is
/// defined here, before the program's functions, as `.pdata` lists functions in address order;
/// its unwind info goes to `unwind`.
pub(crate) fn declare<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    has_pads: bool,
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<Option<SehPads>> {
    if !has_pads || !crate::eh_seh::applies(module.isa()) {
        return Ok(None);
    }
    let raise = match module.get_name("RaiseException") {
        Some(FuncOrDataId::Func(id)) => id,
        _ => {
            let sig = raise_signature(call_conv);
            module
                .declare_function("RaiseException", Linkage::Import, &sig)
                .map_err(|e| format!("codegen: declaring `RaiseException`: {e}"))?
        }
    };
    let handler = define_handler(module, unwind)?;
    Ok(Some(SehPads { raise, handler }))
}

/// `info`, the unwind info of a function with the `calls` ([`pad_calls`]), with the handler and [`add_handler`]'s data if there are any (`pads`: the
/// module's).
pub(crate) fn with_pads(
    pads: Option<SehPads>,
    calls: &PadCalls,
    info: FunctionUnwind,
) -> CodegenResult<FunctionUnwind> {
    let Some(pads) = pads else {
        return Ok(info);
    };
    if calls.rets.is_empty() {
        return Ok(info);
    }
    add_handler(pads.handler, info, calls)
}

/// `code`'s calls with cleanup pads.
pub(crate) fn pad_calls(code: &CompiledCode) -> CodegenResult<PadCalls> {
    let rets: Vec<u32> = (code.buffer.debug_tags())
        .filter(|t| t.pos == MachDebugTagPos::Post && t.tags.contains(&DebugTag::User(PAD_TAG)))
        .map(|t| t.offset)
        .collect();
    if rets.is_empty() {
        return Ok(PadCalls::default());
    }
    let slot = code.buffer.frame_layout().and_then(|frame| {
        let mut slots = frame.stackslots.values();
        let slot = slots.find(|s| s.key.is_some_and(|k| k.bits() == SLOT_KEY))?;
        i32::try_from(i64::from(slot.offset) - i64::from(frame.frame_to_fp_offset)).ok()
    });
    let slot = slot.ok_or("ICE: calls with cleanup pads in a function without their slot")?;
    Ok(PadCalls { slot, rets })
}

/// `info`, the unwind info of a function with the cleanup pads of `calls`, with handler `h` and its
/// data: where the slot is from the frame the unwinder establishes, the number of calls and their
/// return addresses, image-relative.
fn add_handler(h: FuncId, info: FunctionUnwind, calls: &PadCalls) -> CodegenResult<FunctionUnwind> {
    let (id, size, Unwind::WindowsX64(mut record)) = info else {
        return Err("ICE: cleanup pads in a function without a Windows x64 record".into());
    };
    if record.len() < 4 || record[3] & 0x0f != RBP {
        return Err("ICE: cleanup pads in a function without a frame register".into());
    }
    // `rbp` minus the frame the unwinder establishes.
    let frame_offset = i32::from(record[3] >> 4) * 16;
    record[0] |= 0x01 << 3; // UNW_FLAG_EHANDLER
    let at = record.len() as u32;
    record.extend([0; 4]);
    record.extend((frame_offset + calls.slot).to_le_bytes());
    record.extend((calls.rets.len() as u32).to_le_bytes());
    let mut relocs = vec![XdataReloc {
        offset: at,
        func: h,
        addend: 0,
    }];
    for (i, &ret) in calls.rets.iter().enumerate() {
        relocs.push(XdataReloc {
            offset: at + 12 + 4 * i as u32,
            func: id,
            addend: ret,
        });
        record.extend([0; 4]);
    }
    Ok((id, size, Unwind::WindowsX64Handler(record, relocs)))
}

/// `velt_eh_pad_handler(record, frame, context, dispatch)`, the language handler of the functions
/// with cleanup pads ([`add_handler`]). `ExceptionContinueSearch` for any other exception, in
/// the unwind phase, and at a call not in its data. At one that is: the frame's slot gets
/// the object, and `RtlUnwindEx(frame, the return address, record, 0, context,
/// history)` lands there; it doesn't return.
fn define_handler<M: Module>(
    module: &mut M,
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<FuncId> {
    let call_conv = module.isa().default_call_conv();
    let (i32_, i64_) = (types::I32, types::I64);
    let mut sig = ir::Signature::new(call_conv);
    sig.params.extend([i64_; 4].map(AbiParam::new));
    sig.returns.push(AbiParam::new(i32_));
    let id = module
        .declare_function(HANDLER, Linkage::Local, &sig)
        .map_err(|e| format!("codegen: declaring `{HANDLER}`: {e}"))?;
    let mut unwind_sig = ir::Signature::new(call_conv);
    unwind_sig.params.extend([i64_; 6].map(AbiParam::new));
    let rtl_unwind = module
        .declare_function("RtlUnwindEx", Linkage::Import, &unwind_sig)
        .map_err(|e| format!("codegen: declaring `RtlUnwindEx`: {e}"))?;
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let rtl_unwind = module.declare_func_in_func(rtl_unwind, b.func);
    let flags = MemFlags::trusted();
    let [entry, search, calls, lookup, next, hit, pass] = [(); 7].map(|_| b.create_block());
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let args = b.block_params(entry).to_vec();
    let (record, frame, dispatch) = (args[0], args[1], args[3]);
    // Velt's exception, in the search phase.
    let code = b.ins().uload32(flags, record, RECORD_CODE);
    let ours = b
        .ins()
        .icmp_imm(IntCC::Equal, code, i64::from(eh::SEH_CODE));
    b.ins().brif(ours, search, &[], pass, &[]);
    b.switch_to_block(search);
    let phase = b.ins().uload32(flags, record, RECORD_FLAGS);
    let unwinding = b.ins().band_imm(phase, UNWINDING);
    b.ins().brif(unwinding, pass, &[], calls, &[]);
    // The call the exception passes: its return address among the data's.
    b.switch_to_block(calls);
    let pc = b.ins().load(i64_, flags, dispatch, DISPATCH_PC);
    let base = b.ins().load(i64_, flags, dispatch, DISPATCH_BASE);
    let data = b.ins().load(i64_, flags, dispatch, DISPATCH_DATA);
    let rva = b.ins().isub(pc, base);
    let count = b.ins().uload32(flags, data, 4);
    let first = b.ins().iadd_imm(data, 8);
    let end = b.ins().ishl_imm(count, 2);
    let end = b.ins().iadd(first, end);
    b.append_block_param(lookup, i64_);
    b.ins().jump(lookup, &[first.into()]);
    b.switch_to_block(lookup);
    let at = b.block_params(lookup)[0];
    let more = b.ins().icmp(IntCC::UnsignedLessThan, at, end);
    b.ins().brif(more, next, &[], pass, &[]);
    b.switch_to_block(next);
    let site = b.ins().uload32(flags, at, 0);
    let found = b.ins().icmp(IntCC::Equal, site, rva);
    let after = b.ins().iadd_imm(at, 4);
    b.ins().brif(found, hit, &[], lookup, &[after.into()]);
    // Leave the object for the check after the call, and land there.
    b.switch_to_block(hit);
    let offset = b.ins().sload32(flags, data, 0);
    let slot = b.ins().iadd(frame, offset);
    let object = b.ins().load(i64_, flags, record, RECORD_OBJECT);
    b.ins().store(flags, object, slot, 0);
    let context = b.ins().load(i64_, flags, dispatch, DISPATCH_CONTEXT);
    let history = b.ins().load(i64_, flags, dispatch, DISPATCH_HISTORY);
    let zero = b.ins().iconst(i64_, 0);
    b.ins()
        .call(rtl_unwind, &[frame, pc, record, zero, context, history]);
    b.ins().trap(ir::TrapCode::unwrap_user(1));
    b.switch_to_block(pass);
    let v = b.ins().iconst(i32_, CONTINUE_SEARCH);
    b.ins().return_(&[v]);
    b.seal_all_blocks();
    b.finalize();
    crate::compile::define(module, id, &mut ctx, HANDLER)?;
    unwind.extend(crate::compile::unwind_info(
        module.isa(),
        id,
        &ctx,
        HANDLER,
    )?);
    Ok(id)
}

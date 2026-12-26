//! `velt_eh_try`, the LSDAs of functions with landing pads and their personality (`velt_vir::eh`,
//! docs/internals/design/unwinding.md), defined in each object that needs them, local to it.
//!
//! In an object for a target with the Itanium unwinder, `velt_eh_try` calls `code(env)` with a
//! `try_call_indirect` whose catch-all handler returns the exception object (the first payload
//! register), and a call with a cleanup pad is a `try_call` too (function/terminator.rs).
//! Cranelift records each handler's offset; this module writes a function's GCC LSDA from them
//! (one call-site entry per call with a handler, in `udata4`) and defines the personality
//! routine, which reads it: it claims only Velt's class, at a catch (`velt_eh_try`), and lands at
//! cleanups in the cleanup phase. The `.eh_frame` writer gives those functions' FDEs a CIE naming
//! the personality and an LSDA pointer (unwind/eh_frame.rs). In an object for Windows x64
//! `velt_eh_try` is fixed machine code under `__C_specific_handler` (crate::eh_seh). Elsewhere
//! (the JIT, WebAssembly, Windows on arm64) `velt_eh_try` is a plain call that returns null and
//! nothing has a landing pad.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    self, types, AbiParam, BlockArg, BlockCall, ExceptionTableData, ExceptionTableItem,
    InstBuilder, UserFuncName,
};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::FinalizedMachExceptionHandler;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use velt_vir::eh::{self, Catching};

use crate::unwind::FunctionUnwind;
use crate::CodegenResult;

/// The unwinder's answers (`_Unwind_Reason_Code`) and phase flags (`_Unwind_Action`).
const HANDLER_FOUND: i64 = 6;
const INSTALL_CONTEXT: i64 = 7;
const CONTINUE_UNWIND: i64 = 8;
const SEARCH_PHASE: i64 = 1;
const HANDLER_FRAME: i64 = 4;

/// What an object holds for landing pads, for its `.eh_frame`.
#[derive(Clone, Debug)]
pub(crate) struct EhSymbols {
    /// The personality routine.
    pub personality: FuncId,
    /// A pointer to it, which an ELF CIE names (indirectly, as compilers do); a Mach-O CIE
    /// names the routine through the GOT, the only form ld64 accepts.
    pub personality_ref: DataId,
    /// The functions with landing pads (`velt_eh_try` and those with cleanup pads) and their
    /// LSDAs' bytes, whose FDEs name the personality's CIE. The `.eh_frame` writer puts them all
    /// in one section (`lsda_section`): a section per LSDA overflowed Mach-O's 255 sections in
    /// a program with that many functions with pads (ld64 crashed reading the object).
    pub lsdas: Vec<(FuncId, Vec<u8>)>,
}

/// The LSDAs' section, (segment, section): `__TEXT,__gcc_except_tab` on Mach-O,
/// `.gcc_except_table` on ELF, as compilers name it.
pub(crate) fn lsda_section(macho: bool) -> (&'static str, &'static str) {
    if macho {
        ("__TEXT", "__gcc_except_tab")
    } else {
        ("", ".gcc_except_table")
    }
}

/// A call site with a landing pad, for the LSDA: the return address and the handler (offsets
/// from the function's start), and whether it catches (`velt_eh_try`) or only cleans up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    pub ret_addr: u32,
    pub pad: u32,
    pub catch: bool,
}

/// The call sites with a handler of a compiled function, in address order.
pub(crate) fn sites(code: &cranelift_codegen::CompiledCode, catch: bool) -> Vec<Site> {
    (code.buffer.call_sites())
        .filter_map(|site| {
            let pad = site.exception_handlers.iter().find_map(|h| match h {
                FinalizedMachExceptionHandler::Default(at) => Some(*at),
                _ => None,
            })?;
            Some(Site {
                ret_addr: site.ret_addr,
                pad,
                catch,
            })
        })
        .collect()
}

/// Record that `id`, compiled into `code`, has the landing pads `sites`: its LSDA, and the
/// personality the first time (its unwind info goes to `unwind`).
pub(crate) fn add_lsda<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    eh: &mut Option<EhSymbols>,
    id: FuncId,
    sites: &[Site],
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<()> {
    if eh.is_none() {
        let personality = define_personality(module, call_conv, unwind)?;
        let personality_ref = data(module, "velt_eh_personality_ref", true, |m, desc| {
            desc.define(vec![0; 8].into_boxed_slice());
            desc.set_align(8);
            let f = m.declare_func_in_data(personality, desc);
            desc.write_function_addr(0, f);
        })?;
        *eh = Some(EhSymbols {
            personality,
            personality_ref,
            lsdas: vec![],
        });
    }
    if let Some(eh) = eh {
        eh.lsdas.push((id, lsda(sites)));
    }
    Ok(())
}

/// `velt_eh_try` (declared as `try_fn`) and, where it catches, its LSDA (and the personality,
/// in `eh_symbols`): their unwind info goes to `unwind`.
pub(crate) fn define<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    try_fn: FuncId,
    eh_symbols: &mut Option<EhSymbols>,
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<()> {
    if crate::eh_seh::applies(module.isa()) {
        return crate::eh_seh::define(module, try_fn, unwind);
    }
    let catching = catches(module.isa());
    let sig = crate::abi::make_signature(
        call_conv,
        &[velt_vir::vir::Ty::Ptr; 2],
        velt_vir::vir::Ty::Ptr,
    )?;
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, try_fn.as_u32());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let (code, env) = (b.block_params(entry)[0], b.block_params(entry)[1]);
    // The callee's convention for the exceptional edge: SystemV, whose payload registers and
    // restored callee-saved registers are the Itanium unwinder's (Cranelift implements no other
    // for `try_call`; for one pointer argument and no result it is the platform's C convention,
    // AppleAarch64 included).
    let mut callee = ir::Signature::new(if catching {
        CallConv::SystemV
    } else {
        call_conv
    });
    callee.params.push(AbiParam::new(types::I64));
    let callee = b.import_signature(callee);
    if catching {
        let ok = b.create_block();
        let pad = b.create_block();
        b.append_block_param(pad, types::I64);
        let pool = &mut b.func.dfg.value_lists;
        let normal = BlockCall::new(ok, [], pool);
        let caught = BlockCall::new(pad, [BlockArg::TryCallExn(0)], pool);
        let table = ExceptionTableData::new(callee, normal, [ExceptionTableItem::Default(caught)]);
        let table = b.func.dfg.exception_tables.push(table);
        b.ins().try_call_indirect(code, &[env], table);
        b.switch_to_block(ok);
        let null = b.ins().iconst(types::I64, 0);
        b.ins().return_(&[null]);
        b.switch_to_block(pad);
        let e = b.block_params(pad)[0];
        b.ins().return_(&[e]);
    } else {
        b.ins().call_indirect(callee, code, &[env]);
        let null = b.ins().iconst(types::I64, 0);
        b.ins().return_(&[null]);
    }
    b.seal_all_blocks();
    b.finalize();
    module
        .define_function(try_fn, &mut ctx)
        .map_err(|e| format!("codegen: defining `{}`: {e:?}", eh::TRY))?;
    unwind.extend(crate::compile::unwind_info(
        module.isa(),
        try_fn,
        &ctx,
        eh::TRY,
    )?);
    if !catching {
        return Ok(());
    }
    let code = ctx
        .compiled_code()
        .ok_or_else(|| format!("ICE: `{}` not compiled", eh::TRY))?;
    let sites = sites(code, true);
    if sites.is_empty() {
        return Err(format!("ICE: `{}` has no landing pad", eh::TRY));
    }
    add_lsda(module, call_conv, eh_symbols, try_fn, &sites, unwind)
}

/// Whether `module`'s `velt_eh_try` catches (see [`define`]): an Itanium target and an object
/// module (only object modules set a TLS model: the JIT registers no LSDA, crate::tls::native).
pub(crate) fn catches(isa: &dyn TargetIsa) -> bool {
    let triple = isa.triple().to_string();
    Catching::of_triple(&triple) == Catching::Itanium && crate::tls::native(isa)
}

/// `velt_eh_catches` (declared as `id`): returns 1 where this module's `velt_eh_try` catches (with
/// landing pads, or under Windows' structured exceptions), else 0; its unwind info goes to
/// `unwind`.
pub(crate) fn define_catches<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    id: FuncId,
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<()> {
    let (params, ret) = eh::catches_signature();
    let mut ctx = module.make_context();
    ctx.func.signature = crate::abi::make_signature(call_conv, &params, ret)?;
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let entry = b.create_block();
    b.switch_to_block(entry);
    let catching = catches(module.isa()) || crate::eh_seh::applies(module.isa());
    let v = b.ins().iconst(types::I8, i64::from(catching));
    b.ins().return_(&[v]);
    b.seal_all_blocks();
    b.finalize();
    module
        .define_function(id, &mut ctx)
        .map_err(|e| format!("codegen: defining `{}`: {e:?}", eh::CATCHES))?;
    unwind.extend(crate::compile::unwind_info(
        module.isa(),
        id,
        &ctx,
        eh::CATCHES,
    )?);
    Ok(())
}

/// A local data object `name`, filled by `fill`.
fn data<M: Module>(
    module: &mut M,
    name: &str,
    writable: bool,
    fill: impl FnOnce(&mut M, &mut DataDescription),
) -> CodegenResult<DataId> {
    let id = module
        .declare_data(name, Linkage::Local, writable, false)
        .map_err(|e| format!("codegen: declaring `{name}`: {e}"))?;
    let mut desc = DataDescription::new();
    fill(module, &mut desc);
    module
        .define_data(id, &desc)
        .map_err(|e| format!("codegen: defining `{name}`: {e}"))?;
    Ok(id)
}

/// `velt_eh_personality(version, actions, class, exception, context)`, the routine of every frame
/// of this object with a landing pad. `_URC_CONTINUE_UNWIND` for an exception of another class
/// (both phases). For Velt's: the LSDA's call-site entry covering `ip - 1` (the LSDAs of this
/// module: landing-pad base omitted, the type table skipped, call sites in `udata4`, 13 bytes
/// each); none, or landing pad 0, continues. An entry with action 0 is a cleanup: continue in the
/// search phase, land in the cleanup phase. One with an action is a catch (`velt_eh_try`):
/// `_URC_HANDLER_FOUND` in the search phase, land in the handler frame. Landing puts the exception
/// in data register 0 and selector 0 in register 1 (DWARF 0 and 1: rax/rdx, x0/x1) and the
/// handler's address in the IP: `_URC_INSTALL_CONTEXT`. Only libunwind / libgcc_s functions are
/// called: no runtime.
fn define_personality<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    unwind: &mut Vec<FunctionUnwind>,
) -> CodegenResult<FuncId> {
    let sig_of = |params: &[ir::Type], ret: Option<ir::Type>| {
        let mut sig = ir::Signature::new(call_conv);
        sig.params.extend(params.iter().map(|&t| AbiParam::new(t)));
        sig.returns.extend(ret.map(AbiParam::new));
        sig
    };
    let (i32_, i64_) = (types::I32, types::I64);
    let sig = sig_of(&[i32_, i32_, i64_, i64_, i64_], Some(i32_));
    let declare = |m: &mut M, name: &str, linkage, sig: &ir::Signature| {
        m.declare_function(name, linkage, sig)
            .map_err(|e| format!("codegen: declaring `{name}`: {e}"))
    };
    let id = declare(module, eh::PERSONALITY, Linkage::Local, &sig)?;
    let getter = sig_of(&[i64_], Some(i64_));
    let region = declare(module, "_Unwind_GetRegionStart", Linkage::Import, &getter)?;
    let get_ip = declare(module, "_Unwind_GetIP", Linkage::Import, &getter)?;
    let get_lsda = declare(
        module,
        "_Unwind_GetLanguageSpecificData",
        Linkage::Import,
        &getter,
    )?;
    let set_gr = sig_of(&[i64_, i32_, i64_], None);
    let set_gr = declare(module, "_Unwind_SetGR", Linkage::Import, &set_gr)?;
    let set_ip = sig_of(&[i64_, i64_], None);
    let set_ip = declare(module, "_Unwind_SetIP", Linkage::Import, &set_ip)?;
    let mut ctx = module.make_context();
    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let [region, get_ip, get_lsda, set_gr, set_ip] =
        [region, get_ip, get_lsda, set_gr, set_ip].map(|f| module.declare_func_in_func(f, b.func));
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let args = b.block_params(entry).to_vec();
    let (actions, exception, context) = (args[1], args[3], args[4]);
    let flags = ir::MemFlags::new();
    let result = |b: &mut FunctionBuilder, code: i64| {
        let v = b.ins().iconst(i32_, code);
        b.ins().return_(&[v]);
    };
    let call1 = |b: &mut FunctionBuilder, f, x| {
        let c = b.ins().call(f, &[x]);
        b.inst_results(c)[0]
    };
    let pass = b.create_block();
    let [mine, header, skip_types, sites, table] = [(); 5].map(|_| b.create_block());
    // Velt's class only.
    let ours = b.ins().icmp_imm(IntCC::Equal, args[2], eh::CLASS as i64);
    b.ins().brif(ours, mine, &[], pass, &[]);
    b.switch_to_block(pass);
    result(&mut b, CONTINUE_UNWIND);
    // The LSDA's header: no landing-pad base; the type table's offset (skipped) if any.
    b.switch_to_block(mine);
    let lsda = call1(&mut b, get_lsda, context);
    b.ins().brif(lsda, header, &[], pass, &[]);
    b.switch_to_block(header);
    let lpstart = b.ins().uload8(i32_, flags, lsda, 0);
    let omitted = b.ins().icmp_imm(IntCC::Equal, lpstart, 0xff);
    let check_tt = b.create_block();
    b.ins().brif(omitted, check_tt, &[], pass, &[]);
    b.switch_to_block(check_tt);
    let tt = b.ins().uload8(i32_, flags, lsda, 1);
    let after = b.ins().iadd_imm(lsda, 2);
    let no_types = b.ins().icmp_imm(IntCC::Equal, tt, 0xff);
    b.append_block_param(sites, i64_);
    b.ins()
        .brif(no_types, sites, &[after.into()], skip_types, &[]);
    b.switch_to_block(skip_types);
    let (_, p) = uleb(&mut b, after);
    b.ins().jump(sites, &[p.into()]);
    // The call-site table: `udata4`, its length in ULEB128.
    b.switch_to_block(sites);
    let p = b.block_params(sites)[0];
    let enc = b.ins().uload8(i32_, flags, p, 0);
    let udata4 = b.ins().icmp_imm(IntCC::Equal, enc, 0x03);
    let p1 = b.ins().iadd_imm(p, 1);
    b.append_block_param(table, i64_);
    b.ins().brif(udata4, table, &[p1.into()], pass, &[]);
    b.switch_to_block(table);
    let p = b.block_params(table)[0];
    let (len, first) = uleb(&mut b, p);
    let end = b.ins().iadd(first, len);
    let ip = call1(&mut b, get_ip, context);
    let start = call1(&mut b, region, context);
    let ip = b.ins().isub(ip, start);
    let ip = b.ins().iadd_imm(ip, -1);
    // The entries, in address order: the one covering `ip`.
    let [lookup, entry1, upper, hit] = [(); 4].map(|_| b.create_block());
    b.append_block_param(lookup, i64_);
    b.ins().jump(lookup, &[first.into()]);
    b.switch_to_block(lookup);
    let q = b.block_params(lookup)[0];
    let more = b.ins().icmp(IntCC::UnsignedLessThan, q, end);
    b.ins().brif(more, entry1, &[], pass, &[]);
    b.switch_to_block(entry1);
    let site = b.ins().uload32(flags, q, 0);
    let before = b.ins().icmp(IntCC::UnsignedLessThan, ip, site);
    b.ins().brif(before, pass, &[], upper, &[]);
    b.switch_to_block(upper);
    let size = b.ins().uload32(flags, q, 4);
    let stop = b.ins().iadd(site, size);
    let inside = b.ins().icmp(IntCC::UnsignedLessThan, ip, stop);
    let next = b.ins().iadd_imm(q, 13);
    b.ins().brif(inside, hit, &[], lookup, &[next.into()]);
    b.switch_to_block(hit);
    let pad = b.ins().uload32(flags, q, 8);
    let action = b.ins().uload8(i32_, flags, q, 12);
    let [known, cleanup_entry, catch_entry, found, frame, land] = [(); 6].map(|_| b.create_block());
    b.ins().brif(pad, known, &[], pass, &[]);
    b.switch_to_block(known);
    let search = b.ins().band_imm(actions, SEARCH_PHASE);
    b.ins().brif(action, catch_entry, &[], cleanup_entry, &[]);
    // A cleanup: only in the cleanup phase.
    b.switch_to_block(cleanup_entry);
    b.ins().brif(search, pass, &[], land, &[]);
    // A catch: claimed in the search phase, landed at in its handler frame.
    b.switch_to_block(catch_entry);
    b.ins().brif(search, found, &[], frame, &[]);
    b.switch_to_block(found);
    result(&mut b, HANDLER_FOUND);
    b.switch_to_block(frame);
    let here = b.ins().band_imm(actions, HANDLER_FRAME);
    b.ins().brif(here, land, &[], pass, &[]);
    b.switch_to_block(land);
    let target = b.ins().iadd(start, pad);
    let (r0, r1, zero) = (
        b.ins().iconst(i32_, 0),
        b.ins().iconst(i32_, 1),
        b.ins().iconst(i64_, 0),
    );
    b.ins().call(set_gr, &[context, r0, exception]);
    b.ins().call(set_gr, &[context, r1, zero]);
    b.ins().call(set_ip, &[context, target]);
    result(&mut b, INSTALL_CONTEXT);
    b.seal_all_blocks();
    b.finalize();
    module
        .define_function(id, &mut ctx)
        .map_err(|e| format!("codegen: defining `{}`: {e:?}", eh::PERSONALITY))?;
    unwind.extend(crate::compile::unwind_info(
        module.isa(),
        id,
        &ctx,
        eh::PERSONALITY,
    )?);
    Ok(id)
}

/// Read a ULEB128 number at `p`: (its value, the address after it), as 64-bit values. Leaves
/// the builder in the block after the loop.
fn uleb(b: &mut FunctionBuilder, p: ir::Value) -> (ir::Value, ir::Value) {
    let i64_ = types::I64;
    let (lp, done) = (b.create_block(), b.create_block());
    for t in [i64_; 3] {
        b.append_block_param(lp, t);
    }
    b.append_block_param(done, i64_);
    b.append_block_param(done, i64_);
    let zero = b.ins().iconst(i64_, 0);
    b.ins().jump(lp, &[p.into(), zero.into(), zero.into()]);
    b.switch_to_block(lp);
    let [q, acc, shift] = [0, 1, 2].map(|i| b.block_params(lp)[i]);
    let byte = b.ins().uload8(i64_, ir::MemFlags::new(), q, 0);
    let low = b.ins().band_imm(byte, 0x7f);
    let part = b.ins().ishl(low, shift);
    let acc = b.ins().bor(acc, part);
    let q = b.ins().iadd_imm(q, 1);
    let shift = b.ins().iadd_imm(shift, 7);
    let more = b.ins().band_imm(byte, 0x80);
    b.ins().brif(
        more,
        lp,
        &[q.into(), acc.into(), shift.into()],
        done,
        &[acc.into(), q.into()],
    );
    b.switch_to_block(done);
    (b.block_params(done)[0], b.block_params(done)[1])
}

/// The GCC LSDA of a function with the landing pads `sites` (address order): no landing-pad
/// base; a type table of one entry (0: any exception, `udata4`) only when a site catches; call
/// sites in `udata4`, one per site covering its call's last byte (`ret_addr - 1`, which the
/// personality looks up as `ip - 1`), with the handler and action 1 (the catch-all) or 0 (a
/// cleanup); one action record (type 1, no next) when a site catches.
pub(crate) fn lsda(sites: &[Site]) -> Vec<u8> {
    let catches = sites.iter().any(|s| s.catch);
    let mut table = vec![];
    for s in sites {
        for v in [s.ret_addr - 1, 1, s.pad] {
            table.extend(v.to_le_bytes());
        }
        table.push(u8::from(s.catch));
    }
    let mut rest = vec![0x03]; // call sites: DW_EH_PE_udata4
    uleb_bytes(&mut rest, table.len() as u32);
    rest.extend(table);
    if !catches {
        let mut out = vec![0xff, 0xff]; // no landing-pad base, no type table
        out.extend(rest);
        return out;
    }
    rest.extend([0x01, 0x00]); // the action: type filter 1, no next action
    rest.extend([0, 0, 0, 0]); // type 1: null, catch-all
    let mut out = vec![0xff, 0x03]; // no landing-pad base; types: DW_EH_PE_udata4
    uleb_bytes(&mut out, rest.len() as u32); // from here to the end of the type table
    out.extend(rest);
    out
}

fn uleb_bytes(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsda_of_velt_eh_try() {
        // One catching call returning to 20, landing pad at 24: header, the call-site table
        // (13 bytes), action, type entry.
        let site = Site {
            ret_addr: 20,
            pad: 24,
            catch: true,
        };
        let mut want = vec![0xff, 0x03, 21, 0x03, 13];
        want.extend([19, 0, 0, 0, 1, 0, 0, 0, 24, 0, 0, 0, 1]);
        want.extend([0x01, 0x00, 0, 0, 0, 0]);
        assert_eq!(lsda(&[site]), want);
    }

    #[test]
    fn lsda_of_cleanups() {
        let sites = [(8, 100), (300, 100)].map(|(ret_addr, pad)| Site {
            ret_addr,
            pad,
            catch: false,
        });
        let l = lsda(&sites);
        assert_eq!(&l[..4], &[0xff, 0xff, 0x03, 26]);
        assert_eq!(l.len(), 4 + 26);
        // The second entry: 299, length 1, pad 100, cleanup.
        assert_eq!(&l[17..30], &[0x2b, 1, 0, 0, 1, 0, 0, 0, 100, 0, 0, 0, 0]);
    }
}

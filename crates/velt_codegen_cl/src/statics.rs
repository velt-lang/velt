//! A program's static data as data objects of the module.

use cranelift_module::{DataDescription, DataId, FuncId, Module};
use velt_vir::vir;

use crate::CodegenResult;

/// Module ids that static relocations may refer to.
pub(crate) struct RelocTargets<'a> {
    pub funcs: &'a [FuncId],
    pub externs: &'a [Option<FuncId>],
    pub statics: &'a [DataId],
}

/// Statics are anonymous data objects (no symbol clashes with user code), read-only except
/// static atomics' words. Relocated slots become absolute 8-byte address relocations (Abs8 /
/// ADDR64) against their targets.
/// `roomy`: its bytes with room after them, a position's text in a `velt dev` version.
pub(crate) fn define_static<M: Module>(
    module: &mut M,
    targets: &RelocTargets,
    index: usize,
    data: &vir::StaticData,
    roomy: Option<Vec<u8>>,
) -> CodegenResult<()> {
    let align = data.align.max(1);
    if !align.is_power_of_two() {
        bail!(
            "codegen: static #{index}: alignment {} is not a power of two",
            data.align
        );
    }
    // Zero-sized data objects are awkward in some object formats; pad to one byte.
    let bytes = if let Some(b) = roomy {
        b
    } else if data.bytes.is_empty() {
        vec![0u8]
    } else {
        data.bytes.clone()
    };
    let mut desc = DataDescription::new();
    desc.define(bytes.into_boxed_slice());
    desc.set_align(u64::from(align));
    for (offset, target) in &data.relocs {
        if u64::from(*offset) + 8 > data.bytes.len() as u64 {
            bail!("codegen: static #{index}: relocation at {offset} is out of bounds");
        }
        write_reloc(module, targets, &mut desc, *offset, target)
            .map_err(|e| format!("codegen: static #{index}: relocation at {offset}: {e}"))?;
    }
    module
        .define_data(targets.statics[index], &desc)
        .map_err(|e| format!("codegen: defining static #{index}: {e}"))?;
    Ok(())
}

fn write_reloc<M: Module>(
    module: &mut M,
    targets: &RelocTargets,
    desc: &mut DataDescription,
    offset: u32,
    target: &vir::Const,
) -> CodegenResult<()> {
    let lookup = |ids: &[FuncId], id: u32, what: &str| {
        ids.get(id as usize)
            .copied()
            .ok_or_else(|| format!("unknown {what} #{id}"))
    };
    match target {
        vir::Const::Func(f) => {
            let func = module.declare_func_in_data(lookup(targets.funcs, f.0, "function")?, desc);
            desc.write_function_addr(offset, func);
        }
        vir::Const::Extern(e) => {
            let id = match targets.externs.get(e.0 as usize) {
                Some(Some(id)) => *id,
                Some(None) => bail!(
                    "the address of inline operation #{} (SIMD, atomic or `velt_math_*`) is taken",
                    e.0
                ),
                None => bail!("unknown extern #{}", e.0),
            };
            let func = module.declare_func_in_data(id, desc);
            desc.write_function_addr(offset, func);
        }
        vir::Const::Static(s) => {
            let data = targets
                .statics
                .get(s.0 as usize)
                .copied()
                .ok_or_else(|| format!("unknown static #{}", s.0))?;
            let gv = module.declare_data_in_data(data, desc);
            desc.write_data_addr(offset, gv, 0);
        }
        other => bail!("target {other} is not an address"),
    }
    Ok(())
}

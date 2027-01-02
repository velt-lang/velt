//! Memory for JIT modules: one contiguous reservation per module.
//!
//! JIT code is not position independent (see `isa::make_isa`), so references between a
//! module's own functions and data are 32-bit PC-relative (x86_64 `call`/`lea`, arm64 `adrp`).
//! cranelift-jit's default memory provider maps every allocation that does not fit separately,
//! and nothing keeps those mappings within ±2 GiB of each other: with address-space
//! randomization, linking then fails at random. An arena keeps the whole module in one range.
//! References to symbols outside the module (the runtime, C library functions, earlier `velt
//! dev` versions) are absolute 64-bit addresses and reach anywhere.
//!
//! The reservation is address space, not memory: Unix maps it inaccessible until used. Windows
//! commits it up front (charged against the page file, not touched until used), so there
//! [`give_back`] takes what a finished module left unused off that account: a program's code is made in
//! hundreds of modules (`dev/late.rs`), and each would hold several times what it needs.

use cranelift_jit::ArenaMemoryProvider;

use crate::CodegenResult;

/// A memory provider with `size` bytes of address space for a module's code, data and unwind
/// records.
pub(crate) fn arena(size: usize) -> CodegenResult<Box<ArenaMemoryProvider>> {
    ArenaMemoryProvider::new_with_size(size)
        .map(Box::new)
        .map_err(|e| format!("codegen: reserving JIT memory: {e}"))
}

/// Decommits the pages nothing was placed in of the arena that holds `address`, whose module is finalized:
/// nothing is allocated from it any more. They are the ones that still have the protection the arena got.
#[cfg(windows)]
pub(crate) fn give_back(address: usize) {
    use windows_sys::Win32::System::Memory as memory;
    let about = |at: usize| {
        let mut about = memory::MEMORY_BASIC_INFORMATION::default();
        let size = std::mem::size_of_val(&about);
        // SAFETY: asks about an address, and writes `size` bytes to `about`.
        let written = unsafe { memory::VirtualQuery(at as *const _, &mut about, size) };
        (written == size).then_some(about)
    };
    let Some(arena) = about(address).map(|a| a.AllocationBase) else {
        return;
    };
    let mut at = arena as usize;
    while let Some(pages) = about(at).filter(|p| p.AllocationBase == arena) {
        if pages.State == memory::MEM_COMMIT && pages.Protect == memory::PAGE_NOACCESS {
            // SAFETY: pages of the arena that no code or data was placed in. (Where it fails they stay.)
            unsafe {
                memory::VirtualFree(pages.BaseAddress, pages.RegionSize, memory::MEM_DECOMMIT)
            };
        }
        at = pages.BaseAddress as usize + pages.RegionSize;
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use cranelift_jit::{JITBuilder, JITModule};
    use cranelift_module::{DataDescription, Linkage, Module};
    use windows_sys::Win32::System::Memory as memory;

    /// What is used stays as it is, and the rest is no longer committed.
    #[test]
    fn unused_pages_are_given_back() {
        const SIZE: usize = 64 << 20;
        let mut builder = JITBuilder::new(cranelift_module::default_libcall_names()).unwrap();
        builder.memory_provider(arena(SIZE).unwrap());
        let mut module = JITModule::new(builder);
        let id = (module.declare_data("text", Linkage::Local, true, false)).unwrap();
        let mut data = DataDescription::new();
        data.define(vec![7; 10_000].into_boxed_slice());
        module.define_data(id, &data).unwrap();
        module.finalize_definitions().unwrap();
        let (at, len) = module.get_finalized_data(id);
        give_back(at as usize);
        // SAFETY: the data of a finalized module, which is never freed.
        assert!(unsafe { std::slice::from_raw_parts(at, len) }
            .iter()
            .all(|&b| b == 7));
        let mut about = memory::MEMORY_BASIC_INFORMATION::default();
        let size = std::mem::size_of_val(&about);
        // SAFETY: asks about an address of the arena.
        unsafe { memory::VirtualQuery(at.wrapping_add(SIZE / 2).cast(), &mut about, size) };
        assert_eq!(about.State, memory::MEM_RESERVE);
    }
}

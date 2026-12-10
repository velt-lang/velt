//! The process statics (#2779, rt_abi.md "Process statics"): the program's function releasing
//! what its static atomics hold, which `velt_main` hands the runtime first thing
//! (`velt_rt_statics`) in a table, so the runtime needs no symbol of the program (the shared
//! runtime of debug builds is linked before the program exists). The other process statics are
//! std's static atomics, which only std reads and writes.

/// What `velt_main` hands over, as the compiler lays it out (velt_vir `lower/static_atomic.rs`):
/// 8-byte slots on every target. The runtime reads only the slots `size` covers.
#[repr(C)]
pub struct Statics {
    /// The table's size in bytes.
    pub size: u64,
    /// The address of the function releasing the references the program's static atomics hold,
    /// or 0.
    pub drop: u64,
}

// The compiler's layout, on every target.
const _: () = assert!(std::mem::offset_of!(Statics, drop) == 8);
const _: () = assert!(std::mem::size_of::<Statics>() == 16);

/// The drop function of `t`, null when its size doesn't cover it or it is 0.
///
/// # Safety
/// `t` points at a table of at least `t.size` bytes laid out as [`Statics`].
pub(crate) unsafe fn drop_fn(t: *const Statics) -> *const () {
    if (*t).size >= 16 {
        (*t).drop as usize as *const ()
    } else {
        std::ptr::null()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_read_in_the_compiler_s_layout_as_far_as_its_size_says() {
        let read = |t: &[u64; 2]| unsafe { drop_fn(t.as_ptr() as *const Statics) };
        assert_eq!(read(&[16, 0x1000]), 0x1000 as *const ());
        // A table too short for the slot.
        assert_eq!(read(&[8, 0x1000]), std::ptr::null());
        // No drop function: its slot is 0.
        assert_eq!(read(&[16, 0]), std::ptr::null());
    }
}

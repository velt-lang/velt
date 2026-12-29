//! The process's allocator: mimalloc, but giving room back when a list is cut to what it holds.

use std::alloc::{GlobalAlloc, Layout};

use mimalloc::MiMalloc;

extern "C" {
    /// The room of `p`'s block.
    fn mi_usable_size(p: *const std::ffi::c_void) -> usize;
    /// The room of the block that `size` bytes get.
    fn mi_good_size(size: usize) -> usize;
}

/// mimalloc keeps a block that shrinks to no less than half its size, and a list that grew by
/// doubling is nearly always over half full: `shrink_to_fit` and `into_boxed_slice` would give
/// nothing back. Here a block that shrinks moves to a smaller one wherever there is one.
pub struct Heap;

// SAFETY: every block is mimalloc's; a move copies what both blocks have room for.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MiMalloc.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MiMalloc.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        MiMalloc.dealloc(p, layout);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if size >= layout.size() || mi_good_size(size) >= mi_usable_size(p.cast()) {
            return MiMalloc.realloc(p, layout, size);
        }
        let to = MiMalloc.alloc(Layout::from_size_align_unchecked(size, layout.align()));
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(p, to, size);
            MiMalloc.dealloc(p, layout);
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room<T>(list: &[T]) -> usize {
        // SAFETY: the start of a list's block.
        unsafe { mi_usable_size(list.as_ptr().cast()) }
    }

    /// Lists over half full, of small and of large blocks, end in the block of their size.
    #[test]
    fn a_list_cut_to_what_it_holds_gives_the_rest_back() {
        for (n, grown) in [(5, 8), (70, 128), (3_000, 4_096), (300_000, 524_288)] {
            let mut list: Vec<u64> = Vec::with_capacity(grown);
            list.extend(0..n);
            let before = room(&list);
            list.shrink_to_fit();
            assert!(list.iter().copied().eq(0..n));
            // SAFETY: asks for a size's block.
            let own = unsafe { mi_good_size(n as usize * 8) };
            assert!(
                room(&list) < before && room(&list) <= own.max(n as usize * 8 + 4096),
                "{n} of {grown}"
            );
        }
    }

    /// A block asked for with an alignment keeps it when it shrinks.
    #[test]
    fn a_smaller_block_is_aligned_as_the_first() {
        let old = Layout::from_size_align(4096, 256).unwrap();
        // SAFETY: the block is written before it is read, and freed as it was last made.
        unsafe {
            let p = Heap.alloc(old);
            p.write_bytes(7, 4096);
            let p = Heap.realloc(p, old, 1500);
            assert_eq!(p as usize % 256, 0);
            assert!((0..1500).all(|i| *p.add(i) == 7));
            Heap.dealloc(p, Layout::from_size_align(1500, 256).unwrap());
        }
    }
}

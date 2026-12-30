//! `velt`'s allocator, the compiler's and, for the JIT's programs, the one their blocks come from
//! (the runtime's `velt_heap_alloc` and std's heap hooks call the same mimalloc). Declared by the
//! library, so the test binaries that drive it allocate the same way as `velt`.

use std::alloc::{GlobalAlloc, Layout};

use libmimalloc_sys as mi;

#[global_allocator]
static GLOBAL: Mimalloc = Mimalloc;

/// mimalloc, asked for an alignment only where its blocks don't have it anyway. `mimalloc::MiMalloc` asks
/// always, and mimalloc answers with a larger block (and more work, for `free` too) when the page it looks
/// at first has none left and the size isn't a power of two.
struct Mimalloc;

/// Whether every block of `size` bytes has this alignment: mimalloc aligns them to 8 bytes, and those of 16
/// and more to 16, as C asks of `malloc`.
#[inline]
const fn is_given(size: usize, align: usize) -> bool {
    align <= 8 || (align == 16 && size >= 16)
}

// SAFETY: mimalloc's blocks have the size and alignment asked for, null where there is no memory; its
// `free` and `realloc` take every block, asked for with an alignment or without.
unsafe impl GlobalAlloc for Mimalloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: a call with plain numbers.
        unsafe {
            match is_given(layout.size(), layout.align()) {
                true => mi::mi_malloc(layout.size()),
                false => mi::mi_malloc_aligned(layout.size(), layout.align()),
            }
            .cast()
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        unsafe {
            match is_given(layout.size(), layout.align()) {
                true => mi::mi_zalloc(layout.size()),
                false => mi::mi_zalloc_aligned(layout.size(), layout.align()),
            }
            .cast()
        }
    }

    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        // SAFETY: the caller's, that `block` is one of this allocator's.
        unsafe { mi::mi_free(block.cast()) }
    }

    #[inline]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as above.
        unsafe {
            match is_given(size, layout.align()) {
                true => mi::mi_realloc(block.cast(), size),
                false => mi::mi_realloc_aligned(block.cast(), size, layout.align()),
            }
            .cast()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" {
        /// mimalloc's: whether `p` points into its heap.
        fn mi_is_in_heap_region(p: *const std::ffi::c_void) -> bool;
    }

    /// The compiler's own blocks are mimalloc's, whichever crate links the runtime.
    #[test]
    fn velt_allocates_from_mimalloc() {
        let block = Box::new([7u8; 64]);
        // SAFETY: asks about an address; reads nothing through it.
        let ours = unsafe { mi_is_in_heap_region(block.as_ptr().cast()) };
        assert!(ours, "the global allocator is not mimalloc");
    }

    /// Blocks of `size` bytes at `align`, enough of them to go over several of mimalloc's pages: aligned,
    /// zeroed where that was asked, apart from each other, and the same bytes after they grew and shrank.
    fn check(size: usize, align: usize) {
        let of = |size| Layout::from_size_align(size, align).unwrap();
        let count = (100_000 / size).clamp(3, 40);
        let blocks: Vec<*mut u8> = (0..count)
            .map(|n| {
                // SAFETY: the size isn't zero; the bytes written are the block's.
                unsafe {
                    let zeroed = n % 2 == 0;
                    let block = match zeroed {
                        true => GLOBAL.alloc_zeroed(of(size)),
                        false => GLOBAL.alloc(of(size)),
                    };
                    assert!(!block.is_null() && block.addr() % align == 0);
                    let bytes = std::slice::from_raw_parts_mut(block, size);
                    assert!(!zeroed || bytes.iter().all(|b| *b == 0));
                    bytes.fill(n as u8);
                    block
                }
            })
            .collect();
        for (n, mut block) in blocks.into_iter().enumerate() {
            let mut now = size;
            for next in [size + 1, size * 3, size.div_ceil(2), 1, 17] {
                // SAFETY: the block is resized by the size it has; what both sizes have is written.
                unsafe {
                    block = GLOBAL.realloc(block, of(now), next);
                    assert!(!block.is_null() && block.addr() % align == 0);
                    let bytes = std::slice::from_raw_parts_mut(block, next);
                    let kept = now.min(next);
                    assert!(
                        bytes[..kept].iter().all(|b| *b == n as u8),
                        "{size} at {align}"
                    );
                    bytes.fill(n as u8);
                }
                now = next;
            }
            // SAFETY: freed once, by the size it has.
            unsafe { GLOBAL.dealloc(block, of(now)) };
        }
    }

    #[test]
    fn blocks_have_the_alignment_asked_for() {
        let large = [4096, 5000, 9000, 40_000, 70_000, 600_000, 3_000_000];
        for align in [1, 2, 4, 8, 16, 32, 64] {
            for size in (1..=2100).chain(large) {
                check(size, align);
            }
        }
        check(5000, 4096);
    }

    #[test]
    fn an_alignment_is_asked_for_only_where_it_is_not_given() {
        for (size, align, given) in [
            (1, 1, true),
            (1, 8, true),
            (8, 16, false),
            (15, 16, false),
            (16, 16, true),
            (64, 32, false),
        ] {
            assert_eq!(is_given(size, align), given, "{size} at {align}");
        }
    }
}

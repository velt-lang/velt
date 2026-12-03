//! The breadcrumb table of a non-ASCII heap string (#377, docs/internals/design/strings.md
//! "Breadcrumbs"): its layout and its free, which a buffer's release does. Building, extending
//! and reading the table, and the positions it translates, are std's
//! (std/lang/string/crumbs.velt, std/lang/string/positions.velt, #2816).
//!
//! A table that ran out of room was replaced by a copy twice its size while another thread might
//! still read the old one, so the old one is chained from the new one (`prev`) and freed with
//! it.

use std::alloc::Layout;
use std::sync::atomic::AtomicU64;

use super::heap;

/// The alignment tables are allocated with, on every target: std's `rawAlloc`'s.
const TABLE_ALIGN: u64 = 8;

/// A breadcrumb table: 24 bytes of header, then `cap` `u32` entries.
///
/// Each header field takes 8 bytes on every target, as std/lang/string/crumbs.velt (whose `usize`
/// is 64-bit on wasm32 too) lays it out.
#[repr(C)]
struct Table {
    /// Entries in use.
    len: AtomicU64,
    /// Entries the allocation holds.
    cap: u64,
    /// The address of a table this one replaced while another thread might still read it (freed
    /// with this one), or 0.
    prev: u64,
}

const _: () = assert!(std::mem::size_of::<Table>() == 24);

impl Table {
    fn layout(cap: usize) -> Layout {
        let size = std::mem::size_of::<Table>() + cap * std::mem::size_of::<u32>();
        Layout::from_size_align(size, std::mem::align_of::<Table>())
            .unwrap_or_else(|_| crate::panic::fatal("string too long"))
    }
}

/// Free a table and the tables it replaced.
///
/// # Safety
/// `t` must be null or a table nobody reads any more.
#[inline]
pub(super) unsafe fn free(t: *mut u8) {
    if !t.is_null() {
        free_chain(t as *mut Table);
    }
}

#[cold]
unsafe fn free_chain(mut t: *mut Table) {
    while !t.is_null() {
        let prev = heap::table_of((*t).prev) as *mut Table;
        let size = Table::layout((*t).cap as usize).size() as u64;
        crate::mem::velt_rt_free(t as *mut u8, size, TABLE_ALIGN);
        t = prev;
    }
}

/// Attach an empty table with room for `cap` entries to the non-ASCII heap buffer at `data`, as
/// std's first translation does (std/lang/string/crumbs.velt); for the runtime's tests.
///
/// # Safety
/// `data` must be a live buffer with a header and no table.
#[cfg(test)]
pub(super) unsafe fn attach_for_test(data: *mut u8, cap: usize) {
    let l = Table::layout(cap);
    let t = crate::mem::velt_rt_alloc(l.size() as u64, TABLE_ALIGN) as *mut Table;
    assert!(!t.is_null());
    t.write(Table {
        len: AtomicU64::new(0),
        cap: cap as u64,
        prev: 0,
    });
    heap::crumbs(data).store(
        heap::field_of(t as *mut u8),
        std::sync::atomic::Ordering::Release,
    );
}

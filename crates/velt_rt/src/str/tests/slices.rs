//! Shared slices (#402): which pieces share their buffer, and that everything that reads a heap
//! string's buffer (counts, layout, lone surrogates, breadcrumbs, the per-thread cursor, appends)
//! finds a slice's. Run with `VELT_RT_DEBUG_ALLOC=1` to have the allocator check that every buffer
//! is freed once, with the layout it was allocated with.

use super::*;

/// Does `s` point into the buffer of `parent`'s bytes?
fn inside(s: &VeltStr, parent: &VeltStr) -> bool {
    let (p, n) = (bytes(parent).as_ptr() as usize, parent.len());
    (p..p + n).contains(&(bytes(s).as_ptr() as usize))
}

#[test]
fn large_pieces_share_and_small_ones_copy() {
    let text = "abcdefghij".repeat(100);
    let s = Owned(VeltStr::from_bytes(text.as_bytes()));
    let tail = Owned(unsafe { s.0.substring(10, 1000) });
    assert!(tail.0.is_slice() && inside(&tail.0, &s.0), "{:?}", tail.0);
    assert_eq!(bytes(&tail.0), &text.as_bytes()[10..]);
    // A slice of a slice shares the same buffer.
    let inner = Owned(unsafe { tail.0.substring(100, 800) });
    assert!(inner.0.is_slice() && inside(&inner.0, &s.0));
    assert_eq!(inner.0.buffer(), s.0.buffer());
    assert_eq!(bytes(&inner.0), &text.as_bytes()[110..810]);
    // Under a quarter of the buffer: a copy, so a slice never pins more than 4x its size.
    let small = Owned(unsafe { s.0.substring(0, 200) });
    assert!(!small.0.is_slice() && small.0.is_heap() && !inside(&small.0, &s.0));
    // Short pieces stay inline.
    let short = unsafe { s.0.substring(3, 9) };
    assert!(short.is_inline() && bytes(&short) == b"defghi");
}

#[test]
fn a_slice_outlives_its_parent() {
    let text = "the quick brown fox jumps over the lazy dog, ".repeat(10);
    let mut s = VeltStr::from_bytes(text.as_bytes());
    let mut tail = unsafe { s.substring(4, text.len()) };
    let copy = unsafe { tail.share() };
    unsafe { s.release() };
    assert_eq!(bytes(&tail), &text.as_bytes()[4..]);
    unsafe { tail.release() };
    // The last reference frees the buffer, with the layout it was allocated with.
    assert_eq!(bytes(&copy), &text.as_bytes()[4..]);
    drop(Owned(copy));
}

#[test]
fn appending_to_a_slice_copies_it() {
    let text = "0123456789".repeat(10);
    let s = Owned(VeltStr::from_bytes(text.as_bytes()));
    let mut tail = unsafe { s.0.substring(50, 100) };
    assert!(tail.is_slice());
    unsafe { tail.push_wtf8(b"!", None) };
    assert!(!tail.is_slice() && !inside(&tail, &s.0));
    assert_eq!(bytes(&tail), format!("{}!", &text[50..]).as_bytes());
    assert_eq!(bytes(&s.0), text.as_bytes(), "the parent is untouched");
    // An ASCII push onto a slice (the builder's fast path) copies too.
    let mut other = unsafe { s.0.substring(10, 90) };
    unsafe { other.push_ascii(b"xyz") };
    assert!(!other.is_slice());
    assert_eq!(bytes(&other), format!("{}xyz", &text[10..90]).as_bytes());
    unsafe { other.release() };
    drop(Owned(tail));
}

#[test]
fn ascii_slices_of_non_ascii_buffers_free_with_the_header() {
    // The slice is ASCII, its buffer is not: freeing the last reference through the slice
    // must use the buffer's layout (with a header), which only the slice's own bit tells.
    let text = format!("é{}", "plain ascii text ".repeat(8));
    let mut s = VeltStr::from_bytes(text.as_bytes());
    let tail = Owned(unsafe { s.substring(2, text.len()) });
    assert!(tail.0.is_slice() && tail.0.is_ascii() && tail.0.buffer_kind().1);
    unsafe { s.release() };
    assert_eq!(bytes(&tail.0), &text.as_bytes()[2..]);
    // ASCII again: the 23-byte inline limit applies.
    let t = Owned(unsafe { tail.0.substring(0, 40) });
    assert!(t.0.is_slice() && t.0.units() == 40);
}

#[test]
fn a_remembered_slice_buffer_bumps_the_epoch_when_freed() {
    let text = "é日😀a".repeat(100);
    let mut s = VeltStr::from_bytes(text.as_bytes());
    // Past the first character, `é` (2 bytes).
    let mut tail = unsafe { s.substring(2, text.len()) };
    unsafe { tail.mark_remembered() };
    unsafe { s.release() };
    let before = recent::epoch();
    unsafe { tail.release() };
    assert!(recent::epoch() > before);
}

#[test]
fn lone_surrogates_in_a_sliced_buffer() {
    // A buffer with lone surrogates: a slice can't know its own count, so it says unknown and
    // counts when asked; a buffer without them gives 0 to every slice.
    let mut text = "x".repeat(40).into_bytes();
    text.extend_from_slice(&enc3(HI));
    text.extend_from_slice("é".repeat(40).as_bytes());
    let s = Owned(VeltStr::from_bytes(&text));
    assert_eq!(unsafe { s.0.lone() }, 1);
    let with = Owned(unsafe { s.0.substring(10, text.len()) });
    assert!(with.0.is_slice());
    assert_eq!(unsafe { with.0.lone() }, wtf8::LONE_UNKNOWN);
    assert!(!unsafe { with.0.is_well_formed() });
    let without = Owned(unsafe { s.0.substring(43, text.len()) });
    assert!(without.0.is_slice() && unsafe { without.0.is_well_formed() });
    // The buffer's own count is not overwritten by a slice's.
    assert_eq!(unsafe { s.0.lone() }, 1);
    // A slice ending in a high surrogate joins a low one appended to it.
    let end = Owned(unsafe { s.0.substring(0, 43) });
    assert!(end.0.is_slice());
    let mut joined = unsafe { end.0.share() };
    unsafe { joined.push_wtf8(&enc3(LO), None) };
    assert_eq!(&bytes(&joined)[40..], "😀".as_bytes());
    assert!(unsafe { joined.is_well_formed() });
    drop(Owned(joined));
}

#[test]
fn slices_cross_threads() {
    let text = "shared between threads ".repeat(50);
    let s = Owned(VeltStr::from_bytes(text.as_bytes()));
    let slices: Vec<VeltStr> = (0..8)
        .map(|i| unsafe { s.0.substring(i, text.len() - i) })
        .collect();
    let threads: Vec<_> = slices
        .into_iter()
        .enumerate()
        .map(|(i, mut t)| {
            let want = text.as_bytes()[i..text.len() - i].to_vec();
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let c = Owned(unsafe { t.substring(1, t.len()) });
                    assert_eq!(bytes(&c.0), &want[1..]);
                }
                unsafe { t.release() };
            })
        })
        .collect();
    for t in threads {
        t.join().expect("thread");
    }
}

#[test]
fn the_program_s_epoch_is_raised_above_the_runtime_s_then_bumped_by_frees() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    // A word of the program's (std's `STR_EPOCH`), handed over as `velt_rt_statics` does.
    let word: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
    let before = recent::epoch();
    unsafe { crate::str::use_epoch(word) };
    assert!(word.load(Relaxed) > before);
    // The heap epoch is the word now. Other tests' frees keep bumping it, so it is read after
    // the word and is at least as high (the fallback stays below it).
    let handed_over = word.load(Relaxed);
    assert!(recent::epoch() >= handed_over);
    // A remembered buffer freed bumps the program's word.
    let text = "é日😀a".repeat(100);
    let mut s = VeltStr::from_bytes(text.as_bytes());
    unsafe { heap::mark_remembered(s.ptr()) };
    let at = word.load(Relaxed);
    unsafe { s.release() };
    assert!(word.load(Relaxed) > at);
}

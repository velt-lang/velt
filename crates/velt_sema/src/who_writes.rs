//! For measuring only: how many functions of libraries and of the program each pass writes, and a number for
//! what it wrote of the libraries', by which two checks can be compared (`VELT_SEMA_WROTE`).

use std::cell::RefCell;

use rustc_hash::FxHasher;

use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::units::codec::content_of;

thread_local! {
    static WAS: RefCell<Option<Vec<(u64, u64)>>> = const { RefCell::new(None) };
}

/// Says what was written since it was last asked.
pub(crate) fn after(cx: &Ctx, pass: &str) {
    use std::hash::Hasher;
    if std::env::var_os("VELT_SEMA_WROTE").is_none() {
        return;
    }
    let there = |i: usize| {
        crate::body::lazy_std::walks(cx, DefId(i as u32)) && cx.try_fn(DefId(i as u32)).is_some()
    };
    let now: Vec<(u64, u64)> = (0..cx.defs.len())
        .map(|i| match there(i) {
            true => (content_of(&cx.defs[i]), content_of(&cx.info[i])),
            false => (0, 0),
        })
        .collect();
    let was = WAS.with(|w| w.borrow_mut().take());
    if let (Some(was), false) = (&was, pass == "the start") {
        // Of libraries, then of the program: bodies, records, new ones.
        let mut n = [[0usize; 3]; 2];
        let mut told = FxHasher::default();
        for (i, is) in now.iter().enumerate().filter(|(i, _)| there(*i)) {
            let Some(f) = cx.try_fn(DefId(i as u32)) else {
                continue;
            };
            let scope = &cx.scopes[f.module];
            let library = scope.is_std || scope.is_library;
            let old = was.get(i).copied().unwrap_or((0, 0));
            if old == *is {
                continue;
            }
            let n = &mut n[usize::from(!library)];
            match old == (0, 0) {
                true => n[2] += 1,
                false => {
                    n[0] += usize::from(old.0 != is.0);
                    n[1] += usize::from(old.1 != is.1);
                }
            }
            if library {
                told.write_usize(i);
                told.write_u64(is.0);
                told.write_u64(is.1);
            }
        }
        if n != [[0; 3]; 2] {
            let ([b, r, m], [ob, or, om]) = (n[0], n[1]);
            let told = told.finish();
            eprintln!(
                "velt-sema: wrote: {pass}: libraries {b} bodies {r} records {m} new, own {ob} {or} {om}, as {told:016x}"
            );
        }
    }
    WAS.with(|w| *w.borrow_mut() = Some(now));
}

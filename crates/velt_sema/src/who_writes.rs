//! For measuring only: how many functions of libraries and of the program each pass writes, and a number for
//! what it wrote of the libraries', by which two checks can be compared (`VELT_SEMA_WROTE`).

use std::cell::RefCell;

use rustc_hash::FxHasher;

use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::units::codec::content_of;

/// The number of each library function after each pass, as the first reload left them.
static FIRST: std::sync::Mutex<std::collections::BTreeMap<String, Vec<(u64, u64)>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

thread_local! {
    /// The library functions that are others than there after a pass before this one.
    static OTHER: RefCell<rustc_hash::FxHashSet<usize>> = RefCell::default();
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
    against_first(cx, pass, &now);
    WAS.with(|w| *w.borrow_mut() = Some(now));
}

/// Says how many functions of libraries this pass leaves otherwise than the first reload's did, those that
/// were others before it left out.
fn against_first(cx: &Ctx, pass: &str, now: &[(u64, u64)]) {
    if !matches!(
        cx.rules,
        crate::kept_rules::Asked::By(..) | crate::kept_rules::Asked::ByToo(..)
    ) {
        return;
    }
    if pass == "the start" {
        OTHER.with(|o| o.borrow_mut().clear());
    }
    let library = |i: usize| {
        cx.try_fn(DefId(i as u32)).is_some_and(|f| {
            let s = &cx.scopes[f.module];
            s.is_std || s.is_library
        })
    };
    {
        let mut first = FIRST.lock().unwrap();
        let Some(was) = first.get(pass) else {
            first.insert(pass.to_string(), now.to_vec());
            return;
        };
        let mut names = vec![];
        let (mut bodies, mut records, mut of) = (0, 0, 0);
        for (i, is) in now.iter().enumerate().filter(|(i, _)| library(*i)) {
            of += 1;
            let old = was.get(i).copied().unwrap_or((0, 0));
            if old != *is && OTHER.with(|o| o.borrow_mut().insert(i)) {
                bodies += usize::from(old.0 != is.0);
                records += usize::from(old.1 != is.1);
                if names.len() < 4 {
                    names.push(cx.fn_info(DefId(i as u32)).name.clone());
                }
            }
        }
        if !names.is_empty() || pass == "the start" {
            let n = OTHER.with(|o| o.borrow().len());
            eprintln!("velt-sema: OTHER {pass}: {bodies} bodies {records} records, {n} so far of {of}: {}", names.join(", "));
        }
    }
}

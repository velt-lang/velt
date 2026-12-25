//! Bodies checked again within a round, as what they read of the error sets has changed since
//! (`ThrowCheck::observed`): a `catch` variable's type is the set known when its body was checked,
//! and a closure or a function checked later may add to it. Each is checked again with what is known
//! now, and what it throws then may be what another one read, so until nothing changes.
//!
//! Between the bodies' check and the passes after it, when nothing has changed a body yet: a body
//! is checked again as if for the first time (`body::recheck::forget_all`).

use rustc_hash::FxHashSet;

use crate::body::recheck;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// How many times the bodies whose reads changed are checked again, at most: the rounds decide
/// then, as without this.
const MOST: usize = 64;

/// Checks the bodies again whose reads changed (module docs).
pub(crate) fn check_again(cx: &mut Ctx) {
    if cx.body_records.is_none() || !cx.fn_sites.user_vars || cx.units {
        return;
    }
    let trace = std::env::var_os("VELT_WHY").is_some();
    let mut total = 0;
    for n in 0..MOST {
        let stale = stale(cx);
        if trace {
            let names: Vec<String> = (stale.iter().take(4))
                .map(|&d| {
                    cx.global(d)
                        .map_or_else(|| cx.fn_info(d).name.clone(), |g| g.name.clone())
                })
                .collect();
            eprintln!("STALE {n}: {} {names:?}", stale.len());
        }
        if stale.is_empty() {
            break;
        }
        total += stale.len();
        cx.forget_assumed(&stale);
        if recheck::forget_all(cx, &stale).is_err() {
            return;
        }
        cx.hold_known();
        for &d in &stale {
            match cx.global(d).is_some() {
                true => crate::body::ensure_global(cx, d),
                false => crate::body::ensure_body(cx, d),
            }
        }
    }
    if trace {
        eprintln!("STALE all {total}");
    }
}

/// The bodies that read something else of the error sets than is known now, in the order of their
/// checks.
fn stale(cx: &mut Ctx) -> Vec<DefId> {
    cx.fn_sites.known_now = None;
    cx.closures_again();
    let assumed = cx.fn_sites.var_sets.assumed.len();
    let mut found = vec![];
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    for i in 0..cx.throw_checks.len() {
        let Some(d) = recheck::reader_of(cx, i).filter(|d| !seen.contains(d)) else {
            continue;
        };
        let c = cx.throw_checks[i].clone();
        let now = super::srcs_now(cx, &c.srcs);
        let now = cx.assume_vars_known(now);
        let now = cx.canon_error(now);
        let had = cx.canon_error(c.observed);
        if now != had {
            seen.insert(d);
            found.push((recheck::recorded_at(cx, d), d));
        }
    }
    cx.fn_sites.var_sets.assumed.truncate(assumed);
    found.sort_by_key(|&(at, d)| (at, d.0));
    found.into_iter().map(|(_, d)| d).collect()
}

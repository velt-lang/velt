//! By units (#2943), the app's check starts from the conversions, writes and looks std's check
//! recorded in all of std's bodies (`units::Summaries::copies`), while a whole-program check has
//! those of the std bodies it checked: the code the program reaches. A write in a std body no
//! program code reaches made the app's check report a copy the whole-program check doesn't, or
//! name that write instead of the program's own; a field write through `any` in one kept a copy the
//! whole-program check makes a view. So the app's check drops the copies and
//! writes std's check recorded inside the bodies the units walk doesn't reach
//! ([`drop_unreached`]); what std recorded outside a body (an initializer, a default value)
//! stays. Whether `json`'s check looks at values is asked of the same copies
//! ([`copies_or_freezes`]).
//!
//! A check of both units in one context (`VELT_UNITS=1`) checks every std body too, in the same
//! lists as the program's: there the copies std's bodies recorded are dropped the same way, by
//! the program's live walk (`lazy_std::program_walk`). `CustomEvent`'s options copy was refused
//! for any program that writes a field through `any` (#5340).

use rustc_hash::FxHashMap;
use velt_common::{FileId, Span};

use super::Copies;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnSource};
use crate::hir::DefId;

/// The std directories whose functions lowering and the generators call by name (`body_spans`).
const HOOKED: &[&str] = &[
    velt_common::std_dir!(prelude),
    velt_common::std_dir!(lang_hooks),
];

/// The span of the body of each std function with one that a program reaches through the
/// walk, for std's unit (`units::Summaries::body_spans`). Not those lowering and the generators
/// call by name, which the walk doesn't follow and a whole-program check has checked: the
/// functions of the prelude and the hooks, and the free functions of the modules lowering looks
/// into (`lazy_std::named_module`). What std recorded in them stays. Nor those of the packages in the
/// unit: a whole-program check has checked every one of theirs, called or not.
pub(crate) fn body_spans(cx: &Ctx) -> Vec<(DefId, Span)> {
    let mut out = vec![];
    for (i, info) in cx.info.iter().enumerate() {
        let DefInfo::Fn(f) = info else { continue };
        if !cx.modules[f.module].is_std {
            continue;
        }
        let path = cx.modules[f.module].path.as_str();
        let free = f.kind == crate::defs::FnKind::Free;
        if HOOKED.iter().any(|d| path.starts_with(d))
            || (free && crate::body::lazy_std::named_module(path) == Some(true))
        {
            continue;
        }
        let span = match f.source.get() {
            Some(FnSource::Decl(d)) => d.body.span,
            Some(FnSource::Default(_, b)) => b.span,
            None => continue,
        };
        out.push((DefId(i as u32), span));
    }
    out
}

/// How many of each list std's check left, in [`retain_reached`]'s order, for std's unit
/// (`units::Summaries::copies_lens`).
pub(crate) fn lens(c: &Copies) -> Vec<u32> {
    let m = c.mark();
    (m.iter().copied())
        .chain([c.type_spreads.len()])
        .map(|n| n as u32)
        .collect()
}

/// In the app's stage of a check by units: drop from `c` what std's check recorded in the bodies
/// of std functions the program doesn't reach (module docs).
pub(super) fn drop_unreached(cx: &mut Ctx, c: &mut Copies) {
    let Some(r) = reached(cx) else {
        return;
    };
    let keep = |s: Span| r.keeps(s);
    let n = |k: usize| r.std_len(cx, k);
    // The copies (each an error at std's code), and the field and record writes (each named as the
    // write a copy misses, and one of a field a copy lacks keeps it no view:
    // `view_spreads::copies_seen_through_views`). Not the looks: the walk doesn't follow every hook
    // a whole-program check reaches (formatting `any` values, which prints what a program converts
    // to one), and those are about the program's values, at its own code.
    let kept: Vec<bool> = (c.copies.iter().enumerate())
        .map(|(i, x)| i >= n(0) || keep(x.span))
        .collect();
    retain_reached(&mut c.copies, n(0), |x| keep(x.span));
    renumber_copies(c, &kept);
    retain_reached(&mut c.writes, n(1), |x| keep(x.span));
    retain_reached(&mut c.record_writes, n(5), |x| keep(x.1));
}

/// Does the program make an object copy, freeze an object or cast one to a view that names fewer
/// fields than it has (`super::view_spreads`; whether `json`'s check looks at
/// values)? In the app's stage of a check by units, std's count where the program reaches them,
/// as [`drop_unreached`] keeps them: the copy in a std body no program code reaches (`EventInit`
/// in `CustomEvent`'s options) had every program's generic code looked at, and a getter literal
/// cast to `Box<T>` at `T = void` reported as a `void` field the whole-program check never makes.
pub(crate) fn copies_or_freezes(cx: &mut Ctx) -> bool {
    // A literal that lost a field (`left_out`; none of std's is noted).
    if !cx.object_copies.left_out.made.is_empty() {
        return true;
    }
    let r = reached(cx);
    let c = &cx.object_copies;
    // What std recorded where the program doesn't reach is not the program's.
    let mine = |k: usize, i: usize, s: Span| {
        (r.as_ref()).is_none_or(|r| i >= r.std_len(cx, k) || r.keeps(s))
    };
    if (c.copies.iter().enumerate()).any(|(i, x)| mine(0, i, x.span))
        || (c.frozen.iter().enumerate()).any(|(i, x)| mine(7, i, x.span))
    {
        return true;
    }
    let casts: Vec<super::ViewCast> = (c.view_casts.iter().enumerate())
        .filter(|(i, v)| mine(6, *i, v.span))
        .map(|(_, v)| v.clone())
        .collect();
    casts.iter().any(|v| super::view_spreads::loses(cx, v))
}

/// In the app's stage of a check by units, or once std's bodies are checked in a check of both
/// units in one context, which of std's spans are in code the program has: outside std's
/// function bodies, or in those the units walk reaches. `None` otherwise (all are).
fn reached(cx: &mut Ctx) -> Option<Reached> {
    if cx.units && cx.units_stage == crate::units::Stage::Both && cx.both_std_end > 0 {
        return Some(reached_in_one_context(cx));
    }
    if !cx.units || cx.units_stage != crate::units::Stage::App {
        return None;
    }
    // Lengths of another layout of the lists (a unit summary of an older compiler) are not
    // read; the count follows [`lens`], so a list added to `Copies::mark` keeps this working.
    if cx.unit_sums.body_spans.get().is_empty()
        || cx.unit_sums.copies_lens.len() != lens(&Copies::default()).len()
    {
        return None;
    }
    let live = crate::body::lazy_std::units_live_set(cx);
    let all = Merged::new(cx.unit_sums.body_spans.get().iter().map(|&(_, s)| s));
    let reached = Merged::new(
        (cx.unit_sums.body_spans.get().iter())
            .filter(|(d, _)| live.contains(d))
            .map(|&(_, s)| s),
    );
    Some(Reached {
        all,
        reached,
        one_context: false,
    })
}

/// [`reached`] in a check of both units in one context: std's definitions are those before
/// `Ctx::both_std_end`, and the program's live walk says which it reaches.
fn reached_in_one_context(cx: &mut Ctx) -> Reached {
    let end = cx.both_std_end;
    let spans: Vec<(DefId, Span)> = (body_spans(cx).into_iter())
        .filter(|(d, _)| d.0 < end)
        .collect();
    let live: Vec<bool> = crate::body::lazy_std::program_walk(cx, |cx| {
        crate::body::lazy_std::prepare_walk(cx);
        (spans.iter())
            .map(|&(d, _)| crate::body::lazy_std::walks(cx, d))
            .collect()
    });
    let all = Merged::new(spans.iter().map(|&(_, s)| s));
    let reached = Merged::new(
        (spans.iter().zip(&live))
            .filter(|(_, &l)| l)
            .map(|(&(_, s), _)| s),
    );
    Reached {
        all,
        reached,
        one_context: true,
    }
}

/// The bodies of std's functions ([`body_spans`]), and those the program reaches.
struct Reached {
    all: Merged,
    reached: Merged,
    /// In one context, std's records and the program's share the lists: each is asked
    /// ([`Reached::std_len`]); the program's are in no std body.
    one_context: bool,
}

impl Reached {
    /// How many of list `k` std's check recorded first, which [`Reached::keeps`] is asked of:
    /// from std's unit (`units::Summaries::copies_lens`), or all of them in one context.
    fn std_len(&self, cx: &Ctx, k: usize) -> usize {
        match self.one_context {
            true => usize::MAX,
            false => cx.unit_sums.copies_lens[k] as usize,
        }
    }

    /// Is what std recorded at `s` the program's?
    fn keeps(&self, s: Span) -> bool {
        s == Span::DUMMY || !self.all.holds(s) || self.reached.holds(s)
    }
}

/// The dynamic conversions' sources name copies by their index (`Store::Copy`): after the copies
/// `kept` says are gone, each names its copy's new index, and none a dropped one.
fn renumber_copies(c: &mut Copies, kept: &[bool]) {
    use crate::copy_flow::Store;
    let mut new = Vec::with_capacity(kept.len());
    let mut next = 0u32;
    for &k in kept {
        new.push(k.then_some(next));
        next += u32::from(k);
    }
    for sources in &mut c.dyn_sources {
        sources.retain_mut(|s| match s {
            Store::Copy(i) => match new.get(*i as usize).copied().flatten() {
                Some(j) => {
                    *i = j;
                    true
                }
                None => false,
            },
            _ => true,
        });
    }
}

/// Keep the elements of `v` from index `std` on (the app's own), and those before it that `keep`
/// says.
fn retain_reached<T>(v: &mut Vec<T>, std: usize, keep: impl Fn(&T) -> bool) {
    let mut i = 0;
    v.retain(|x| {
        i += 1;
        i > std || keep(x)
    });
}

/// Spans merged into disjoint ranges per file (bodies nest: a function declared in another).
struct Merged(FxHashMap<FileId, Vec<(u32, u32)>>);

impl Merged {
    fn new(spans: impl Iterator<Item = Span>) -> Self {
        let mut by_file: FxHashMap<FileId, Vec<(u32, u32)>> = FxHashMap::default();
        for s in spans {
            by_file.entry(s.file).or_default().push((s.lo, s.hi));
        }
        for v in by_file.values_mut() {
            v.sort_unstable();
            let mut out: Vec<(u32, u32)> = Vec::with_capacity(v.len());
            for &(lo, hi) in v.iter() {
                match out.last_mut() {
                    Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
                    _ => out.push((lo, hi)),
                }
            }
            *v = out;
        }
        Merged(by_file)
    }

    /// Does one of the ranges hold `s`?
    fn holds(&self, s: Span) -> bool {
        let Some(v) = self.0.get(&s.file) else {
            return false;
        };
        let i = v.partition_point(|&(lo, _)| lo <= s.lo);
        i > 0 && s.hi <= v[i - 1].1
    }
}

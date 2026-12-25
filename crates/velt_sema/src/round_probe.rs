//! TEMPORARY (#5671): the bodies a round that went on left as they were and a whole one checks otherwise.
use std::cell::RefCell;
use std::fmt::Write as _;
use rustc_hash::FxHashMap;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};
type Bodies = FxHashMap<(String, u32), String>;
thread_local!(static LAST: RefCell<Option<(Bodies, Vec<String>)>> = const { RefCell::new(None) });
fn named(cx: &Ctx, text: &str, tys: &mut FxHashMap<u32, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("Id(") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail.find(')').unwrap_or(0);
        match tail[..end].parse::<u32>() {
            Ok(n) if head.ends_with("TyId(") => out.push_str(tys.entry(n).or_insert_with(|| cx.display(TyId(n)))),
            Ok(n) if head.ends_with("DefId(") => match &cx.info[n as usize] {
                crate::defs::DefInfo::Fn(f) => out.push_str(&f.name),
                crate::defs::DefInfo::Adt(a) => out.push_str(&a.name),
                _ => out.push('d'),
            },
            _ => out.push_str(&tail[..end]),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    // Plain numbers of types and implementations.
    for word in ["impl_index: ", "kept: ["] {
        let mut from = 0;
        while let Some(i) = out[from..].find(word) {
            let at = from + i + word.len();
            let n = out[at..].bytes().take_while(|b| b.is_ascii_digit() || (word.starts_with('k') && *b != b']')).count();
            out.replace_range(at..at + n, "_");
            from = at + 1;
        }
    }
    out
}
fn all(cx: &Ctx) -> Bodies {
    let mut now = Bodies::default();
    let mut tys = FxHashMap::default();
    for i in 0..cx.defs.len() {
        let Some(Def::Fn(f)) = &cx.defs[i] else { continue };
        let Some(info) = cx.try_fn(DefId(i as u32)) else { continue };
        if info.state != crate::defs::BodyState::Done || cx.scopes[info.module].is_std { continue; }
        let mut text = String::new();
        let _ = write!(text, "{f:?}");
        now.insert((f.name.clone(), f.span.lo), named(cx, &text, &mut tys));
    }
    now
}
pub(crate) fn on() -> bool { std::env::var_os("VELT_ROUND_PROBE").is_some() }
pub(crate) fn went_on(cx: &Ctx, again: &[DefId], changed: &[DefId]) {
    if !on() { return; }
    let name = |d: &DefId| match &cx.info[d.0 as usize] { crate::defs::DefInfo::Fn(f) => f.name.clone(), crate::defs::DefInfo::Adt(a) => a.name.clone(), crate::defs::DefInfo::Iface(a) => a.name.clone(), crate::defs::DefInfo::Enum(a) => a.name.clone(), crate::defs::DefInfo::Global(a) => a.qual_name.clone() };
    let a: Vec<String> = again.iter().map(name).collect();
    eprintln!("PROBE went on: again {} changed {:?}", a.len(), changed.iter().map(name).collect::<Vec<_>>());
    LAST.with(|l| *l.borrow_mut() = Some((all(cx), a)));
}
pub(crate) fn whole(cx: &Ctx) {
    if !on() { return; }
    if let Some((last, again)) = LAST.with(|l| l.borrow_mut().take()) {
        for (k, now) in all(cx) {
            let Some(old) = last.get(&k) else { eprintln!("PROBE   only in the whole round: {}", k.0); continue };
            if *old != now {
                let at = old.bytes().zip(now.bytes()).position(|(a, b)| a != b).unwrap_or(0);
                let cut = |s: &str| { let b = s.as_bytes(); String::from_utf8_lossy(&b[at.saturating_sub(120)..(at + 160).min(b.len())]).into_owned() };
                eprintln!("PROBE   differs: {} (checked again: {})\n      old …{}\n      new …{}", k.0, again.iter().any(|a| k.0.starts_with(a.as_str())), cut(old), cut(&now));
            }
        }
    }
}

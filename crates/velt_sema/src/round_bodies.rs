//! Measurement only: how many bodies a round checks differently from the round before.
use std::cell::RefCell;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};

type Row = (u64, u64, usize);
thread_local! {
    static LAST: RefCell<FxHashMap<&'static str, FxHashMap<String, Row>>> = RefCell::default();
    static FIRST: RefCell<FxHashMap<&'static str, FxHashMap<String, Row>>> = RefCell::default();
    static EVER: RefCell<FxHashMap<&'static str, rustc_hash::FxHashSet<String>>> = RefCell::default();
    static ROUND: RefCell<&'static str> = RefCell::default();
}

pub(crate) fn round(name: &'static str) {
    ROUND.with(|r| *r.borrow_mut() = name);
}

fn hash(s: &str) -> u64 {
    let mut h = FxHasher::default();
    s.hash(&mut h);
    h.finish()
}

/// `s` without its `throws` clauses and rejection types.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find(" throws ") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 8..];
        let mut depth = 0i32;
        let end = tail
            .find(|c: char| {
                match c {
                    '<' | '(' | '{' | '[' => depth += 1,
                    '>' | ')' | '}' | ']' => depth -= 1,
                    _ => {}
                }
                depth < 0 || depth == 0 && (c == ',' || c == ';')
            })
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn note(cx: &Ctx, at: &'static str) {
    if std::env::var_os("VELT_ROUND_BODIES").is_none() {
        return;
    }
    let mut tys: FxHashMap<u32, (u64, u64)> = FxHashMap::default();
    let mut now: FxHashMap<String, Row> = FxHashMap::default();
    for (i, d) in (0..cx.defs.len()).map(|i| (i, &cx.defs[i])) {
        let Some(Def::Fn(f)) = d else { continue };
        let own = !cx.modules.iter().any(|m| m.is_std && m.file == f.span.file);
        let text = format!("{:?} {:?} {:?}", f.params, f.ret, f.body);
        let (mut a, mut b) = (FxHasher::default(), FxHasher::default());
        let mut rest = text.as_str();
        while let Some(p) = rest.find("Id(") {
            let head = &rest[..p];
            head.hash(&mut a);
            head.hash(&mut b);
            let tail = &rest[p + 3..];
            let end = tail.find(')').unwrap_or(0);
            let n: u32 = tail[..end].parse().unwrap_or(0);
            if head.ends_with("Ty") {
                let h = *tys.entry(n).or_insert_with(|| {
                    let s = cx.display(TyId(n));
                    (hash(&s), hash(&plain(&s)))
                });
                h.0.hash(&mut a);
                h.1.hash(&mut b);
            } else if head.ends_with("Def") {
                let name = match cx.defs.get(n as usize) {
                    Some(Some(Def::Fn(g))) => g.name.clone(),
                    _ => format!("{:?}", cx.def_spans.get(n as usize)),
                };
                let _ = DefId(n);
                name.hash(&mut a);
                name.hash(&mut b);
            } else {
                n.hash(&mut a);
                n.hash(&mut b);
            }
            rest = &tail[end..];
        }
        rest.hash(&mut a);
        rest.hash(&mut b);
        let key = format!(
            "{}{}@{:?}#{i}",
            if own { "" } else { "std:" },
            f.name,
            f.span
        );
        let key = key.rsplit_once('#').map(|k| k.0.to_string()).unwrap_or(key);
        now.insert(key, (a.finish(), b.finish(), text.len()));
    }
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        let old = l.entry(at).or_default();
        let name = ROUND.with(|r| *r.borrow());
        for std in [false, true] {
            let mine = |k: &&String| k.starts_with("std:") == std;
            let all = now.keys().filter(mine).count();
            let size: usize = now.iter().filter(|(k, _)| mine(k)).map(|(_, r)| r.2).sum();
            let (mut new, mut changed, mut types, mut csize, mut names) = (0, 0, 0, 0, vec![]);
            for (k, r) in now.iter().filter(|(k, _)| mine(k)) {
                match old.get(k) {
                    None => new += 1,
                    Some(o) if o.0 != r.0 => {
                        changed += 1;
                        csize += r.2;
                        if o.1 != r.1 {
                            types += 1;
                        }
                        names.push(k.split('@').next().unwrap_or("").to_string());
                    }
                    _ => {}
                }
            }
            names.sort();
            names.truncate(6);
            eprintln!("round-bodies {at} {} [{name}] all={all} new={new} changed={changed} beyond-throws={types} share={:.1}% {names:?}",
                if std { "std" } else { "own" }, 100.0 * csize as f64 / size.max(1) as f64);
        }
        FIRST.with(|f| {
            let mut f = f.borrow_mut();
            let first = f.entry(at).or_insert_with(|| now.clone());
            EVER.with(|e| {
                let mut e = e.borrow_mut();
                let ever = e.entry(at).or_default();
                for (k, r) in now.iter() {
                    if old.get(k).is_some_and(|o| o.0 != r.0) || !first.contains_key(k) {
                        ever.insert(k.clone());
                    }
                }
                for std in [false, true] {
                    let mine = |k: &String| k.starts_with("std:") == std;
                    let size: usize = now.iter().filter(|(k, _)| mine(k)).map(|(_, r)| r.2).sum();
                    let part = |ks: Vec<usize>| (ks.len(), 100.0 * ks.iter().sum::<usize>() as f64 / size.max(1) as f64);
                    let from_first = part(now.iter().filter(|(k, r)| mine(k) && first.get(*k).is_none_or(|o| o.0 != r.0)).map(|(_, r)| r.2).collect());
                    let ever = part(now.iter().filter(|(k, _)| mine(k) && ever.contains(*k)).map(|(_, r)| r.2).collect());
                    eprintln!("round-total {at} {} other-than-first={} ({:.1}%) ever={} ({:.1}%)", if std { "std" } else { "own" }, from_first.0, from_first.1, ever.0, ever.1);
                }
            });
        });
        *old = now;
    });
}

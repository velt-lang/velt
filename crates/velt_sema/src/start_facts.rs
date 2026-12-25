//! For counting only: a check that starts from what the check before it, of the same program,
//! ended with (`VELT_START_FROM`, `VELT_START_SAVE`, `VELT_START_KINDS`).

use std::cell::RefCell;

use crate::body::lazy_std::Assumed;
use crate::throws::FnTypeSeeds;
use crate::union_views::Families;
use crate::units::codec::{Codec, Reader, Writer};

type Facts = (Assumed, FnTypeSeeds, Families);

thread_local! { static LAST: RefCell<Option<Facts>> = const { RefCell::new(None) }; }

/// What the round about to run starts with.
pub(crate) fn note(a: &Assumed, s: &FnTypeSeeds, v: &Families) {
    if std::env::var_os("VELT_START_SAVE").is_some() {
        LAST.with(|l| *l.borrow_mut() = Some((a.clone(), s.clone(), v.clone())));
    }
}

pub(crate) fn save() {
    let Some(path) = std::env::var_os("VELT_START_SAVE") else {
        return;
    };
    let Some((a, s, v)) = LAST.with(|l| l.borrow_mut().take()) else {
        return;
    };
    let mut w = Writer::new();
    a.enc(&mut w);
    s.enc(&mut w);
    v.enc(&mut w);
    let (bytes, files) = w.finish();
    let mut out = (files.len() as u32).to_le_bytes().to_vec();
    files.iter().for_each(|f| out.extend(f.0.to_le_bytes()));
    out.extend(bytes);
    let _ = std::fs::write(path, out);
}

fn wants(kind: &str) -> bool {
    std::env::var("VELT_START_KINDS").map_or(true, |k| k.split(',').any(|x| x == kind))
}

/// The facts to start with, of the kinds asked for.
pub(crate) fn load() -> Option<Facts> {
    let all = std::fs::read(std::env::var_os("VELT_START_FROM")?).ok()?;
    let word = |i: usize| u32::from_le_bytes(all[4 * i..4 * i + 4].try_into().unwrap());
    let n = word(0) as usize;
    let files: Vec<_> = (1..=n).map(|i| velt_common::FileId(word(i))).collect();
    let mut r = Reader::new(&all[4 * (n + 1)..], &files);
    let (a, s, v) = (Assumed::dec(&mut r), FnTypeSeeds::dec(&mut r), Families::dec(&mut r));
    if !r.done() {
        eprintln!("velt-sema: start facts damaged");
        return None;
    }
    Some((
        a.only(&wants),
        if wants("throws") { s } else { Default::default() },
        if wants("unions") { v } else { Default::default() },
    ))
}

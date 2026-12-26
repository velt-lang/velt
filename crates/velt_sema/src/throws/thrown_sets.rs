//! What a check found the program to throw, in a form that doesn't depend on the order it was found
//! in, for the test that the order of the bodies changes nothing
//! (crates/veltc/tests/eager_std_identity/body_order.rs, #7066):
//!
//! - `VELT_CHECK_BODIES=reverse` checks the bodies from the last to the first
//!   (`body::added_bodies`);
//! - `VELT_THROWN_SETS=<file>` appends what this module says of the program's own code, after a
//!   `# <root module>` line: what each function throws and gives back, and what each function type
//!   and promise type written without errors holds.

use std::fmt::Write as _;
use std::io::Write as _;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// Are the bodies checked from the last to the first (module docs)?
pub(crate) fn bodies_reversed() -> bool {
    std::env::var_os("VELT_CHECK_BODIES").is_some_and(|v| v == "reverse")
}

/// Appends the sets of the finished check `cx` to the file `VELT_THROWN_SETS` names, if it is set.
pub(crate) fn write(cx: &mut Ctx) {
    let Some(path) = std::env::var_os("VELT_THROWN_SETS") else {
        return;
    };
    let mut lines = functions(cx);
    lines.extend(sites(cx));
    lines.sort();
    lines.dedup();
    let mut text = format!("# {}\n", cx.modules[cx.root].path);
    for l in lines {
        let _ = writeln!(text, "{l}");
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path);
    if let Err(e) = file.and_then(|mut f| f.write_all(text.as_bytes())) {
        let path = path.to_string_lossy();
        eprintln!("velt: VELT_THROWN_SETS: cannot write {path}: {e}");
    }
}

/// What each function of the program's own code throws and gives back. A closure is named by its
/// place alone, as its number is the order's; the adapters a check makes at their first use
/// (`Ctx adapter.update`, `<any as (f64) => f64>`) are no code of the program.
fn functions(cx: &mut Ctx) -> Vec<String> {
    let mut out = vec![];
    for i in 0..cx.info.len() {
        let d = DefId(i as u32);
        // Not one a check gave up again (a closure of a trial).
        let (DefInfo::Fn(f), Some(_)) = (&cx.info[i], &cx.defs[i]) else {
            continue;
        };
        let (at, name, ret) = (f.span, f.name.clone(), f.ret);
        let Some(place) = place(cx, at) else {
            continue;
        };
        if name.contains(" adapter.") || name.starts_with('<') {
            continue;
        }
        let name = match name.contains("{closure#") {
            true => "closure",
            false => name.as_str(),
        };
        let thrown = cx.fn_throws(d);
        let (ret, thrown) = (cx.solved_type(ret), set(cx, thrown));
        out.push(format!(
            "fn {place} {name}: {} throws {thrown}",
            cx.display(ret)
        ));
    }
    out
}

/// What each function type and promise type without written errors holds.
fn sites(cx: &mut Ctx) -> Vec<String> {
    let mut out = vec![];
    for (at, t) in cx.fn_sites.sites.clone() {
        let Some(place) = place(cx, at) else {
            continue;
        };
        let t = cx.solved_type(t);
        let held = match *cx.ty.kind(t) {
            TyKind::FnPtr { throws, .. } => throws,
            TyKind::Promise(_, e) => e,
            _ => continue,
        };
        out.push(format!("type {place}: {}", set(cx, Some(held))));
    }
    out
}

/// The members of an error type, by how they read.
fn set(cx: &mut Ctx, t: Option<TyId>) -> String {
    let Some(t) = t else {
        return "never".into();
    };
    let t = cx.solved_type(t);
    let mut members: Vec<String> = (cx.error_members(t).into_iter())
        .map(|m| cx.display(m))
        .collect();
    members.sort();
    match members.is_empty() {
        true => "never".into(),
        false => members.join(" | "),
    }
}

/// Where `at` is, in a module that is the program's own.
fn place(cx: &Ctx, at: Span) -> Option<String> {
    let m = cx.modules.iter().find(|m| m.file == at.file && !m.is_std)?;
    Some(format!("{}:{}", m.path, at.lo))
}
